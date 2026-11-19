use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::StreamExt;
use reqwest::{
    Client,
    header::{HeaderMap, HeaderValue, LOCATION},
    redirect::Policy,
};
use url::Url;

use crate::{CrawlPolicy, Error, Result};

/// Passed to custom transports, including the policy for every redirect target.
#[derive(Clone)]
pub struct FetchRequest {
    pub url: Url,
    pub headers: HeaderMap,
    pub max_bytes: usize,
    pub timeout: Duration,
    pub redirect_policy: Arc<dyn CrawlPolicy>,
}

#[derive(Clone, Debug)]
pub struct FetchResponse {
    pub final_url: Url,
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub redirects: Vec<Url>,
    pub body: Bytes,
}

impl FetchResponse {
    pub fn content_type(&self) -> &str {
        self.headers
            .get("content-type")
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Replace HTTP entirely for tests, caching, authenticated transports or rendering.
#[async_trait]
pub trait Fetcher: Send + Sync {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse>;
}

/// Optional renderer. It owns its browser/service lifecycle and network policy.
/// The scheduler bounds calls by crawl concurrency and enforces returned size.
#[async_trait]
pub trait Renderer: Send + Sync {
    async fn render(&self, request: FetchRequest, response: FetchResponse)
    -> Result<FetchResponse>;
}

/// Rust HTTP transport with streaming decompression limits and guarded redirects.
/// Private networks are refused unless explicitly enabled. Environment proxies
/// are disabled; an explicit proxy delegates DNS/network enforcement to its owner.
pub struct HttpFetcher {
    client: Client,
    max_redirects: usize,
    allow_private: bool,
}

impl HttpFetcher {
    pub fn builder() -> HttpFetcherBuilder {
        HttpFetcherBuilder::default()
    }
}

pub struct HttpFetcherBuilder {
    allow_private: bool,
    max_redirects: usize,
    proxy: Option<String>,
    accept_invalid_certificates: bool,
}

impl Default for HttpFetcherBuilder {
    fn default() -> Self {
        Self {
            allow_private: false,
            max_redirects: 10,
            proxy: None,
            accept_invalid_certificates: false,
        }
    }
}

impl HttpFetcherBuilder {
    pub fn allow_private_networks(mut self, allow: bool) -> Self {
        self.allow_private = allow;
        self
    }
    pub fn max_redirects(mut self, count: usize) -> Self {
        self.max_redirects = count;
        self
    }
    pub fn proxy(mut self, proxy: impl Into<String>) -> Self {
        self.proxy = Some(proxy.into());
        self
    }
    pub fn accept_invalid_certificates(mut self, accept: bool) -> Self {
        self.accept_invalid_certificates = accept;
        self
    }

    pub fn build(self) -> Result<HttpFetcher> {
        let mut client = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .cookie_store(true)
            .no_proxy()
            .danger_accept_invalid_certs(self.accept_invalid_certificates)
            .dns_resolver(Arc::new(GuardedResolver {
                allow_private: self.allow_private,
            }));
        if let Some(proxy) = self.proxy {
            if !self.allow_private {
                return Err(Error::Configuration("an explicit proxy requires allow_private_networks(true); the proxy must enforce its own network policy".into()));
            }
            client = client.proxy(reqwest::Proxy::all(proxy).map_err(request_error)?);
        }
        Ok(HttpFetcher {
            client: client.build().map_err(request_error)?,
            max_redirects: self.max_redirects,
            allow_private: self.allow_private,
        })
    }
}

fn request_error(error: reqwest::Error) -> Error {
    // reqwest errors may include query credentials. Keep URLs out of diagnostics.
    Error::Request(error.without_url().to_string())
}

fn validate_url(url: &Url) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Error::Request(
            "only absolute HTTP(S) URLs are supported".into(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Request(
            "URL credentials are not supported; use request headers".into(),
        ));
    }
    Ok(())
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse> {
        // A single deadline includes all redirect hops and reading the body.
        tokio::time::timeout(request.timeout, async {
            let mut url = request.url.clone();
            let origin = request.url.origin();
            let mut redirects = Vec::new();
            let mut headers = request.headers.clone();
            loop {
                validate_url(&url)?;
                // IP literals bypass reqwest's resolver, so check them here too.
                if let Some(host) = url.host() {
                    let ip = match host {
                        url::Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
                        url::Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
                        _ => None,
                    };
                    if let Some(ip) = ip
                        && forbidden_literal(ip, self.allow_private)
                    {
                        return Err(Error::Request("target IP address is not allowed".into()));
                    }
                }
                let response = self
                    .client
                    .get(url.clone())
                    .headers(headers.clone())
                    .send()
                    .await
                    .map_err(request_error)?;
                if matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308)
                    && let Some(location) = response.headers().get(LOCATION)
                {
                    if redirects.len() >= self.max_redirects {
                        return Err(Error::Request("redirect limit reached".into()));
                    }
                    let next = url
                        .join(
                            location
                                .to_str()
                                .map_err(|e| Error::Request(e.to_string()))?,
                        )
                        .map_err(|e| Error::Request(e.to_string()))?;
                    if !request.redirect_policy.should_crawl(&next) {
                        return Err(Error::Request("redirect refused by crawl policy".into()));
                    }
                    if next.origin() != origin {
                        headers.remove(reqwest::header::AUTHORIZATION);
                        headers.remove(reqwest::header::COOKIE);
                        headers.remove(reqwest::header::PROXY_AUTHORIZATION);
                    }
                    redirects.push(next.clone());
                    url = next;
                    continue;
                }
                let status = response.status().as_u16();
                let headers = response
                    .headers()
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_owned()))
                    .collect();
                let mut stream = response.bytes_stream();
                let mut body = Vec::new();
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk.map_err(request_error)?;
                    if chunk.len() > request.max_bytes.saturating_sub(body.len()) {
                        return Err(Error::ResponseTooLarge(request.max_bytes));
                    }
                    body.extend_from_slice(&chunk);
                }
                return Ok(FetchResponse {
                    final_url: url,
                    status,
                    headers,
                    redirects,
                    body: body.into(),
                });
            }
        })
        .await
        .map_err(|_| Error::Request("request deadline exceeded".into()))?
    }
}

fn forbidden_literal(ip: IpAddr, allow_private: bool) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            let always = ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_multicast()
                || a >= 240
                || (a == 100 && b == 100 && c == 100);
            always
                || (!allow_private
                    && (ip.is_private()
                        || ip.is_loopback()
                        || a == 0
                        || (a == 100 && (64..=127).contains(&b))
                        || (a == 192 && b == 0 && c == 0)
                        || (a == 198 && (b == 18 || b == 19))
                        || ip.is_documentation()))
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return forbidden_literal(IpAddr::V4(v4), allow_private);
            }
            let segments = ip.segments();
            let global_unicast = segments[0] & 0xe000 == 0x2000;
            ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unicast_link_local()
                || (!allow_private
                    && (!global_unicast
                        || (segments[0] == 0x2001
                            && (segments[1] == 0xdb8 || segments[1] < 0x0200))
                        || segments[0] == 0x2002))
        }
    }
}

struct GuardedResolver {
    allow_private: bool,
}

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let allow_private = self.allow_private;
        Box::pin(async move {
            let addresses: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addresses.is_empty()
                || addresses
                    .iter()
                    .any(|addr| forbidden_literal(addr.ip(), allow_private))
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "target resolves to a refused network",
                )
                .into());
            }
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Build a validated header value without exposing credentials in an error.
pub fn header_value(value: &str) -> Result<HeaderValue> {
    HeaderValue::from_str(value)
        .map_err(|_| Error::Configuration("invalid request header value".into()))
}
