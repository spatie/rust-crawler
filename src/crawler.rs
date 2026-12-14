use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::{Duration, Instant},
};

use futures_util::{Stream, StreamExt, stream::FuturesUnordered};
use globset::{Glob, GlobMatcher};
use regex::Regex;
use reqwest::header::{HeaderMap, HeaderName, USER_AGENT};
use texting_robots::Robot;
use tokio::sync::{Mutex, OnceCell, mpsc};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    CrawlEvent, CrawlFailure, CrawlHandler, CrawlPolicy, CrawlStore, CrawlUrl, Error, Extractor,
    FetchRequest, Fetcher, FinishReason, HtmlExtractor, HttpFetcher, MemoryStore, Page, PageAction,
    Progress, Renderer, ResourceType, ResponseBodyPolicy, Result, Throttle, Timings,
    fetch::header_value, store::Outcome, url_key,
};

type Observer = Arc<dyn Fn(&CrawlEvent) + Send + Sync>;
type RequestHook = Arc<dyn Fn(&mut FetchRequest) -> Result<()> + Send + Sync>;
type ResponseHook = Arc<dyn Fn(&mut crate::FetchResponse) -> Result<()> + Send + Sync>;
type WillCrawl = Arc<dyn Fn(&CrawlUrl) + Send + Sync>;
type StopCondition = Arc<dyn Fn(&Progress) -> bool + Send + Sync>;
type RetryBackoff = Arc<dyn Fn(usize) -> Duration + Send + Sync>;

#[derive(Clone)]
enum UrlPattern {
    Regex(Regex),
    Glob(GlobMatcher),
}

impl UrlPattern {
    fn is_match(&self, url: &str) -> bool {
        match self {
            Self::Regex(pattern) => pattern.is_match(url),
            Self::Glob(pattern) => pattern.is_match(url),
        }
    }
}

/// Every discovered URL identity is retained until the crawl ends, so page and
/// time limits only bound memory when URL length is bounded too. RFC 9110
/// recommends supporting at least 8000 octets; common servers reject longer lines.
const MAX_URL_LENGTH: usize = 8192;

/// Same-host by default. Explicit external access does not bypass network guards.
#[derive(Clone)]
struct Scope {
    seed: Url,
    external: bool,
    subdomains: bool,
    match_www: bool,
    includes: Vec<UrlPattern>,
    excludes: Vec<UrlPattern>,
    always: Vec<UrlPattern>,
    policy: Option<Arc<dyn CrawlPolicy>>,
}

impl Scope {
    fn always(&self, url: &Url) -> bool {
        self.always
            .iter()
            .any(|pattern| pattern.is_match(url.as_str()))
    }
}

/// Patterns, robots rules and policies must judge the URL a server reads, not
/// one of its spellings. The url crate already lowercases hosts and removes
/// default ports and dot segments; this also decodes percent-encoded unreserved
/// characters, so `/%61dmin` is checked as `/admin`.
fn normalized(url: &Url) -> Cow<'_, Url> {
    let rest = &url[url::Position::BeforePath..];
    if !rest.contains('%') {
        return Cow::Borrowed(url);
    }
    let bytes = rest.as_bytes();
    let mut decoded = String::with_capacity(rest.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |byte: u8| (byte as char).to_digit(16);
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            let value = (high * 16 + low) as u8;
            if value.is_ascii_alphanumeric() || b"-._~".contains(&value) {
                decoded.push(value as char);
            } else {
                decoded.push_str(&format!("%{value:02X}"));
            }
            index += 3;
            continue;
        }
        decoded.push(bytes[index] as char);
        index += 1;
    }
    Url::parse(&format!("{}{decoded}", &url[..url::Position::BeforePath]))
        .map_or(Cow::Borrowed(url), Cow::Owned)
}

impl CrawlPolicy for Scope {
    fn should_crawl(&self, url: &Url) -> bool {
        let url = &*normalized(url);
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.as_str().len() > MAX_URL_LENGTH
        {
            return false;
        }
        if self.always(url) {
            return true;
        }
        (self.external || site_host(&self.seed, url, self.match_www, self.subdomains))
            && !self
                .excludes
                .iter()
                .any(|pattern| pattern.is_match(url.as_str()))
            && (self.includes.is_empty()
                || self
                    .includes
                    .iter()
                    .any(|pattern| pattern.is_match(url.as_str())))
            && self
                .policy
                .as_ref()
                .is_none_or(|policy| policy.should_crawl(url))
    }
}

/// Whether a URL's host is the seed's, or one that `match_www` or
/// `include_subdomains` admits.
fn site_host(seed: &Url, url: &Url, match_www: bool, subdomains: bool) -> bool {
    let base = seed.host_str().unwrap_or("");
    let host = url.host_str().unwrap_or("");
    let base_without_www = base.strip_prefix("www.").unwrap_or(base);
    let host_without_www = host.strip_prefix("www.").unwrap_or(host);
    let same_host = host == base || (match_www && host_without_www == base_without_www);
    let subdomain = subdomains
        && host_without_www
            .strip_suffix(base_without_www)
            .is_some_and(|prefix| prefix.ends_with('.'));
    same_host || subdomain
}

/// Credentials go only to the crawled site and the hosts named with
/// `send_credentials_to_hosts`, never over http when the seed uses https.
/// Widening crawl scope with `allow_external_links` does not widen this.
struct CredentialScope {
    seed: Url,
    match_www: bool,
    subdomains: bool,
    hosts: Vec<String>,
}

impl CrawlPolicy for CredentialScope {
    fn should_crawl(&self, url: &Url) -> bool {
        if !matches!(url.scheme(), "http" | "https")
            || (self.seed.scheme() == "https" && url.scheme() != "https")
        {
            return false;
        }
        let host = url.host_str().unwrap_or("");
        self.hosts.iter().any(|allowed| allowed == host)
            || site_host(&self.seed, url, self.match_www, self.subdomains)
    }
}

struct Config {
    seed: Url,
    seeds: Vec<CrawlUrl>,
    scope: Arc<Scope>,
    concurrency: usize,
    max_pages: Option<usize>,
    max_pages_total: Option<usize>,
    max_depth: Option<usize>,
    time_limit: Option<Duration>,
    time_limit_total: Option<Duration>,
    timeout: Duration,
    max_bytes: usize,
    body_policy: ResponseBodyPolicy,
    event_buffer: usize,
    respect_robots: bool,
    delay: Duration,
    retries: usize,
    retry_delay: Duration,
    retry_backoff: Option<RetryBackoff>,
    headers: HeaderMap,
    credential_hosts: Vec<String>,
    credentials: Arc<dyn CrawlPolicy>,
    user_agent: String,
    mime_types: Vec<String>,
    fetcher: Arc<dyn Fetcher>,
    extractor: Arc<dyn Extractor>,
    renderer: Option<Arc<dyn Renderer>>,
    throttle: Option<Arc<dyn Throttle>>,
    request_hooks: Vec<RequestHook>,
    response_hooks: Vec<ResponseHook>,
    will_crawl: Vec<WillCrawl>,
    stop_when: Option<StopCondition>,
    handler: Option<Arc<dyn CrawlHandler>>,
    discover_sitemaps: bool,
    map_only: bool,
    render_mode: crate::render::RenderMode,
    observers: Vec<Observer>,
    store: Arc<dyn CrawlStore>,
    max_origins: usize,
}

/// Configure a crawl, then validate the settings with [`Self::build`].
#[must_use = "build the configured crawler before starting a crawl"]
pub struct CrawlerBuilder {
    config: Config,
    error: Option<Error>,
}

/// Configured engine. Consumed by `crawl` so a scheduler cannot accidentally be
/// started twice on the same instance. Custom shared stores require the same care.
#[must_use = "call crawl to start the configured crawler"]
pub struct Crawler {
    config: Config,
}

impl Crawler {
    pub fn builder(seed: impl AsRef<str>) -> Result<CrawlerBuilder> {
        Self::builder_with_scheme(seed, "https")
    }

    /// A missing scheme defaults to HTTPS; opt into HTTP explicitly for sites
    /// that require it. Explicit non-HTTP schemes are always rejected.
    pub fn builder_with_scheme(seed: impl AsRef<str>, scheme: &str) -> Result<CrawlerBuilder> {
        if !matches!(scheme, "http" | "https") {
            return Err(Error::Configuration(
                "default scheme must be http or https".into(),
            ));
        }
        let raw = seed.as_ref();
        let normalized = if raw.contains("://") {
            raw.to_owned()
        } else if raw.starts_with("//") {
            format!("{scheme}:{raw}")
        } else {
            format!("{scheme}://{raw}")
        };
        let seed = Url::parse(&normalized).map_err(|e| Error::Configuration(e.to_string()))?;
        if !matches!(seed.scheme(), "http" | "https")
            || seed.host_str().is_none()
            || !seed.username().is_empty()
            || seed.password().is_some()
        {
            return Err(Error::Configuration(
                "seed must be an HTTP(S) URL without credentials".into(),
            ));
        }
        let scope = Arc::new(Scope {
            seed: seed.clone(),
            external: false,
            subdomains: false,
            match_www: false,
            includes: Vec::new(),
            excludes: Vec::new(),
            always: Vec::new(),
            policy: None,
        });
        let user_agent = "SpatieCrawler/0.1".to_owned();
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, header_value(&user_agent)?);
        Ok(CrawlerBuilder {
            config: Config {
                seed,
                seeds: Vec::new(),
                scope,
                concurrency: 10,
                max_pages: None,
                max_pages_total: None,
                max_depth: None,
                time_limit: None,
                time_limit_total: None,
                timeout: Duration::from_secs(30),
                max_bytes: 2 * 1024 * 1024,
                body_policy: ResponseBodyPolicy::Reject,
                event_buffer: 8,
                respect_robots: true,
                delay: Duration::ZERO,
                retries: 2,
                retry_delay: Duration::from_millis(500),
                retry_backoff: None,
                headers,
                credential_hosts: Vec::new(),
                credentials: Arc::new(|_: &Url| false),
                user_agent,
                mime_types: Vec::new(),
                fetcher: Arc::new(HttpFetcher::builder().build()?),
                extractor: Arc::new(HtmlExtractor::default()),
                renderer: None,
                throttle: None,
                request_hooks: Vec::new(),
                response_hooks: Vec::new(),
                will_crawl: Vec::new(),
                stop_when: None,
                handler: None,
                discover_sitemaps: false,
                map_only: false,
                render_mode: crate::render::RenderMode::Always,
                observers: Vec::new(),
                store: Arc::new(MemoryStore::default()),
                max_origins: 1024,
            },
            error: None,
        })
    }

    /// Starts a background scheduler on the current Tokio runtime. Dropping the
    /// stream cancels pending work; a checkpoint recovers claims on the next run.
    pub fn crawl(self) -> Crawl {
        let (sender, receiver) = mpsc::channel(self.config.event_buffer);
        let cancellation = CancellationToken::new();
        let token = cancellation.clone();
        tokio::spawn(async move {
            let start = Instant::now();
            let mut engine = Engine {
                config: self.config,
                origins: Mutex::new(HashMap::new()),
                retries: 0,
                start,
                prior_elapsed: Duration::ZERO,
                prior_attempts: 0,
                initialized: false,
                malformed: 0,
            };
            let result = {
                let run = engine.run(&sender);
                tokio::pin!(run);
                tokio::select! {
                    biased;
                    _ = token.cancelled() => Ok(FinishReason::Cancelled),
                    result = &mut run => result,
                }
            };
            let (mut reason, mut error) = match result {
                Ok(reason) => (reason, None),
                Err(error) => (FinishReason::Failed, Some(error.to_string())),
            };
            if engine.initialized
                && let Err(recovery_error) = engine.config.store.recover().await
            {
                reason = FinishReason::Failed;
                error = Some(recovery_error.to_string());
            }
            if engine.initialized
                && let Err(budget_error) = engine.config.store.add_elapsed(start.elapsed()).await
            {
                reason = FinishReason::Failed;
                error = Some(budget_error.to_string());
            }
            let progress = match engine.progress().await {
                Ok(progress) => progress,
                Err(count_error) => {
                    reason = FinishReason::Failed;
                    error = Some(count_error.to_string());
                    Progress::default()
                }
            };
            engine
                .emit(
                    &sender,
                    CrawlEvent::Finished {
                        reason,
                        progress,
                        error,
                    },
                )
                .await;
        });
        Crawl {
            receiver,
            cancellation,
        }
    }
}

impl CrawlerBuilder {
    /// Add independent roots, or a batch of pages with `max_depth(0)`. Relative
    /// references resolve against the primary seed; scope still applies.
    pub fn seed_urls(mut self, urls: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        for url in urls {
            match self.config.seed.join(url.as_ref()) {
                Ok(url) => self.config.seeds.push(CrawlUrl::seed(url)),
                Err(error) => self.error = Some(Error::Configuration(error.to_string())),
            }
        }
        self
    }

    /// Discover robots.txt Sitemap declarations and the conventional sitemap.xml.
    /// XML indexes are traversed with the regular policy, limits and deduplication.
    pub fn discover_sitemaps(mut self, discover: bool) -> Self {
        self.config.discover_sitemaps = discover;
        self
    }

    /// Fetch the primary page and sitemaps, but only record their target URLs.
    /// Discovery does not imply those targets are reachable or indexable.
    pub fn map_only(mut self, enabled: bool) -> Self {
        self.config.map_only = enabled;
        self
    }

    pub fn concurrency(mut self, count: usize) -> Self {
        self.config.concurrency = count;
        self
    }
    /// Fetched URLs in this execution, including failures, MIME and noindex skips.
    /// URLs refused before fetching (scope, depth, robots.txt) do not count.
    /// Stored counts remain cumulative across resumed executions.
    pub fn max_pages(mut self, count: usize) -> Self {
        self.config.max_pages = Some(count);
        self
    }
    /// Persistent URL-job budget across resumed executions, including cancelled
    /// attempts. Retries within one URL job do not consume another slot.
    pub fn max_pages_total(mut self, count: usize) -> Self {
        self.config.max_pages_total = Some(count);
        self
    }
    pub fn max_depth(mut self, depth: usize) -> Self {
        self.config.max_depth = Some(depth);
        self
    }
    pub fn time_limit(mut self, limit: Duration) -> Self {
        self.config.time_limit = Some(limit);
        self
    }
    pub fn time_limit_total(mut self, limit: Duration) -> Self {
        self.config.time_limit_total = Some(limit);
        self
    }
    pub fn request_timeout(mut self, timeout: Duration) -> Self {
        self.config.timeout = timeout;
        self
    }
    pub fn max_response_bytes(mut self, bytes: usize) -> Self {
        self.config.max_bytes = bytes;
        self
    }
    /// Reject oversized bodies by default, or retain a prefix for extraction.
    pub fn response_body_policy(mut self, policy: ResponseBodyPolicy) -> Self {
        self.config.body_policy = policy;
        self
    }
    pub fn event_buffer(mut self, count: usize) -> Self {
        self.config.event_buffer = count;
        self
    }
    pub fn respect_robots(mut self, respect: bool) -> Self {
        self.config.respect_robots = respect;
        self
    }
    /// Minimum spacing between request starts, per origin. robots Crawl-delay can
    /// increase this interval; it cannot be disabled by a shorter explicit delay.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.config.delay = delay;
        self
    }
    pub fn retries(mut self, retries: usize) -> Self {
        self.config.retries = retries;
        self
    }
    pub fn retry_delay(mut self, delay: Duration) -> Self {
        self.config.retry_delay = delay;
        self.config.retry_backoff = None;
        self
    }
    /// Override retry pacing. The first retry is numbered 1; Retry-After remains
    /// a lower bound. Calling `retry_delay` restores linear pacing.
    pub fn retry_backoff(
        mut self,
        backoff: impl Fn(usize) -> Duration + Send + Sync + 'static,
    ) -> Self {
        self.config.retry_backoff = Some(Arc::new(backoff));
        self
    }
    pub fn max_origins(mut self, count: usize) -> Self {
        self.config.max_origins = count;
        self
    }
    pub fn allow_external_links(mut self, allow: bool) -> Self {
        Arc::make_mut(&mut self.config.scope).external = allow;
        self
    }
    pub fn include_subdomains(mut self, include: bool) -> Self {
        Arc::make_mut(&mut self.config.scope).subdomains = include;
        self
    }
    pub fn match_www(mut self, yes: bool) -> Self {
        Arc::make_mut(&mut self.config.scope).match_www = yes;
        self
    }
    pub fn should_crawl(self, policy: impl Fn(&Url) -> bool + Send + Sync + 'static) -> Self {
        self.crawl_policy(policy)
    }
    pub fn crawl_policy(mut self, policy: impl CrawlPolicy + 'static) -> Self {
        Arc::make_mut(&mut self.config.scope).policy = Some(Arc::new(policy));
        self
    }
    /// Patterns are regular expressions matched against the entire URL.
    pub fn include(mut self, pattern: &str) -> Self {
        match Regex::new(pattern) {
            Ok(regex) => Arc::make_mut(&mut self.config.scope)
                .includes
                .push(UrlPattern::Regex(regex)),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    pub fn exclude(mut self, pattern: &str) -> Self {
        match Regex::new(pattern) {
            Ok(regex) => Arc::make_mut(&mut self.config.scope)
                .excludes
                .push(UrlPattern::Regex(regex)),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    /// Overrides scope, filters and robots checks, but never network/size limits.
    pub fn always_crawl(mut self, pattern: &str) -> Self {
        match Regex::new(pattern) {
            Ok(regex) => Arc::make_mut(&mut self.config.scope)
                .always
                .push(UrlPattern::Regex(regex)),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    /// Glob patterns match the full URL; `*` also matches path separators.
    pub fn include_glob(mut self, pattern: &str) -> Self {
        match Glob::new(pattern) {
            Ok(glob) => Arc::make_mut(&mut self.config.scope)
                .includes
                .push(UrlPattern::Glob(glob.compile_matcher())),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    pub fn exclude_glob(mut self, pattern: &str) -> Self {
        match Glob::new(pattern) {
            Ok(glob) => Arc::make_mut(&mut self.config.scope)
                .excludes
                .push(UrlPattern::Glob(glob.compile_matcher())),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    pub fn always_crawl_glob(mut self, pattern: &str) -> Self {
        match Glob::new(pattern) {
            Ok(glob) => Arc::make_mut(&mut self.config.scope)
                .always
                .push(UrlPattern::Glob(glob.compile_matcher())),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    pub fn user_agent(mut self, value: &str) -> Self {
        self.config.user_agent = value.into();
        match header_value(value) {
            Ok(value) => {
                self.config.headers.insert(USER_AGENT, value);
            }
            Err(error) => self.error = Some(error),
        }
        self
    }
    pub fn header(mut self, name: &str, value: &str) -> Self {
        match (HeaderName::from_bytes(name.as_bytes()), header_value(value)) {
            (Ok(name), Ok(value)) if name != USER_AGENT => {
                self.config.headers.insert(name, value);
            }
            (Ok(name), Ok(_)) if name == USER_AGENT => return self.user_agent(value),
            _ => self.error = Some(Error::Configuration("invalid request header".into())),
        }
        self
    }
    /// Also send credentials to these hosts. By default, headers other than
    /// `User-Agent`, Basic authentication and default query parameters only go
    /// to the seed's host plus what `match_www` and `include_subdomains` admit.
    pub fn send_credentials_to_hosts(
        mut self,
        hosts: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Self {
        for host in hosts {
            let host = host.as_ref().trim();
            match Url::parse(&format!("http://{host}/")) {
                Ok(url) if url.host_str().is_some() && url.path() == "/" => self
                    .config
                    .credential_hosts
                    .push(url.host_str().unwrap_or_default().to_owned()),
                _ => {
                    self.error = Some(Error::Configuration(format!(
                        "invalid credential host {host:?}"
                    )))
                }
            }
        }
        self
    }
    pub fn bearer_token(self, token: &str) -> Self {
        self.header("authorization", &format!("Bearer {token}"))
    }
    pub fn allowed_mime_types(
        mut self,
        types: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.config.mime_types = types.into_iter().map(Into::into).collect();
        self
    }
    pub fn fetcher(mut self, fetcher: impl Fetcher + 'static) -> Self {
        self.config.fetcher = Arc::new(fetcher);
        self
    }
    pub fn extractor(mut self, extractor: impl Extractor + 'static) -> Self {
        self.config.extractor = Arc::new(extractor);
        self
    }
    pub fn renderer(mut self, renderer: impl Renderer + 'static) -> Self {
        self.config.renderer = Some(Arc::new(renderer));
        self
    }
    pub fn render_mode(mut self, mode: crate::render::RenderMode) -> Self {
        self.config.render_mode = mode;
        self
    }
    pub fn throttle(mut self, throttle: impl Throttle + 'static) -> Self {
        self.config.throttle = Some(Arc::new(throttle));
        self
    }
    pub fn store(mut self, store: impl CrawlStore + 'static) -> Self {
        self.config.store = Arc::new(store);
        self
    }
    /// Share a store with code that enqueues roots or reads counts. A store must
    /// still have only one scheduler; concurrent crawls need independent stores.
    pub fn shared_store(mut self, store: Arc<dyn CrawlStore>) -> Self {
        self.config.store = store;
        self
    }
    pub fn handler(mut self, handler: impl CrawlHandler + 'static) -> Self {
        self.config.handler = Some(Arc::new(handler));
        self
    }
    pub fn stop_when(
        mut self,
        condition: impl Fn(&Progress) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.config.stop_when = Some(Arc::new(condition));
        self
    }
    pub fn on_will_crawl(mut self, observer: impl Fn(&CrawlUrl) + Send + Sync + 'static) -> Self {
        self.config.will_crawl.push(Arc::new(observer));
        self
    }
    /// Runs after fetching/rendering, before extraction. Hooks compose in their
    /// registration order, and may replace the body or headers.
    pub fn configure_response(
        mut self,
        hook: impl Fn(&mut crate::FetchResponse) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.config.response_hooks.push(Arc::new(hook));
        self
    }
    pub fn configure_request(
        mut self,
        hook: impl Fn(&mut FetchRequest) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.config.request_hooks.push(Arc::new(hook));
        self
    }
    /// Observers should be fast. Use the async event stream for slow I/O.
    pub fn on_event(mut self, observer: impl Fn(&CrawlEvent) + Send + Sync + 'static) -> Self {
        self.config.observers.push(Arc::new(observer));
        self
    }
    pub fn build(mut self) -> Result<Crawler> {
        self.config.credentials = Arc::new(CredentialScope {
            seed: self.config.seed.clone(),
            match_www: self.config.scope.match_www,
            subdomains: self.config.scope.subdomains,
            hosts: self.config.credential_hosts.clone(),
        });
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.config.concurrency == 0
            || self.config.event_buffer == 0
            || self.config.max_bytes == 0
            || self.config.max_origins == 0
            || self.config.timeout.is_zero()
        {
            return Err(Error::Configuration(
                "concurrency, buffers, response size, origins and timeout must be positive".into(),
            ));
        }
        Ok(Crawler {
            config: self.config,
        })
    }
}

/// A bounded asynchronous event stream. Call `cancel` and keep draining to receive
/// the final checkpoint/progress event. `cancellation_token` works across tasks.
#[must_use = "drain the event stream; dropping it cancels the crawl"]
pub struct Crawl {
    receiver: mpsc::Receiver<CrawlEvent>,
    cancellation: CancellationToken,
}

impl Crawl {
    pub async fn next(&mut self) -> Option<CrawlEvent> {
        self.receiver.recv().await
    }
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }
}

impl Stream for Crawl {
    type Item = CrawlEvent;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.receiver.poll_recv(cx)
    }
}

impl Drop for Crawl {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

struct Origin {
    robots: OnceCell<RobotsData>,
    next_request: Mutex<tokio::time::Instant>,
}

struct RobotsData {
    rules: Option<Robot>,
    sitemaps: Vec<Url>,
}

struct Engine {
    config: Config,
    origins: Mutex<HashMap<String, Arc<Origin>>>,
    retries: usize,
    start: Instant,
    prior_elapsed: Duration,
    prior_attempts: usize,
    initialized: bool,
    malformed: usize,
}

enum Work {
    Page(Box<Page>),
    Failed(Box<CrawlFailure>),
    Skipped { reason: String, attempts: usize },
    Mapped,
}

impl Work {
    fn failed(
        url: &CrawlUrl,
        error: Error,
        attempts: usize,
        timings: Timings,
        response: Option<crate::FetchResponse>,
    ) -> Self {
        Self::Failed(Box::new(CrawlFailure {
            url: url.clone(),
            kind: error.kind(),
            error: error.to_string(),
            attempts,
            response: response.map(Box::new),
            timings,
        }))
    }
}

impl Engine {
    async fn emit(&self, sender: &mpsc::Sender<CrawlEvent>, event: CrawlEvent) {
        for observer in &self.config.observers {
            observer(&event);
        }
        let _ = sender.send(event).await;
    }

    async fn progress(&self) -> Result<Progress> {
        let counts = self.config.store.counts().await?;
        let budget = self.config.store.budget().await?;
        Ok(Progress {
            discovered: counts.discovered,
            queued: counts.queued,
            in_flight: counts.in_flight,
            succeeded: counts.succeeded,
            failed: counts.failed,
            skipped: counts.skipped,
            retries: self.retries,
            attempted: budget.attempted,
            mapped: counts.mapped,
            malformed: self.malformed,
            elapsed_ms: millis(self.start.elapsed()),
            total_elapsed_ms: millis(self.prior_elapsed.saturating_add(self.start.elapsed())),
        })
    }

    async fn run(&mut self, sender: &mpsc::Sender<CrawlEvent>) -> Result<FinishReason> {
        self.config
            .store
            .initialize(&url_key(&self.config.seed))
            .await?;
        self.initialized = true;
        let budget = self.config.store.budget().await?;
        self.prior_attempts = budget.attempted;
        self.prior_elapsed = Duration::from_millis(budget.elapsed_ms);
        self.config.store.recover().await?;
        let mut seeds = std::mem::take(&mut self.config.seeds);
        seeds.insert(0, CrawlUrl::seed(self.config.seed.clone()));
        self.config.store.enqueue(seeds).await?;
        self.emit(
            sender,
            CrawlEvent::Started {
                progress: self.progress().await?,
            },
        )
        .await;
        let limit = self
            .config
            .time_limit
            .into_iter()
            .chain(
                self.config
                    .time_limit_total
                    .map(|limit| limit.saturating_sub(self.prior_elapsed)),
            )
            .min()
            .map(|limit| limit.saturating_sub(self.start.elapsed()));
        if limit.is_some_and(|limit| limit.is_zero()) {
            return Ok(FinishReason::TimeLimit);
        }
        let deadline = limit.map(|duration| tokio::time::Instant::now() + duration);
        let run = self.run_queue(sender);
        if let Some(deadline) = deadline {
            match tokio::time::timeout_at(deadline, run).await {
                Ok(result) => result,
                Err(_) => Ok(FinishReason::TimeLimit),
            }
        } else {
            run.await
        }
    }

    async fn run_queue(&mut self, sender: &mpsc::Sender<CrawlEvent>) -> Result<FinishReason> {
        let limit = self
            .config
            .max_pages
            .into_iter()
            .chain(
                self.config
                    .max_pages_total
                    .map(|limit| limit.saturating_sub(self.prior_attempts)),
            )
            .min();
        if limit == Some(0) {
            return self.out_of_work().await;
        }
        // An out-of-scope seed is never fetched, so its robots.txt must not be either:
        // that request would carry the configured headers to the seed's host.
        if self.config.discover_sitemaps && self.config.scope.should_crawl(&self.config.seed) {
            let origin = self.origin(&self.config.seed).await?;
            let robots = robots(&self.config, &origin, &self.config.seed).await;
            let mut sitemaps = robots.sitemaps.clone();
            sitemaps.push(
                self.config
                    .seed
                    .join("/sitemap.xml")
                    .map_err(|error| Error::Configuration(error.to_string()))?,
            );
            self.config
                .store
                .enqueue(
                    sitemaps
                        .into_iter()
                        .filter(|url| self.config.scope.should_crawl(url))
                        .map(|url| {
                            let mut discovered = CrawlUrl::seed(url);
                            discovered.resource_type = ResourceType::Sitemap;
                            discovered.found_on = Some(self.config.seed.clone());
                            discovered
                        })
                        .collect(),
                )
                .await?;
        }
        let mut in_flight = FuturesUnordered::new();
        let mut scheduled = 0usize;
        // A URL keeps the depth of its first discovery. With a depth limit that
        // must be its shortest path, so a deeper URL only starts once every
        // shallower job has completed and queued its links. Until then, the
        // claimed deeper URL is held here.
        let mut held: Option<CrawlUrl> = None;
        let mut depths = BTreeMap::<usize, usize>::new();
        loop {
            if let Some(condition) = &self.config.stop_when
                && condition(&self.progress().await?)
            {
                return Ok(FinishReason::Stopped);
            }
            while in_flight.len() < self.config.concurrency
                && limit.is_none_or(|limit| scheduled < limit)
            {
                let url = match held.take() {
                    Some(url) => url,
                    None => match self.config.store.claim().await? {
                        Some(url) => url,
                        None => break,
                    },
                };
                if !self.config.scope.should_crawl(&url.url)
                    || self.config.max_depth.is_some_and(|depth| url.depth > depth)
                {
                    self.config
                        .store
                        .complete(&url, Outcome::Skipped, Vec::new())
                        .await?;
                    self.emit(
                        sender,
                        CrawlEvent::Skipped {
                            url,
                            reason: "scope or depth policy".into(),
                            progress: self.progress().await?,
                        },
                    )
                    .await;
                    continue;
                }
                if self.config.max_depth.is_some()
                    && depths
                        .first_key_value()
                        .is_some_and(|(shallowest, _)| url.depth > *shallowest)
                {
                    held = Some(url);
                    break;
                }
                let origin = self.origin(&url.url).await?;
                let config = &self.config;
                scheduled += 1;
                *depths.entry(url.depth).or_default() += 1;
                in_flight.push(async move {
                    let result = process(config, origin, &url).await;
                    (url, result)
                });
            }
            let Some((url, mut result)) = in_flight.next().await else {
                return self.out_of_work().await;
            };
            if let Some(count) = depths.get_mut(&url.depth) {
                *count -= 1;
                if *count == 0 {
                    depths.remove(&url.depth);
                }
            }
            let mut stop = false;
            if let Some(handler) = &self.config.handler {
                match &mut result {
                    Work::Page(page) => match handler.page(page).await {
                        Ok(PageAction::Continue) => {}
                        Ok(PageAction::Stop) => stop = true,
                        Ok(PageAction::Skip(reason)) => {
                            result = Work::Skipped {
                                reason,
                                attempts: page.attempts,
                            }
                        }
                        Err(error) => {
                            result =
                                Work::failed(&url, error, page.attempts, page.timings.clone(), None)
                        }
                    },
                    Work::Failed(failure) => handler.failed(failure).await?,
                    _ => {}
                }
            }
            let discoveries = match &result {
                Work::Page(page)
                    if (!self.config.respect_robots || page.document.may_follow)
                        && self.config.max_depth.is_none_or(|depth| url.depth < depth) =>
                {
                    page.document
                        .links
                        .iter()
                        .filter(|link| self.config.scope.should_crawl(&link.url))
                        .map(|link| CrawlUrl {
                            url: link.url.clone(),
                            found_on: Some(page.final_url.clone()),
                            link_text: link.link_text.clone(),
                            depth: if page.document.is_sitemap {
                                url.depth
                            } else {
                                url.depth + 1
                            },
                            resource_type: link.resource_type,
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            let discoveries = self.within_total_budget(discoveries).await?;
            let outcome = match &result {
                Work::Page(page) if self.config.respect_robots && !page.document.may_index => {
                    Outcome::Skipped
                }
                Work::Page(_) => Outcome::Succeeded,
                Work::Failed(_) => Outcome::Failed,
                Work::Mapped => {
                    scheduled -= 1;
                    Outcome::Mapped
                }
                Work::Skipped { attempts, .. } => {
                    if *attempts == 0 {
                        scheduled -= 1;
                    }
                    self.retries += attempts.saturating_sub(1);
                    Outcome::Skipped
                }
            };
            self.config
                .store
                .complete(&url, outcome, discoveries)
                .await?;
            if let Work::Page(page) = &result {
                self.retries += page.attempts.saturating_sub(1);
            }
            if let Work::Failed(failure) = &result {
                self.retries += failure.attempts.saturating_sub(1);
            }
            if let Work::Page(page) = &result
                && (!self.config.respect_robots || page.document.may_follow)
            {
                for malformed in &page.document.malformed_links {
                    self.malformed += 1;
                    self.emit(
                        sender,
                        CrawlEvent::MalformedUrl {
                            url: malformed.url.clone(),
                            found_on: page.final_url.clone(),
                            error: malformed.error.clone(),
                            resource_type: malformed.resource_type,
                            link_text: malformed.link_text.clone(),
                            progress: self.progress().await?,
                        },
                    )
                    .await;
                }
            }
            let progress = self.progress().await?;
            let event = match result {
                Work::Page(page) if self.config.respect_robots && !page.document.may_index => {
                    CrawlEvent::Skipped {
                        url,
                        reason: "noindex".into(),
                        progress,
                    }
                }
                Work::Page(page) => CrawlEvent::Page { page, progress },
                Work::Failed(failure) => CrawlEvent::Failed {
                    url,
                    error: failure.error,
                    kind: failure.kind,
                    attempts: failure.attempts,
                    response: failure.response,
                    timings: failure.timings,
                    progress,
                },
                Work::Mapped => CrawlEvent::Discovered { url, progress },
                Work::Skipped { reason, .. } => CrawlEvent::Skipped {
                    url,
                    reason,
                    progress,
                },
            };
            self.emit(sender, event).await;
            if stop {
                return Ok(FinishReason::Stopped);
            }
        }
    }

    /// Discoveries beyond an exhausted total budget are not queued, so an empty
    /// queue does not mean the crawl is complete in that case.
    async fn out_of_work(&self) -> Result<FinishReason> {
        let exhausted = match self.config.max_pages_total {
            Some(total) => self.config.store.budget().await?.attempted >= total,
            None => false,
        };
        Ok(
            if exhausted || self.config.store.counts().await?.queued > 0 {
                FinishReason::PageLimit
            } else {
                FinishReason::Completed
            },
        )
    }

    /// URLs beyond the cumulative page budget would never be fetched. Stop
    /// queueing them once attempted plus queued URLs fill that budget, so a
    /// linked host cannot grow the frontier without bound.
    async fn within_total_budget(&self, mut discoveries: Vec<CrawlUrl>) -> Result<Vec<CrawlUrl>> {
        if let Some(total) = self.config.max_pages_total
            && !discoveries.is_empty()
        {
            let attempted = self.config.store.budget().await?.attempted;
            let queued = self.config.store.counts().await?.queued;
            discoveries.truncate(total.saturating_sub(attempted.saturating_add(queued)));
        }
        Ok(discoveries)
    }

    async fn origin(&self, url: &Url) -> Result<Arc<Origin>> {
        let mut origins = self.origins.lock().await;
        let key = url.origin().ascii_serialization();
        if let Some(origin) = origins.get(&key) {
            return Ok(origin.clone());
        }
        if origins.len() >= self.config.max_origins {
            return Err(Error::Configuration(
                "maximum distinct origins reached".into(),
            ));
        }
        let origin = Arc::new(Origin {
            robots: OnceCell::new(),
            next_request: Mutex::new(tokio::time::Instant::now()),
        });
        origins.insert(key, origin.clone());
        Ok(origin)
    }
}

async fn pace(config: &Config, origin: &Origin, url: &Url, robots_delay: Duration) {
    let delay = config.delay.max(robots_delay);
    {
        let mut next = origin.next_request.lock().await;
        if *next > tokio::time::Instant::now() {
            tokio::time::sleep_until(*next).await;
        }
        *next = tokio::time::Instant::now() + delay;
    }
    if let Some(throttle) = &config.throttle {
        throttle.wait(url).await;
    }
}

fn request(config: &Config, url: Url) -> FetchRequest {
    let headers = if config.credentials.should_crawl(&url) {
        config.headers.clone()
    } else {
        config
            .headers
            .get(USER_AGENT)
            .map(|user_agent| HeaderMap::from_iter([(USER_AGENT, user_agent.clone())]))
            .unwrap_or_default()
    };
    FetchRequest {
        url,
        headers,
        max_bytes: config.max_bytes,
        body_policy: config.body_policy,
        timeout: config.timeout,
        redirect_policy: config.scope.clone(),
        credential_policy: config.credentials.clone(),
    }
}

async fn robots<'a>(config: &Config, origin: &'a Origin, url: &Url) -> &'a RobotsData {
    origin
        .robots
        .get_or_init(|| async {
            let robots_url = url
                .join("/robots.txt")
                .expect("HTTP origin can resolve robots.txt");
            let mut request = request(config, robots_url);
            // Path filters must not prevent reading the origin's robots file.
            let expected_origin = url.origin();
            request.redirect_policy = Arc::new(move |url: &Url| url.origin() == expected_origin);
            let response = fetch(config, request).await;
            let sitemaps = response
                .as_ref()
                .ok()
                .filter(|response| response.status < 400)
                .map(|response| {
                    response
                        .text()
                        .lines()
                        .filter_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if !name.trim().eq_ignore_ascii_case("sitemap") {
                                return None;
                            }
                            let value = value.split('#').next()?.trim();
                            url.join(value)
                                .ok()
                                .filter(|url| matches!(url.scheme(), "http" | "https"))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let rules = match response {
                Ok(response)
                    if response.status == 401
                        || response.status == 403
                        || response.status >= 500 =>
                {
                    Robot::new(&config.user_agent, b"User-agent: *\nDisallow: /").ok()
                }
                Ok(response) if response.status < 400 => {
                    Robot::new(&config.user_agent, &response.body).ok()
                }
                Ok(_) => None,
                Err(_) => Robot::new(&config.user_agent, b"User-agent: *\nDisallow: /").ok(),
            };
            RobotsData { rules, sitemaps }
        })
        .await
}

async fn process(config: &Config, origin: Arc<Origin>, url: &CrawlUrl) -> Work {
    let rules = if config.respect_robots && !config.scope.always(&url.url) {
        robots(config, &origin, &url.url).await.rules.as_ref()
    } else {
        None
    };
    if rules.is_some_and(|robot| !robot.allowed(normalized(&url.url).as_str())) {
        return Work::Skipped {
            reason: "robots.txt".into(),
            attempts: 0,
        };
    }
    if config.map_only && url.found_on.is_some() && url.resource_type != ResourceType::Sitemap {
        return Work::Mapped;
    }
    let robots_delay = rules
        .and_then(|robot| robot.delay)
        .map(|delay| Duration::from_secs_f32(delay.clamp(0.0, 86400.0)))
        .unwrap_or_default();
    let mut timings = Timings::default();
    let mut attempts = 0;
    let (mut response, fetch_request) = loop {
        attempts += 1;
        pace(config, &origin, &url.url, robots_delay).await;
        let mut request = request(config, url.url.clone());
        for hook in &config.request_hooks {
            if let Err(error) = hook(&mut request) {
                return Work::failed(url, error, attempts, timings, None);
            }
        }
        if !config.scope.should_crawl(&request.url) || request.url.origin() != url.url.origin() {
            return Work::failed(
                url,
                Error::Policy(
                    "request hook changed URL outside crawl policy or original origin".into(),
                ),
                attempts,
                timings,
                None,
            );
        }
        if !config.scope.always(&request.url)
            && rules.is_some_and(|robot| !robot.allowed(normalized(&request.url).as_str()))
        {
            return Work::Skipped {
                reason: "robots.txt".into(),
                attempts: attempts - 1,
            };
        }
        if attempts == 1 {
            if let Err(error) = config.store.record_attempt().await {
                return Work::failed(url, error, attempts, timings, None);
            }
            for observer in &config.will_crawl {
                observer(url);
            }
        }
        let start = Instant::now();
        let result = fetch(config, request.clone()).await;
        let elapsed = start.elapsed();
        timings.fetch_ms += millis(elapsed);
        let status = result.as_ref().ok().map(|response| response.status);
        if let Some(throttle) = &config.throttle {
            throttle.observe(&url.url, status, elapsed);
        }
        let retryable = match &result {
            Ok(response) => response.status == 429 || response.status >= 500,
            Err(Error::Request(_) | Error::Timeout(_) | Error::Connection(_)) => true,
            _ => false,
        };
        if retryable && attempts <= config.retries {
            let retry_after = result
                .as_ref()
                .ok()
                .and_then(|response| response.headers.get("retry-after"))
                .and_then(|value| value.to_str().ok())
                .and_then(|value| {
                    value
                        .parse::<u64>()
                        .ok()
                        .map(Duration::from_secs)
                        .or_else(|| {
                            httpdate::parse_http_date(value).ok().map(|date| {
                                date.duration_since(std::time::SystemTime::now())
                                    .unwrap_or_default()
                            })
                        })
                })
                .unwrap_or_default();
            let backoff = config.retry_backoff.as_ref().map_or_else(
                || config.retry_delay.saturating_mul(attempts as u32),
                |backoff| backoff(attempts),
            );
            tokio::time::sleep(backoff.max(retry_after)).await;
            continue;
        }
        match result {
            Ok(response) => break (response, request),
            Err(error) => return Work::failed(url, error, attempts, timings, None),
        }
    };
    tracing::debug!(
        status = response.status,
        attempts,
        fetch_ms = timings.fetch_ms,
        "fetch completed"
    );
    if let Err(error) = response.limit_body(config.max_bytes, config.body_policy) {
        return Work::failed(url, error, attempts, timings, None);
    }
    let render = match config.render_mode {
        crate::render::RenderMode::Never => false,
        crate::render::RenderMode::Always => true,
        crate::render::RenderMode::Auto => {
            let text = String::from_utf8_lossy(&response.body);
            matches!(response.status, 403 | 429 | 503)
                || (text.contains("<script")
                    && (text.len() < 2048
                        || text.contains("id=\"root\"")
                        || text.contains("id=\"app\"")
                        || text.contains("enable JavaScript")))
        }
    };
    // A redirect that reaches this point was not followed. A browser would
    // follow it anyway, also outside the crawl scope, so it is never rendered.
    if let Some(renderer) = &config.renderer
        && render
        && !response.is_redirect()
        && (response.content_type().is_empty() || response.content_type().starts_with("text/html"))
    {
        let start = Instant::now();
        match tokio::time::timeout(
            config.timeout,
            renderer.render(fetch_request, response.clone()),
        )
        .await
        {
            Ok(Ok(rendered)) => response = rendered,
            Ok(Err(error)) => return Work::failed(url, error, attempts, timings, Some(response)),
            Err(_) => {
                return Work::failed(
                    url,
                    Error::Timeout("renderer deadline exceeded".into()),
                    attempts,
                    timings,
                    Some(response),
                );
            }
        }
        timings.render_ms = millis(start.elapsed());
    }
    for hook in &config.response_hooks {
        if let Err(error) = hook(&mut response) {
            return Work::failed(url, error, attempts, timings, Some(response));
        }
    }
    if let Err(error) = response.limit_body(config.max_bytes, config.body_policy) {
        return Work::failed(url, error, attempts, timings, None);
    }
    if !config.scope.should_crawl(&response.final_url) {
        return Work::failed(
            url,
            Error::Policy("final URL refused by crawl policy".into()),
            attempts,
            timings,
            Some(response),
        );
    }
    if response.status >= 400 {
        if response.status == 404 && url.resource_type == ResourceType::Sitemap {
            return Work::Skipped {
                reason: "sitemap not found".into(),
                attempts,
            };
        }
        return Work::failed(
            url,
            Error::HttpStatus(response.status),
            attempts,
            timings,
            Some(response),
        );
    }
    if !config.mime_types.is_empty()
        && !config.mime_types.iter().any(|mime| {
            response
                .content_type()
                .split(';')
                .next()
                .unwrap_or("")
                .eq_ignore_ascii_case(mime)
        })
    {
        return Work::Skipped {
            reason: "MIME type".into(),
            attempts,
        };
    }
    let body = response.body.clone();
    let extractor = config.extractor.clone();
    let base = response.final_url.clone();
    let content_type = response.content_type().to_owned();
    let start = Instant::now();
    let mut document = match tokio::task::spawn_blocking(move || {
        extractor.extract(&String::from_utf8_lossy(&body), &base, &content_type)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => return Work::failed(url, error, attempts, timings, Some(response)),
        Err(error) => {
            return Work::failed(
                url,
                Error::Extraction(format!("extractor task failed: {error}")),
                attempts,
                timings,
                Some(response),
            );
        }
    };
    timings.extract_ms = millis(start.elapsed());
    for robots in response.headers.get_all("x-robots-tag") {
        let Ok(robots) = robots.to_str() else {
            continue;
        };
        let tokens: Vec<_> = robots
            .split(|ch: char| ch == ',' || ch.is_whitespace())
            .map(str::to_ascii_lowercase)
            .collect();
        if tokens
            .iter()
            .any(|token| token == "none" || token == "noindex")
        {
            document.may_index = false;
        }
        if tokens
            .iter()
            .any(|token| token == "none" || token == "nofollow")
        {
            document.may_follow = false;
        }
    }
    Work::Page(Box::new(Page {
        url: url.url.clone(),
        final_url: response.final_url,
        status: response.status,
        headers: response.headers,
        redirects: response.redirects,
        discovered: url.clone(),
        body: response.body,
        document,
        attempts,
        timings,
        statistics: response.statistics,
    }))
}

async fn fetch(config: &Config, request: FetchRequest) -> Result<crate::FetchResponse> {
    tokio::time::timeout(config.timeout, config.fetcher.fetch(request))
        .await
        .map_err(|_| Error::Timeout("request deadline exceeded".into()))?
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}
