use std::{
    collections::HashMap,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::{Duration, Instant},
};

use futures_util::{Stream, StreamExt, stream::FuturesUnordered};
use regex::Regex;
use reqwest::header::{HeaderMap, HeaderName, USER_AGENT};
use texting_robots::Robot;
use tokio::sync::{Mutex, OnceCell, mpsc};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    CrawlEvent, CrawlPolicy, CrawlStore, CrawlUrl, Error, Extractor, FetchRequest, Fetcher,
    FinishReason, HtmlExtractor, HttpFetcher, MemoryStore, Page, Progress, Renderer, Result,
    Throttle, Timings, fetch::header_value, store::Outcome, url_key,
};

type Observer = Arc<dyn Fn(&CrawlEvent) + Send + Sync>;
type RequestHook = Arc<dyn Fn(&mut FetchRequest) -> Result<()> + Send + Sync>;

/// Same-host by default. Explicit external access does not bypass network guards.
#[derive(Clone)]
struct Scope {
    seed: Url,
    external: bool,
    subdomains: bool,
    match_www: bool,
    includes: Vec<Regex>,
    excludes: Vec<Regex>,
    always: Vec<Regex>,
    policy: Option<Arc<dyn CrawlPolicy>>,
}

impl Scope {
    fn always(&self, url: &Url) -> bool {
        self.always
            .iter()
            .any(|pattern| pattern.is_match(url.as_str()))
    }
}

impl CrawlPolicy for Scope {
    fn should_crawl(&self, url: &Url) -> bool {
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return false;
        }
        if self.always(url) {
            return true;
        }
        let base = self.seed.host_str().unwrap_or("");
        let host = url.host_str().unwrap_or("");
        let strip_www = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_owned();
        let same_host = host == base || (self.match_www && strip_www(host) == strip_www(base));
        let subdomain =
            self.subdomains && strip_www(host).ends_with(&format!(".{}", strip_www(base)));
        (self.external || same_host || subdomain)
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

#[derive(Clone)]
struct Config {
    seed: Url,
    scope: Arc<Scope>,
    concurrency: usize,
    max_pages: Option<usize>,
    max_depth: Option<usize>,
    time_limit: Option<Duration>,
    timeout: Duration,
    max_bytes: usize,
    event_buffer: usize,
    respect_robots: bool,
    delay: Duration,
    retries: usize,
    retry_delay: Duration,
    headers: HeaderMap,
    user_agent: String,
    mime_types: Vec<String>,
    fetcher: Arc<dyn Fetcher>,
    extractor: Arc<dyn Extractor>,
    renderer: Option<Arc<dyn Renderer>>,
    throttle: Option<Arc<dyn Throttle>>,
    request_hook: Option<RequestHook>,
    observers: Vec<Observer>,
    store: Arc<dyn CrawlStore>,
    max_origins: usize,
}

pub struct CrawlerBuilder {
    config: Config,
    error: Option<Error>,
}

/// Configured engine. Consumed by `crawl` so a scheduler cannot accidentally be
/// started twice on the same instance. Custom shared stores require the same care.
pub struct Crawler {
    config: Config,
}

impl Crawler {
    pub fn builder(seed: impl AsRef<str>) -> Result<CrawlerBuilder> {
        let seed = Url::parse(seed.as_ref()).map_err(|e| Error::Configuration(e.to_string()))?;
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
                scope,
                concurrency: 10,
                max_pages: None,
                max_depth: None,
                time_limit: None,
                timeout: Duration::from_secs(30),
                max_bytes: 2 * 1024 * 1024,
                event_buffer: 8,
                respect_robots: true,
                delay: Duration::ZERO,
                retries: 2,
                retry_delay: Duration::from_millis(500),
                headers,
                user_agent,
                mime_types: Vec::new(),
                fetcher: Arc::new(HttpFetcher::builder().build()?),
                extractor: Arc::new(HtmlExtractor::default()),
                renderer: None,
                throttle: None,
                request_hook: None,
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
            if let Err(recovery_error) = engine.config.store.recover().await {
                reason = FinishReason::Failed;
                error = Some(recovery_error.to_string());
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
    pub fn max_depth(mut self, depth: usize) -> Self {
        self.config.max_depth = Some(depth);
        self
    }
    pub fn time_limit(mut self, limit: Duration) -> Self {
        self.config.time_limit = Some(limit);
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
            Ok(regex) => Arc::make_mut(&mut self.config.scope).includes.push(regex),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    pub fn exclude(mut self, pattern: &str) -> Self {
        match Regex::new(pattern) {
            Ok(regex) => Arc::make_mut(&mut self.config.scope).excludes.push(regex),
            Err(error) => self.error = Some(Error::Configuration(error.to_string())),
        }
        self
    }
    /// Overrides scope, filters and robots checks, but never network/size limits.
    pub fn always_crawl(mut self, pattern: &str) -> Self {
        match Regex::new(pattern) {
            Ok(regex) => Arc::make_mut(&mut self.config.scope).always.push(regex),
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
    pub fn throttle(mut self, throttle: impl Throttle + 'static) -> Self {
        self.config.throttle = Some(Arc::new(throttle));
        self
    }
    pub fn store(mut self, store: impl CrawlStore + 'static) -> Self {
        self.config.store = Arc::new(store);
        self
    }
    pub fn configure_request(
        mut self,
        hook: impl Fn(&mut FetchRequest) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.config.request_hook = Some(Arc::new(hook));
        self
    }
    /// Observers should be fast. Use the async event stream for slow I/O.
    pub fn on_event(mut self, observer: impl Fn(&CrawlEvent) + Send + Sync + 'static) -> Self {
        self.config.observers.push(Arc::new(observer));
        self
    }
    pub fn build(self) -> Result<Crawler> {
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
    robots: OnceCell<Option<Robot>>,
    next_request: Mutex<tokio::time::Instant>,
}

struct Engine {
    config: Config,
    origins: Mutex<HashMap<String, Arc<Origin>>>,
    retries: usize,
    start: Instant,
}

enum Work {
    Page(Box<Page>),
    Failed(String, usize),
    Skipped(String),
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
        Ok(Progress {
            discovered: counts.discovered,
            queued: counts.queued,
            in_flight: counts.in_flight,
            succeeded: counts.succeeded,
            failed: counts.failed,
            skipped: counts.skipped,
            retries: self.retries,
            elapsed_ms: millis(self.start.elapsed()),
        })
    }

    async fn run(&mut self, sender: &mpsc::Sender<CrawlEvent>) -> Result<FinishReason> {
        self.config
            .store
            .initialize(&url_key(&self.config.seed))
            .await?;
        self.config.store.recover().await?;
        self.config
            .store
            .enqueue(vec![CrawlUrl::seed(self.config.seed.clone())])
            .await?;
        self.emit(
            sender,
            CrawlEvent::Started {
                progress: self.progress().await?,
            },
        )
        .await;
        let deadline = self
            .config
            .time_limit
            .map(|duration| tokio::time::Instant::now() + duration);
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
        let mut in_flight = FuturesUnordered::new();
        let mut scheduled = 0usize;
        loop {
            while in_flight.len() < self.config.concurrency
                && self.config.max_pages.is_none_or(|limit| scheduled < limit)
            {
                let Some(url) = self.config.store.claim().await? else {
                    break;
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
                let origin = self.origin(&url.url).await?;
                let config = self.config.clone();
                scheduled += 1;
                in_flight.push(async move {
                    let result = process(config, origin, &url).await;
                    (url, result)
                });
            }
            let Some((url, result)) = in_flight.next().await else {
                return Ok(if self.config.store.counts().await?.queued > 0 {
                    FinishReason::PageLimit
                } else {
                    FinishReason::Completed
                });
            };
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
                            depth: url.depth + 1,
                            resource_type: link.resource_type,
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            let outcome = match &result {
                Work::Page(page) if self.config.respect_robots && !page.document.may_index => {
                    Outcome::Skipped
                }
                Work::Page(_) => Outcome::Succeeded,
                Work::Failed(_, _) => Outcome::Failed,
                Work::Skipped(reason) => {
                    if reason == "robots.txt" {
                        scheduled -= 1;
                    }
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
            if let Work::Failed(_, attempts) = &result {
                self.retries += attempts.saturating_sub(1);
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
                Work::Failed(error, attempts) => CrawlEvent::Failed {
                    url,
                    error,
                    attempts,
                    progress,
                },
                Work::Skipped(reason) => CrawlEvent::Skipped {
                    url,
                    reason,
                    progress,
                },
            };
            self.emit(sender, event).await;
        }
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
        tokio::time::sleep_until(*next).await;
        *next = tokio::time::Instant::now() + delay;
    }
    if let Some(throttle) = &config.throttle {
        throttle.wait(url).await;
    }
}

fn request(config: &Config, url: Url) -> FetchRequest {
    FetchRequest {
        url,
        headers: config.headers.clone(),
        max_bytes: config.max_bytes,
        timeout: config.timeout,
        redirect_policy: config.scope.clone(),
    }
}

async fn process(config: Config, origin: Arc<Origin>, url: &CrawlUrl) -> Work {
    let mut robots_delay = Duration::ZERO;
    if config.respect_robots && !config.scope.always(&url.url) {
        let robot = origin
            .robots
            .get_or_init(|| async {
                let robots_url = url.url.join("/robots.txt").ok()?;
                let mut request = request(&config, robots_url);
                // A path filter must not prevent reading the origin's robots file.
                let expected_origin = url.url.origin();
                request.redirect_policy =
                    Arc::new(move |url: &Url| url.origin() == expected_origin);
                match fetch(&config, request).await {
                    Ok(response) if response.status == 401 || response.status == 403 => {
                        Robot::new(&config.user_agent, b"User-agent: *\nDisallow: /").ok()
                    }
                    Ok(response) if response.status >= 500 => {
                        Robot::new(&config.user_agent, b"User-agent: *\nDisallow: /").ok()
                    }
                    Ok(response) if response.status < 400 => {
                        Robot::new(&config.user_agent, &response.body).ok()
                    }
                    Ok(_) => None,
                    Err(_) => Robot::new(&config.user_agent, b"User-agent: *\nDisallow: /").ok(),
                }
            })
            .await;
        if let Some(robot) = robot {
            if !robot.allowed(url.url.as_str()) {
                return Work::Skipped("robots.txt".into());
            }
            if let Some(delay) = robot.delay {
                robots_delay = Duration::from_secs_f32(delay.clamp(0.0, 86400.0));
            }
        }
    }
    let mut timings = Timings::default();
    let mut attempts = 0;
    let (mut response, fetch_request) = loop {
        attempts += 1;
        pace(&config, &origin, &url.url, robots_delay).await;
        let mut request = request(&config, url.url.clone());
        if let Some(hook) = &config.request_hook
            && let Err(error) = hook(&mut request)
        {
            return Work::Failed(error.to_string(), attempts);
        }
        if !config.scope.should_crawl(&request.url) {
            return Work::Failed(
                "request hook changed URL outside crawl policy".into(),
                attempts,
            );
        }
        let start = Instant::now();
        let result = fetch(&config, request.clone()).await;
        let elapsed = start.elapsed();
        timings.fetch_ms += millis(elapsed);
        let status = result.as_ref().ok().map(|response| response.status);
        if let Some(throttle) = &config.throttle {
            throttle.observe(&url.url, status, elapsed);
        }
        let retryable = match &result {
            Ok(response) => response.status == 429 || response.status >= 500,
            Err(Error::Request(_)) => true,
            _ => false,
        };
        if retryable && attempts <= config.retries {
            let retry_after = result
                .as_ref()
                .ok()
                .and_then(|response| response.headers.get("retry-after"))
                .and_then(|value| value.parse::<u64>().ok())
                .map(Duration::from_secs)
                .unwrap_or_default();
            tokio::time::sleep(
                config
                    .retry_delay
                    .saturating_mul(attempts as u32)
                    .max(retry_after),
            )
            .await;
            continue;
        }
        match result {
            Ok(response) => break (response, request),
            Err(error) => return Work::Failed(error.to_string(), attempts),
        }
    };
    tracing::debug!(
        status = response.status,
        attempts,
        fetch_ms = timings.fetch_ms,
        "fetch completed"
    );
    if response.status >= 400 {
        return Work::Failed(format!("HTTP {}", response.status), attempts);
    }
    if response.body.len() > config.max_bytes {
        return Work::Failed(
            Error::ResponseTooLarge(config.max_bytes).to_string(),
            attempts,
        );
    }
    if let Some(renderer) = &config.renderer {
        let start = Instant::now();
        match tokio::time::timeout(config.timeout, renderer.render(fetch_request, response)).await {
            Ok(Ok(rendered)) => response = rendered,
            Ok(Err(error)) => return Work::Failed(error.to_string(), attempts),
            Err(_) => return Work::Failed("renderer deadline exceeded".into(), attempts),
        }
        timings.render_ms = millis(start.elapsed());
    }
    if response.body.len() > config.max_bytes {
        return Work::Failed(
            Error::ResponseTooLarge(config.max_bytes).to_string(),
            attempts,
        );
    }
    if !config.scope.should_crawl(&response.final_url) {
        return Work::Failed("final URL refused by crawl policy".into(), attempts);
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
        return Work::Skipped("MIME type".into());
    }
    let body = response.text();
    let extractor = config.extractor.clone();
    let base = response.final_url.clone();
    let content_type = response.content_type().to_owned();
    let start = Instant::now();
    let (mut document, body) = match tokio::task::spawn_blocking(move || {
        extractor
            .extract(&body, &base, &content_type)
            .map(|document| (document, body))
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => return Work::Failed(error.to_string(), attempts),
        Err(error) => return Work::Failed(format!("extractor task failed: {error}"), attempts),
    };
    timings.extract_ms = millis(start.elapsed());
    if let Some(robots) = response.headers.get("x-robots-tag") {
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
        body,
        document,
        attempts,
        timings,
    }))
}

async fn fetch(config: &Config, request: FetchRequest) -> Result<crate::FetchResponse> {
    tokio::time::timeout(config.timeout, config.fetcher.fetch(request))
        .await
        .map_err(|_| Error::Request("request deadline exceeded".into()))?
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}
