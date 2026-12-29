//! Parse a YouTube reference into a host-mediated external URL.
use std::sync::LazyLock;

pub(super) fn watch_url(input: &str) -> Option<String> {
    Video::parse(input).map(|v| v.watch())
}

#[derive(Debug, Clone, PartialEq)]
struct Video {
    id: String,
    start: u32,
}

fn start_time(time: &str) -> Option<u32> {
    static TIME: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:([0-9]+)h)?(?:([0-9]+)m)?(?:([0-9]+)s?)?$")
            .expect("video time syntax")
    });
    let fields = TIME.captures(time)?;
    let mut result = 0u32;
    for i in 1..=3 {
        let n = fields
            .get(i)
            .map_or("0", |m| m.as_str())
            .parse::<u32>()
            .ok()?;
        result = result.checked_mul(60)?.checked_add(n)?;
    }
    Some(result)
}

impl Video {
    fn parse(input: &str) -> Option<Self> {
        let raw = input.trim();
        if raw.len() > 8192 || raw.contains(['\\', '\r', '\n']) {
            return None;
        }
        let valid = |id: &str| {
            id.len() == 11
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        };
        let mut parts = raw.split(['?', '#', '&']);
        let base = parts.next()?;
        let id = if valid(base) {
            base.to_string()
        } else {
            let normalized = if raw.contains("://") {
                raw.to_owned()
            } else {
                format!("https://{}", raw.strip_prefix("//").unwrap_or(raw))
            };
            let url = url::Url::parse(&normalized).ok()?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
                || url.port().is_some()
            {
                return None;
            }
            let host = url.host_str()?;
            let domain = |d: &str| {
                host == d
                    || host
                        .strip_suffix(d)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            };
            let path = url.path().trim_matches('/');
            if domain("youtu.be") {
                path.into()
            } else if domain("youtube.com") || domain("youtube-nocookie.com") {
                if path == "watch" {
                    url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned()
                } else {
                    let (prefix, id) = path.split_once('/')?;
                    if !matches!(prefix, "embed" | "shorts" | "live" | "v") {
                        return None;
                    }
                    id.to_string()
                }
            } else {
                return None;
            }
        };
        if !valid(&id) {
            return None;
        }
        let start = parts
            .find_map(|kv| {
                kv.strip_prefix("t=")
                    .or_else(|| kv.strip_prefix("start="))
                    .and_then(start_time)
            })
            .unwrap_or(0);
        Some(Self { id, start })
    }

    fn watch(&self) -> String {
        let mut url = format!("https://www.youtube.com/watch?v={}", self.id);
        if self.start > 0 {
            url.push_str(&format!("&t={}s", self.start));
        }
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_video_hosts_and_canonicalize_timestamps() {
        let id = "Ab3-6_78Xyz";
        for (url, secs) in [
            (id, 0),
            ("Ab3-6_78Xyz?t=2s", 2),
            ("//youtu.be/Ab3-6_78Xyz?t=1h2m3s", 3723),
            ("youtube.com/live/Ab3-6_78Xyz#t=1m30s", 90),
            (
                "https://www.youtube.com/watch?foo=1&v=Ab3-6_78Xyz&start=48",
                48,
            ),
            ("www.youtube-nocookie.com/embed/Ab3-6_78Xyz", 0),
            ("http://m.youtube.com/shorts/Ab3-6_78Xyz", 0),
        ] {
            let video = Video::parse(url).unwrap();
            assert_eq!(
                video,
                Video {
                    id: id.to_owned(),
                    start: secs
                }
            );
            assert_eq!(Video::parse(&video.watch()).unwrap(), video);
        }
        for url in [
            "https://user@youtube.com/v/Ab3-6_78Xyz",
            "https://notyoutube.com/embed/Ab3-6_78Xyz",
            "youtu.be/Ab3-6_78Xyzmore",
            "https://youtube.com.evil.test/shorts/Ab3-6_78Xyz",
            "file://youtube.com/embed/Ab3-6_78Xyz",
            "youtu.be/abc",
        ] {
            assert_eq!(Video::parse(url), None);
        }
        assert_eq!(start_time("4294967295h"), None);
    }
}
