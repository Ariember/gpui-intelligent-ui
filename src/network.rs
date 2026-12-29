//! Opt-in HTTPS providers for the native view. The model can submit search
//! terms and coordinates but cannot select a service, header or credential.
mod photos;
mod roads;

use crate::{Error, ImageAsset, ImageRequest, MapData, MapRequest, Result, Services, Value};
use reqwest::{blocking::Client, redirect};
use std::{
    collections::{HashSet, VecDeque},
    io::Read,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use url::Url;

type Reply<T> = std::result::Result<T, String>;
const MAX_JSON: u64 = 4 * 1024 * 1024;
const MAX_IMAGE: u64 = 8 * 1024 * 1024;

type PhotoCache = VecDeque<(String, ImageRequest, Instant, ImageAsset)>;
struct Transport {
    agent: String,
    client: OnceLock<Reply<Client>>,
    // A permit is held until the blocking operation actually finishes, including
    // when the view has been dropped while the socket is still open.
    permits: Arc<smol::lock::Semaphore>,
    photos: Mutex<PhotoCache>,
}

/// All sources start disabled. Build once with a public app identification
/// string and clone for views sharing the same data policy.
#[derive(Clone)]
pub struct Network {
    http: Arc<Transport>,
    hosts: HashSet<String>,
    wiki: Option<String>,
    osrm: Option<(Url, String)>,
    overpass: Option<Url>,
}

fn endpoint(input: &str) -> Result<Url> {
    let url = Url::parse(input).map_err(|_| Error::UnsafeUrl)?;
    if input.chars().any(char::is_control)
        || url.scheme() != "https"
        || url.domain().is_none()
        || url.username() != ""
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
        || url.port().is_some()
        || url.domain().is_some_and(|v| {
            v == "localhost"
                || v.ends_with(".local")
                || v.ends_with(".localhost")
                || v.ends_with('.')
        })
    {
        return Err(Error::Invalid(
            "expected a trusted HTTPS endpoint without credentials, parameters or fragment",
        ));
    }
    Ok(url)
}

impl Network {
    /// Use your app's public user agent and contact information, never authentication tokens.
    pub fn new(public_user_agent: &str) -> Result<Self> {
        if public_user_agent.trim().is_empty()
            || public_user_agent.len() > 256
            || !public_user_agent.bytes().all(|b| (32..127).contains(&b))
        {
            return Err(Error::Invalid("invalid public user agent"));
        }
        Ok(Self {
            http: Arc::new(Transport {
                agent: public_user_agent.to_owned(),
                client: OnceLock::new(),
                permits: Arc::new(smol::lock::Semaphore::new(2)),
                photos: Mutex::default(),
            }),
            hosts: HashSet::new(),
            wiki: None,
            osrm: None,
            overpass: None,
        })
    }

    /// Exact trusted DNS host for direct Image URLs. No wildcards, ports, redirects or user info.
    pub fn allow_image_host(mut self, host: &str) -> Result<Self> {
        let url = endpoint(&format!("https://{host}/"))?;
        let name = url.domain().ok_or(Error::UnsafeUrl)?;
        if !host.eq_ignore_ascii_case(name)
            || !name.contains('.')
            || name
                .bytes()
                .any(|c| !c.is_ascii_alphanumeric() && !b".-".contains(&c))
        {
            return Err(Error::Invalid("invalid image host"));
        }
        self.hosts.insert(name.into());
        Ok(self)
    }

    /// Enable SearchImage through Wikipedia PageImages and Commons. This does
    /// not grant permission to arbitrary Image URLs, including Wikimedia URLs.
    pub fn wikimedia(mut self, language: &str) -> Result<Self> {
        if language.is_empty()
            || language.len() > 20
            || !language
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-')
            || language.starts_with('-')
            || language.ends_with('-')
        {
            return Err(Error::Invalid("invalid Wikipedia language"));
        }
        self.wiki = Some(language.into());
        Ok(self)
    }

    /// OSRM base URL, before /route/v1/. The profile must match the host's data.
    pub fn osrm(mut self, base: &str, profile: &str) -> Result<Self> {
        if profile.is_empty()
            || profile.len() > 32
            || !profile
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(Error::Invalid("invalid route profile"));
        }
        self.osrm = Some((endpoint(base)?, profile.into()));
        Ok(self)
    }

    /// Full URL of an Overpass interpreter. Use only a server you are authorized to query.
    pub fn overpass(mut self, url: &str) -> Result<Self> {
        self.overpass = Some(endpoint(url)?);
        Ok(self)
    }

    /// Install only enabled categories, preserving the existing query tool registry.
    pub fn install(self, mut services: Services) -> Services {
        if !self.hosts.is_empty() || self.wiki.is_some() {
            let client = self.clone();
            services = services.image_assets(move |req| {
                let client = client.clone();
                async move { client.image(req).await }
            });
        }
        if self.osrm.is_some() || self.overpass.is_some() {
            services = services.maps(move |req| {
                let client = self.clone();
                async move { client.map(req).await }
            });
        }
        services
    }

    async fn background<T: Send + 'static>(
        &self,
        f: impl FnOnce(Self) -> Reply<T> + Send + 'static,
    ) -> Reply<T> {
        let permit = self.http.permits.acquire_arc().await;
        let this = self.clone();
        smol::unblock(move || {
            let _permit = permit;
            f(this)
        })
        .await
    }

    fn fetch(&self, url: Url, limit: u64) -> Reply<Vec<u8>> {
        let client = self
            .http
            .client
            .get_or_init(|| {
                Client::builder()
                    .https_only(true)
                    .no_proxy()
                    .redirect(redirect::Policy::none())
                    .user_agent(&self.http.agent)
                    .connect_timeout(Duration::from_secs(6))
                    .timeout(Duration::from_secs(18))
                    .build()
                    .map_err(|_| "Cannot initialize HTTPS client".to_owned())
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let response = client.get(url).send().map_err(|e| {
            if e.is_timeout() {
                "Network request timed out"
            } else {
                "HTTPS request failed"
            }
        })?;
        if !response.status().is_success() {
            return Err(format!(
                "Service returned HTTP {}",
                response.status().as_u16()
            ));
        }
        if response.content_length().is_some_and(|n| n > limit) {
            return Err("Response too large".into());
        }
        read_bounded(response, limit)
    }

    fn json(&self, url: Url) -> Reply<Value> {
        serde_json::from_slice(&self.fetch(url, MAX_JSON)?)
            .map_err(|_| "Invalid JSON from service".into())
    }
}

fn read_bounded(reader: impl Read, limit: u64) -> Reply<Vec<u8>> {
    let mut bytes = vec![];
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Incomplete service response")?;
    if bytes.len() as u64 > limit {
        return Err("Response too large".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn destinations_and_download_sizes_are_bounded() {
        let network = Network::new("ExampleApp/1.0").unwrap();
        for host in [
            "*",
            "localhost",
            "127.0.0.1",
            "host.test/path",
            "user@host.test",
            "[::1]",
            "http://host.test",
            "assets.test:444",
        ] {
            assert!(network.clone().allow_image_host(host).is_err(), "{host}");
        }
        assert!(
            network
                .clone()
                .osrm("https://host.test/?x=1", "driving")
                .is_err()
        );
        assert!(network.clone().overpass("http://host.test/").is_err());
        assert!(network.wikimedia("en.other").is_err());
        assert_eq!(read_bounded(&b"1234"[..], 4).unwrap(), b"1234");
        assert!(read_bounded(&b"12345"[..], 4).is_err());
    }
}
