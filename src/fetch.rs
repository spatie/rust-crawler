use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use base64::Engine;
use bytes::Bytes;
use futures_util::StreamExt;
use reqwest::{
    Client,
    cookie::Jar,
    header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue, LOCATION, USER_AGENT},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{CrawlPolicy, Error, Result, TransferStatistics};

/// How to handle a response body that reaches the configured byte limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseBodyPolicy {
    /// Read to EOF and reject bodies larger than the limit.
    #[default]
    Reject,
    /// Keep at most the limit and stop reading as soon as it is reached.
    Prefix,
}

/// Passed to custom transports, including the policy for every redirect target.
#[derive(Clone)]
pub struct FetchRequest {
    pub url: Url,
    pub headers: HeaderMap,
    pub max_bytes: usize,
    pub body_policy: ResponseBodyPolicy,
    pub timeout: Duration,
    pub redirect_policy: Arc<dyn CrawlPolicy>,
    /// URLs that may receive credentials: request headers other than
    /// `User-Agent`, Basic authentication and default query parameters.
    /// Checked for the initial URL and again for every redirect hop.
    pub credential_policy: Arc<dyn CrawlPolicy>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchResponse {
    pub final_url: Url,
    pub status: u16,
    #[serde(with = "header_map")]
    pub headers: HeaderMap,
    pub redirects: Vec<Url>,
    #[serde(with = "crate::types::body_bytes")]
    pub body: Bytes,
    pub statistics: TransferStatistics,
}

/// Lossless serde support for headers, including JSON's non-text values.
/// Values are arrays of strings or byte arrays; unlike `http-serde`, non-text
/// values are not silently discarded when the serializer is human-readable.
pub(crate) mod header_map {
    use std::collections::BTreeMap;

    use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Value {
        Text(String),
        Bytes(Vec<u8>),
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Values {
        One(Value),
        Many(Vec<Value>),
    }

    pub fn serialize<S: Serializer>(
        headers: &HeaderMap,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let values: BTreeMap<_, Vec<_>> = headers
            .keys()
            .map(|name| {
                let values = headers
                    .get_all(name)
                    .iter()
                    .map(|value| match value.to_str() {
                        Ok(text) => Value::Text(text.to_owned()),
                        Err(_) => Value::Bytes(value.as_bytes().to_owned()),
                    })
                    .collect();
                (name.as_str(), values)
            })
            .collect();
        values.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<HeaderMap, D::Error> {
        let values = BTreeMap::<String, Values>::deserialize(deserializer)?;
        let mut headers = HeaderMap::new();
        for (name, values) in values {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(D::Error::custom)?;
            let values = match values {
                Values::One(value) => vec![value],
                Values::Many(values) => values,
            };
            for value in values {
                let bytes = match value {
                    Value::Text(text) => text.into_bytes(),
                    Value::Bytes(bytes) => bytes,
                };
                let value = HeaderValue::from_bytes(&bytes).map_err(D::Error::custom)?;
                headers.append(name.clone(), value);
            }
        }
        Ok(headers)
    }
}

impl FetchResponse {
    pub(crate) fn limit_body(&mut self, limit: usize, policy: ResponseBodyPolicy) -> Result<()> {
        if self.body.len() > limit {
            match policy {
                ResponseBodyPolicy::Reject => return Err(Error::ResponseTooLarge(limit)),
                ResponseBodyPolicy::Prefix => self.body.truncate(limit),
            }
        }
        Ok(())
    }

    pub fn new(url: Url, status: u16, body: impl Into<Bytes>) -> Self {
        Self {
            final_url: url,
            status,
            headers: HeaderMap::new(),
            redirects: Vec::new(),
            body: body.into(),
            statistics: TransferStatistics::default(),
        }
    }

    /// Append a value, preserving repeated and non-UTF-8 response headers.
    pub fn header(mut self, name: impl AsRef<str>, value: impl AsRef<[u8]>) -> Result<Self> {
        let name = HeaderName::from_bytes(name.as_ref().as_bytes())
            .map_err(|_| Error::Configuration("invalid response header name".into()))?;
        let value = HeaderValue::from_bytes(value.as_ref())
            .map_err(|_| Error::Configuration("invalid response header value".into()))?;
        self.headers.append(name, value);
        Ok(self)
    }

    pub fn content_type(&self) -> &str {
        self.headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    }

    /// Borrow valid UTF-8, allocating only to replace invalid byte sequences.
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.body)
    }

    pub fn dom(&self) -> scraper::Html {
        scraper::Html::parse_document(&self.text())
    }

    pub fn is_successful(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn is_redirect(&self) -> bool {
        (300..400).contains(&self.status)
    }

    pub fn is_client_error(&self) -> bool {
        (400..500).contains(&self.status)
    }

    pub fn is_server_error(&self) -> bool {
        (500..600).contains(&self.status)
    }

    pub fn was_redirected(&self) -> bool {
        !self.redirects.is_empty()
    }
}

/// Replace HTTP entirely for tests, caching, authenticated transports or rendering.
#[async_trait]
pub trait Fetcher: Send + Sync {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse>;
}

/// Wrap a complete fetch, including its guarded redirects and body download.
/// Call `next.fetch(request).await` to continue, or return a cached response.
#[async_trait]
pub trait FetchMiddleware: Send + Sync {
    async fn handle(&self, request: FetchRequest, next: &dyn Fetcher) -> Result<FetchResponse>;
}

struct MiddlewareFetcher {
    middleware: Arc<dyn FetchMiddleware>,
    next: Arc<dyn Fetcher>,
}

#[async_trait]
impl Fetcher for MiddlewareFetcher {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse> {
        self.middleware.handle(request, self.next.as_ref()).await
    }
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
/// Statistics count the final decoded body, not compressed wire bytes or headers.
/// Total elapsed time includes all hops and the final body; redirect elapsed time
/// ends when the last redirect's headers have been received and validated.
/// DNS, TCP, TLS and exact wire-level first-byte timings are unavailable in reqwest.
#[derive(Clone)]
pub struct HttpFetcher {
    inner: Arc<dyn Fetcher>,
}

struct HttpTransport {
    client: Client,
    max_redirects: usize,
    allow_private: bool,
    authorization: Option<HeaderValue>,
    query_defaults: Vec<(String, String)>,
}

impl HttpFetcher {
    pub fn builder() -> HttpFetcherBuilder {
        HttpFetcherBuilder::default()
    }
}

#[must_use = "build the configured HTTP fetcher before using it"]
pub struct HttpFetcherBuilder {
    allow_private: bool,
    max_redirects: usize,
    proxy: Option<String>,
    accept_invalid_certificates: bool,
    connect_timeout: Duration,
    basic_auth: Option<(String, String)>,
    cookie_jar: Arc<Jar>,
    query_defaults: Vec<(String, String)>,
    middlewares: Vec<Arc<dyn FetchMiddleware>>,
}

impl Default for HttpFetcherBuilder {
    fn default() -> Self {
        Self {
            allow_private: false,
            max_redirects: 10,
            proxy: None,
            accept_invalid_certificates: false,
            connect_timeout: Duration::from_secs(10),
            basic_auth: None,
            cookie_jar: Arc::new(Jar::default()),
            query_defaults: Vec::new(),
            middlewares: Vec::new(),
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

    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Applied only to URLs that the request's credential policy admits, on
    /// every redirect hop. Explicit request authorization wins.
    pub fn basic_auth(mut self, username: impl Into<String>, password: impl Into<String>) -> Self {
        self.basic_auth = Some((username.into(), password.into()));
        self
    }

    /// Share cookies with other fetchers or pre-seed using `Jar::add_cookie_str`.
    /// Cookies that responses set are limited per response, per cookie, per
    /// domain and in total; cookies the application adds are not.
    pub fn cookie_jar(mut self, jar: Arc<Jar>) -> Self {
        self.cookie_jar = jar;
        self
    }

    /// Add a Set-Cookie string scoped to a URL, using reqwest's cookie rules.
    /// A cookie for an `https` URL is marked `Secure`, so it is never sent over http.
    pub fn cookie(self, url: &Url, cookie: &str) -> Self {
        let secure = cookie
            .split(';')
            .skip(1)
            .any(|attribute| attribute.trim().eq_ignore_ascii_case("secure"));
        if url.scheme() == "https" && !secure {
            self.cookie_jar
                .add_cookie_str(&format!("{cookie}; Secure"), url);
        } else {
            self.cookie_jar.add_cookie_str(cookie, url);
        }
        self
    }

    /// Defaults apply to the initial URL only, when the request's credential
    /// policy admits it; existing URL keys always win.
    pub fn query_parameters<K, V>(mut self, parameters: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: Into<String>,
        V: Into<String>,
    {
        for (key, value) in parameters {
            let key = key.into();
            self.query_defaults.retain(|(existing, _)| existing != &key);
            self.query_defaults.push((key, value.into()));
        }
        self
    }

    /// Middleware runs in registration order, with responses unwinding in reverse.
    /// Unlike a raw client hook, this cannot accidentally bypass redirect guards.
    pub fn middleware(mut self, middleware: impl FetchMiddleware + 'static) -> Self {
        self.middlewares.push(Arc::new(middleware));
        self
    }

    pub fn build(self) -> Result<HttpFetcher> {
        let mut client = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(self.connect_timeout)
            .cookie_provider(Arc::new(LimitedJar {
                jar: self.cookie_jar,
                stored: Mutex::default(),
            }))
            .no_proxy()
            .tls_danger_accept_invalid_certs(self.accept_invalid_certificates)
            .dns_resolver(Arc::new(GuardedResolver {
                allow_private: self.allow_private,
            }));
        if let Some(proxy) = self.proxy {
            if !self.allow_private {
                return Err(Error::Configuration("an explicit proxy requires allow_private_networks(true); the proxy must enforce its own network policy".into()));
            }
            client = client.proxy(reqwest::Proxy::all(proxy).map_err(request_error)?);
        }
        let authorization = self.basic_auth.map(|(username, password)| {
            let encoded =
                base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
            let mut value = HeaderValue::from_str(&format!("Basic {encoded}"))
                .expect("base64 is a valid header value");
            value.set_sensitive(true);
            value
        });
        let mut inner: Arc<dyn Fetcher> = Arc::new(HttpTransport {
            client: client.build().map_err(request_error)?,
            max_redirects: self.max_redirects,
            allow_private: self.allow_private,
            authorization,
            query_defaults: self.query_defaults,
        });
        for middleware in self.middlewares.into_iter().rev() {
            inner = Arc::new(MiddlewareFetcher {
                middleware,
                next: inner,
            });
        }
        Ok(HttpFetcher { inner })
    }
}

/// All hosts of a crawl share one cookie jar for the whole crawl, so responses
/// may only store a bounded number of cookies in it: the RFC 6265 section 6.1
/// minimums of 50 per domain, 3000 in total and 4096 bytes per cookie, and at
/// most 50 `Set-Cookie` headers per response. The counts are this fetcher's own
/// bookkeeping of what it stored; cookies added to the jar directly are not limited.
struct LimitedJar {
    jar: Arc<Jar>,
    stored: Mutex<HashMap<String, HashSet<(String, String)>>>,
}

const MAX_COOKIES: usize = 3000;
const MAX_COOKIES_PER_DOMAIN: usize = 50;
const MAX_COOKIES_PER_RESPONSE: usize = 50;
const MAX_COOKIE_LENGTH: usize = 4096;

impl LimitedJar {
    /// Whether to store a Set-Cookie header, updating the bookkeeping.
    fn admit(&self, header: &HeaderValue, url: &Url) -> bool {
        if header.len() > MAX_COOKIE_LENGTH {
            return false;
        }
        let Ok(header) = header.to_str() else {
            return false;
        };
        let mut parts = header.split(';');
        let Some((name, _)) = parts.next().and_then(|pair| pair.split_once('=')) else {
            return false;
        };
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        let mut domain = host.clone();
        let mut path = None;
        let mut removed = false;
        for attribute in parts {
            let (key, value) = attribute.split_once('=').unwrap_or((attribute, ""));
            let (key, value) = (key.trim(), value.trim());
            if key.eq_ignore_ascii_case("domain") && !value.is_empty() {
                domain = value.trim_start_matches('.').to_ascii_lowercase();
            } else if key.eq_ignore_ascii_case("path") && value.starts_with('/') {
                path = Some(value.to_owned());
            } else if key.eq_ignore_ascii_case("max-age") {
                removed = value.parse::<i64>().is_ok_and(|age| age <= 0);
            }
        }
        // The store would refuse a domain the request host is not within.
        if host != domain && (!host.ends_with(&format!(".{domain}")) || public_suffix(&domain)) {
            return false;
        }
        let path = path.unwrap_or_else(|| match url.path().rfind('/') {
            Some(0) | None => "/".to_owned(),
            Some(index) => url.path()[..index].to_owned(),
        });
        let key = (path, name.trim().to_owned());
        let Ok(mut stored) = self.stored.lock() else {
            return false;
        };
        if removed {
            if let Some(cookies) = stored.get_mut(&domain) {
                cookies.remove(&key);
            }
            return true;
        }
        if stored
            .get(&domain)
            .is_some_and(|cookies| cookies.contains(&key))
        {
            return true;
        }
        let total: usize = stored.values().map(HashSet::len).sum();
        let cookies = stored.entry(domain).or_default();
        if cookies.len() >= MAX_COOKIES_PER_DOMAIN || total >= MAX_COOKIES {
            return false;
        }
        cookies.insert(key);
        true
    }
}

/// Browsers refuse a cookie whose Domain is a public suffix, such as `com`,
/// because every site under it would receive it. reqwest's default jar has no
/// suffix list, and all crawled sites share one jar. Without the full public
/// suffix list, single labels and common `co.uk`-style second levels are
/// refused, like the PHP crawler does. A host can still set its own cookies.
fn public_suffix(domain: &str) -> bool {
    let labels: Vec<_> = domain.split('.').collect();
    match labels.as_slice() {
        [_] => true,
        [second, top] => {
            top.len() == 2
                && [
                    "ac", "co", "com", "edu", "gov", "net", "org", "or", "ne", "go",
                ]
                .contains(second)
        }
        _ => false,
    }
}

impl reqwest::cookie::CookieStore for LimitedJar {
    fn set_cookies(&self, headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let admitted: Vec<_> = headers
            .take(MAX_COOKIES_PER_RESPONSE)
            .filter(|header| self.admit(header, url))
            .collect();
        self.jar.set_cookies(&mut admitted.into_iter(), url);
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        self.jar.cookies(url)
    }
}

fn request_error(error: reqwest::Error) -> Error {
    let timeout = error.is_timeout();
    let connect = error.is_connect();
    let mut source: &(dyn std::error::Error + 'static) = &error;
    loop {
        if source.is::<RefusedNetwork>() {
            return Error::Policy("target resolves to a refused network".into());
        }
        match source.source() {
            Some(next) => source = next,
            None => break,
        }
    }
    // reqwest errors may include query credentials. Keep URLs out of diagnostics.
    let message = error.without_url().to_string();
    if timeout {
        Error::Timeout(message)
    } else if connect {
        Error::Connection(message)
    } else {
        Error::Request(message)
    }
}

fn validate_url(url: &Url) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Error::Policy(
            "only absolute HTTP(S) URLs are supported".into(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Policy(
            "URL credentials are not supported; use request headers".into(),
        ));
    }
    Ok(())
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse> {
        self.inner.fetch(request).await
    }
}

#[async_trait]
impl Fetcher for HttpTransport {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse> {
        // A single deadline includes all redirect hops and reading the body.
        tokio::time::timeout(request.timeout, async {
            let started = Instant::now();
            let mut redirect_ms = 0;
            let mut url = request.url.clone();
            if request.credential_policy.should_crawl(&url) {
                let explicit_keys: HashSet<String> =
                    url.query_pairs().map(|(key, _)| key.into_owned()).collect();
                for (key, value) in &self.query_defaults {
                    if !explicit_keys.contains(key) {
                        url.query_pairs_mut().append_pair(key, value);
                    }
                }
            }
            let origin = request.url.origin();
            let mut redirects = Vec::new();
            loop {
                validate_url(&url)?;
                // Credentials are decided again for every hop, so a redirect to a
                // host without them, or to http on an https crawl, gets none.
                let mut headers = HeaderMap::new();
                if request.credential_policy.should_crawl(&url) {
                    headers.clone_from(&request.headers);
                    if let Some(authorization) = &self.authorization {
                        headers
                            .entry(AUTHORIZATION)
                            .or_insert(authorization.clone());
                    }
                } else if let Some(user_agent) = request.headers.get(USER_AGENT) {
                    headers.insert(USER_AGENT, user_agent.clone());
                }
                // Standard credentials never cross origins, even when a custom
                // credential policy admits the destination.
                if url.origin() != origin {
                    headers.remove(AUTHORIZATION);
                    headers.remove(reqwest::header::COOKIE);
                    headers.remove(reqwest::header::PROXY_AUTHORIZATION);
                }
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
                        return Err(Error::Policy("target IP address is not allowed".into()));
                    }
                }
                let response = self
                    .client
                    .get(url.clone())
                    .headers(headers)
                    .send()
                    .await
                    .map_err(request_error)?;
                if matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308)
                    && let Some(location) = response.headers().get(LOCATION)
                {
                    if redirects.len() >= self.max_redirects {
                        return Err(Error::Policy("redirect limit reached".into()));
                    }
                    let next = url
                        .join(
                            location
                                .to_str()
                                .map_err(|e| Error::Request(e.to_string()))?,
                        )
                        .map_err(|e| Error::Request(e.to_string()))?;
                    if !request.redirect_policy.should_crawl(&next) {
                        return Err(Error::Policy("redirect refused by crawl policy".into()));
                    }
                    redirects.push(next.clone());
                    url = next;
                    redirect_ms = elapsed_ms(started);
                    continue;
                }
                let status = response.status().as_u16();
                let headers = response.headers().clone();
                let remote_addr = response.remote_addr();
                let mut stream = response.bytes_stream();
                let mut body = Vec::new();
                let mut downloaded_bytes: usize = 0;
                while request.body_policy != ResponseBodyPolicy::Prefix
                    || body.len() < request.max_bytes
                {
                    let Some(chunk) = stream.next().await else {
                        break;
                    };
                    let chunk = chunk.map_err(request_error)?;
                    downloaded_bytes = downloaded_bytes.saturating_add(chunk.len());
                    let remaining = request.max_bytes.saturating_sub(body.len());
                    if chunk.len() > remaining && request.body_policy == ResponseBodyPolicy::Reject
                    {
                        return Err(Error::ResponseTooLarge(request.max_bytes));
                    }
                    body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
                }
                return Ok(FetchResponse {
                    final_url: url,
                    status,
                    headers,
                    redirects,
                    statistics: TransferStatistics {
                        // reqwest exposes neither wire-level first-byte arrival nor
                        // per-request connection phases (connections can be pooled).
                        dns_ms: None,
                        connect_ms: None,
                        tls_ms: None,
                        ttfb_ms: None,
                        total_ms: elapsed_ms(started),
                        redirect_ms,
                        remote_addr,
                        downloaded_bytes,
                        uploaded_bytes: 0,
                    },
                    body: body.into(),
                });
            }
        })
        .await
        .map_err(|_| Error::Timeout("request deadline exceeded".into()))?
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

pub(crate) fn forbidden_literal(ip: IpAddr, allow_private: bool) -> bool {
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

#[derive(Debug, thiserror::Error)]
#[error("target resolves to a refused network")]
struct RefusedNetwork;

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let allow_private = self.allow_private;
        Box::pin(async move {
            let addresses: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addresses
                .iter()
                .any(|addr| forbidden_literal(addr.ip(), allow_private))
            {
                return Err(RefusedNetwork.into());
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

#[cfg(test)]
mod tests {
    use reqwest::cookie::CookieStore;

    use super::*;

    #[test]
    fn responses_cannot_set_cookies_for_a_public_suffix() {
        let jar = Arc::new(Jar::default());
        let store = LimitedJar {
            jar: jar.clone(),
            stored: Mutex::default(),
        };
        let url = Url::parse("https://shop.example.co.uk/").unwrap();
        let headers = [
            "tld=1; Domain=uk",
            "second=2; Domain=co.uk",
            "parent=3; Domain=example.co.uk",
            "own=4",
        ]
        .map(HeaderValue::from_static);
        store.set_cookies(&mut headers.iter(), &url);
        let other = Url::parse("https://victim.co.uk/").unwrap();
        assert!(jar.cookies(&other).is_none());
        let cookies = jar.cookies(&url).unwrap();
        let mut cookies: Vec<_> = cookies.to_str().unwrap().split("; ").collect();
        cookies.sort();
        assert_eq!(cookies, ["own=4", "parent=3"]);
    }
}
