use super::*;
use gpui::Image;
use image::{ImageFormat, ImageReader};
use std::io::Cursor;

struct Candidate {
    src: Url,
    credit: String,
}

impl Network {
    /// Fetch, validate and decode a trusted photo on a blocking pool. Only
    /// successful responses enter a small in-memory cache; failures are visible.
    pub async fn image(&self, request: ImageRequest) -> Reply<ImageAsset> {
        self.background(move |client| client.photo(request)).await
    }

    fn direct(&self, input: &str) -> Reply<Url> {
        if input.len() > 8192 {
            return Err("Image URL is too long".into());
        }
        let url = endpoint(input)
            .map_err(|_| "Image requires an HTTPS URL without credentials or query parameters")?;
        if !self.hosts.contains(url.domain().unwrap_or_default()) {
            return Err("Image host is not enabled".into());
        }
        Ok(url)
    }

    fn photo(&self, request: ImageRequest) -> Reply<ImageAsset> {
        let url = match &request {
            ImageRequest::Url(s) => Some(self.direct(s)?),
            ImageRequest::Search(q) => {
                if self.wiki.is_none() {
                    return Err("Image search is disabled".into());
                }
                if q.trim().is_empty()
                    || q.len() > 512
                    || q.chars().any(char::is_control)
                    || q.contains("://")
                {
                    return Err("Expected a short image search term".into());
                }
                None
            }
        };
        let stored = || {
            self.http
                .photos
                .lock()
                .map_err(|_| "Image cache unavailable".to_string())
        };
        let language = self.wiki.as_deref().unwrap_or_default();
        if let Some((_, _, _, asset)) = stored()?.iter().find(|(lang, key, time, _)| {
            lang == language && key == &request && time.elapsed() < Duration::from_secs(600)
        }) {
            return Ok(asset.clone());
        }
        let asset = if let Some(url) = url {
            ImageAsset::new(decode(&self.fetch(url, MAX_IMAGE)?)?)
        } else if let ImageRequest::Search(term) = &request {
            self.search(language, term)?
        } else {
            return Err("Unknown image request".into());
        };
        let mut cache = stored()?;
        while cache.len() >= 8 {
            cache.pop_front();
        }
        cache.push_back((language.into(), request, Instant::now(), asset.clone()));
        Ok(asset)
    }

    fn search(&self, lang: &str, term: &str) -> Reply<ImageAsset> {
        // An exact article is preferable to a text match. A lookup with no
        // usable photo proceeds to search. Service outages are not "no results".
        let mut tried = HashSet::new();
        let mut failure = None;
        for kind in [Source::Title, Source::Articles, Source::Commons] {
            let data = self.json(kind.query(lang, term)?)?;
            for candidate in candidates(&data)? {
                if tried.len() >= 4 {
                    break;
                }
                if !tried.insert(candidate.src.clone()) {
                    continue;
                }
                match self
                    .fetch(candidate.src, MAX_IMAGE)
                    .and_then(|bytes| decode(&bytes))
                {
                    Ok(image) => return Ok(ImageAsset::new(image).source(candidate.credit)),
                    Err(err) => failure = Some(err),
                }
            }
            if tried.len() >= 4 {
                break;
            }
        }
        Err(failure.unwrap_or_else(|| "No matching photo found".into()))
    }
}

enum Source {
    Title,
    Articles,
    Commons,
}

impl Source {
    fn query(&self, lang: &str, term: &str) -> Reply<Url> {
        let host = if matches!(self, Self::Commons) {
            "commons.wikimedia.org".to_owned()
        } else {
            format!("{lang}.wikipedia.org")
        };
        let mut url = Url::parse(&format!("https://{host}/w/api.php"))
            .map_err(|_| "Invalid image service")?;
        let mut params = url.query_pairs_mut();
        params.extend_pairs([
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
        ]);
        if matches!(self, Self::Title) {
            params.extend_pairs([("titles", term), ("redirects", "1")]);
        } else {
            params.extend_pairs([
                ("generator", "search"),
                ("gsrsearch", term),
                ("gsrlimit", "6"),
            ]);
        }
        if matches!(self, Self::Commons) {
            params.extend_pairs([
                ("gsrnamespace", "6"),
                ("prop", "imageinfo"),
                ("iiprop", "url|mime"),
                ("iiurlwidth", "960"),
            ]);
        } else {
            params.extend_pairs([
                ("prop", "pageimages"),
                ("piprop", "thumbnail|name"),
                ("pithumbsize", "960"),
                ("pilicense", "free"),
            ]);
        }
        drop(params);
        Ok(url)
    }
}

fn candidates(data: &Value) -> Reply<Vec<Candidate>> {
    if data.get("error").is_some() {
        return Err(match data["error"]["code"].as_str() {
            Some("ratelimited" | "maxlag") => "Image service busy, please wait before retrying",
            Some("badvalue" | "invalidtitle") => "Invalid image search term",
            _ => "Image service rejected search",
        }
        .into());
    }
    let Some(pages) = data["query"]["pages"].as_array() else {
        if data.get("batchcomplete").is_some() {
            return Ok(vec![]);
        }
        return Err("Malformed image search result".into());
    };
    let mut pages = pages.iter().collect::<Vec<_>>();
    pages.sort_by_key(|p| p["index"].as_u64().unwrap_or(0));
    let mut out = vec![];
    for page in pages {
        let image = &page["imageinfo"][0];
        let Some(src) = page["thumbnail"]["source"]
            .as_str()
            .or_else(|| image["thumburl"].as_str())
        else {
            continue;
        };
        // PageImages may use a temporary thumbnail URL. Only keep the
        // canonical public Commons path, never forward service parameters.
        let Ok(mut url) = Url::parse(src) else {
            continue;
        };
        if url.domain() == Some("thumb.wikimedia.org")
            && url.path().starts_with("/wikipedia/commons/thumb/")
        {
            url.set_query(None);
            if url.set_host(Some("upload.wikimedia.org")).is_err() {
                continue;
            }
        }
        let Ok(url) = endpoint(url.as_str()) else {
            continue;
        };
        let lower = url.path().to_lowercase();
        if url.domain() != Some("upload.wikimedia.org")
            || !lower.starts_with("/wikipedia/commons/")
            || [".svg", ".pdf", "_logo", "flag_of_", "coat_of_arms", "icon_"]
                .iter()
                .any(|s| lower.contains(s))
        {
            continue;
        }
        let Some(file) = page["pageimage"]
            .as_str()
            .or_else(|| page["title"].as_str().and_then(|t| t.strip_prefix("File:")))
        else {
            continue;
        };
        let mut credit = Url::parse("https://commons.wikimedia.org/wiki/").expect("static url");
        credit
            .path_segments_mut()
            .expect("URL with path")
            .pop_if_empty()
            .push(&format!("File:{file}"));
        out.push(Candidate {
            src: url,
            credit: credit.to_string(),
        });
    }
    Ok(out)
}

fn decode(bytes: &[u8]) -> Reply<Arc<Image>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Cannot inspect image")?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif)
    ) {
        return Err("Unsupported photo format".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut picture = reader.decode().map_err(|_| "Invalid or oversized photo")?;
    if picture.width().max(picture.height()) > 1536 {
        picture = picture.thumbnail(1536, 1536);
    }
    // Re-encoding keeps untrusted metadata and animation frames out of the UI decoder.
    let mut png = Cursor::new(Vec::new());
    picture
        .to_rgba8()
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| "Photo conversion failed")?;
    Ok(Arc::new(Image::from_bytes(
        gpui::ImageFormat::Png,
        png.into_inner(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn search_keeps_only_attributable_commons_media_and_encodes_terms() {
        let url = Source::Articles.query("zh", "西湖 & test").unwrap();
        assert_eq!(url.domain(), Some("zh.wikipedia.org"));
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "gsrsearch" && v == "西湖 & test")
        );
        let data = json!({"query":{"pages":[
            {"pageimage":"Item","thumbnail":{"source":"https://evil.example/fail.jpg"}},
            {"pageimage":"One.svg","thumbnail":{"source":"https://upload.wikimedia.org/wikipedia/commons/one.svg.png"}},
            {"title":"File:Photo.jpg","imageinfo":[{"thumburl":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/b/Photo.jpg"}]}
        ]}});
        let found = candidates(&data).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].credit.ends_with("/File:Photo.jpg"));
        let data = json!({"query":{"pages":[{"pageimage":"Bridge.jpg","thumbnail":{"source":"https://thumb.wikimedia.org/wikipedia/commons/thumb/b/bf/Bridge.jpg/960px-Bridge.jpg?size=960"}}]}});
        let new = candidates(&data).unwrap();
        assert_eq!(new[0].src.domain(), Some("upload.wikimedia.org"));
        assert!(new[0].src.query().is_none());
        assert!(candidates(&json!({"error":{"code":"ratelimited"}})).is_err());
    }

    #[test]
    fn direct_images_are_opt_in_and_raster_validation_is_real() {
        let network = Network::new("App/1.0")
            .unwrap()
            .wikimedia("en")
            .unwrap()
            .allow_image_host("images.example")
            .unwrap();
        assert!(network.direct("https://images.example/a.jpg").is_ok());
        assert!(
            network
                .direct("https://images.example.other/a.jpg")
                .is_err()
        );
        assert!(network.direct("https://images.example/a?x=1").is_err());
        assert!(
            network
                .direct("https://upload.wikimedia.org/a.jpg")
                .is_err()
        );
        assert!(decode(b"<svg/>").is_err());
        assert!(decode(b"GIF89a").is_err());
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(2, 3)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let result = decode(&png.into_inner()).unwrap();
        assert!(result.bytes().starts_with(b"\x89PNG"));
    }
}
