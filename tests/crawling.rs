use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use spatie_crawler::{
    Crawl, CrawlEvent, Crawler, CrawlerBuilder, FetchRequest, FetchResponse, Fetcher, FinishReason,
    HtmlExtractor, HttpFetcher, Page, Progress, Renderer, ResourceType, SqliteStore,
};
use tokio::task::JoinHandle;
use url::Url;

#[derive(Default)]
struct StateData {
    hits: Mutex<HashMap<String, usize>>,
    active: AtomicUsize,
    peak: AtomicUsize,
}

struct Site {
    url: String,
    data: Arc<StateData>,
    task: JoinHandle<()>,
}
impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Site {
    async fn start() -> Self {
        let data = Arc::new(StateData::default());
        let app = Router::new()
            .route("/", get(root))
            .route("/{*path}", get(page))
            .with_state(data.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self { url, data, task }
    }
    fn builder(&self) -> CrawlerBuilder {
        Crawler::builder(&self.url)
            .unwrap()
            .fetcher(
                HttpFetcher::builder()
                    .allow_private_networks(true)
                    .build()
                    .unwrap(),
            )
            .retry_delay(Duration::ZERO)
    }
    fn hits(&self, path: &str) -> usize {
        *self.data.hits.lock().unwrap().get(path).unwrap_or(&0)
    }
}

async fn root(State(state): State<Arc<StateData>>) -> Response {
    *state.hits.lock().unwrap().entry("/".into()).or_default() += 1;
    html(
        "<a href='/a#one'>Alpha</a><a href='/a#two'>Duplicate</a><a href='/b'>Beta</a><a href='/secret'>Secret</a><a href='/noindex'>Noindex</a><a href='/nofollow'>Nofollow</a><a href='https://outside.test/'>Outside</a><img src='/image'>",
    )
}

fn html(body: &str) -> Response {
    (
        [("content-type", "text/html; charset=utf-8")],
        body.to_owned(),
    )
        .into_response()
}

async fn page(
    Path(path): Path<String>,
    State(state): State<Arc<StateData>>,
    headers: HeaderMap,
) -> Response {
    let hit = {
        let mut hits = state.hits.lock().unwrap();
        let hit = hits.entry(path.clone()).or_default();
        *hit += 1;
        *hit
    };
    match path.as_str() {
        "robots.txt" => "User-agent: *\nDisallow: /secret\n".into_response(),
        "a" => html("<title>Alpha</title><a href='/deep'>Deep</a>"),
        "noindex" => {
            html("<meta name='robots' content='noindex'><a href='/from-noindex'>Child</a>")
        }
        "nofollow" => (
            [("x-robots-tag", "nofollow")],
            html("<a href='/from-nofollow'>Child</a>"),
        )
            .into_response(),
        "retry" if hit < 3 => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        "rate" if hit == 1 => (
            StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", "0")],
            "wait",
        )
            .into_response(),
        "missing" => StatusCode::NOT_FOUND.into_response(),
        "redirect" => (StatusCode::FOUND, [("location", "/dir/landing")]).into_response(),
        "dir/landing" => html("<a href='child'>Relative</a>"),
        "external" => (
            StatusCode::FOUND,
            [("location", "http://localhost:1/steal")],
        )
            .into_response(),
        "huge" => html(&"x".repeat(4097)),
        "mirror" => html(
            headers
                .get("x-custom")
                .and_then(|h| h.to_str().ok())
                .unwrap_or("missing"),
        ),
        "slow" => {
            tokio::time::sleep(Duration::from_secs(5)).await;
            html("slow")
        }
        "fan" => html(
            "<a href='/work/1'>1</a><a href='/work/2'>2</a><a href='/work/3'>3</a><a href='/work/4'>4</a>",
        ),
        path if path.starts_with("work/") => {
            let active = state.active.fetch_add(1, Ordering::SeqCst) + 1;
            state.peak.fetch_max(active, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(80)).await;
            state.active.fetch_sub(1, Ordering::SeqCst);
            html("work")
        }
        "sitemap.xml" => (
            [("content-type", "application/xml")],
            "<sitemapindex><sitemap><loc>/nested.xml</loc></sitemap></sitemapindex>",
        )
            .into_response(),
        "nested.xml" => (
            [("content-type", "application/xml")],
            "<urlset><url><loc>/mapped</loc></url></urlset>",
        )
            .into_response(),
        _ => html("<main><h1>Content</h1><p>Hello, crawler.</p></main>"),
    }
}

async fn collect(mut crawl: Crawl) -> (Vec<Page>, Vec<CrawlEvent>, FinishReason, Progress) {
    let mut pages = Vec::new();
    let mut events = Vec::new();
    let mut terminal = None;
    while let Some(event) = tokio::time::timeout(Duration::from_secs(10), crawl.next())
        .await
        .unwrap()
    {
        if let CrawlEvent::Page { page, .. } = &event {
            pages.push((**page).clone());
        }
        if let CrawlEvent::Finished {
            reason,
            progress,
            error,
        } = &event
        {
            assert!(error.is_none(), "{error:?}");
            terminal = Some((*reason, progress.clone()));
        }
        events.push(event);
    }
    let (reason, progress) = terminal.expect("terminal event");
    (pages, events, reason, progress)
}

#[tokio::test]
async fn follows_links_with_provenance_robots_and_resource_opt_ins() {
    let site = Site::start().await;
    let (pages, events, reason, progress) = collect(
        site.builder()
            .extractor(
                HtmlExtractor::default()
                    .markdown(true)
                    .also_extract(ResourceType::Image),
            )
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let paths: Vec<_> = pages.iter().map(|page| page.url.path()).collect();
    for path in ["/", "/a", "/b", "/deep", "/from-noindex", "/image"] {
        assert!(paths.contains(&path), "{paths:?}");
    }
    for path in ["/secret", "/noindex", "/from-nofollow"] {
        assert!(!paths.contains(&path), "{paths:?}");
    }
    assert_eq!(site.hits("a"), 1);
    assert_eq!(site.hits("secret"), 0);
    assert_eq!(site.hits("robots.txt"), 1);
    let a = pages.iter().find(|page| page.url.path() == "/a").unwrap();
    assert_eq!(a.discovered.link_text.as_deref(), Some("Alpha"));
    assert_eq!(a.discovered.found_on.as_ref().unwrap().as_str(), site.url);
    assert_eq!(a.discovered.depth, 1);
    assert!(a.document.markdown.as_ref().unwrap().contains("Deep"));
    assert!(
        events.iter().any(
            |event| matches!(event,CrawlEvent::Skipped { reason,.. } if reason == "robots.txt")
        )
    );
    assert_eq!(reason, FinishReason::Completed);
    assert_eq!(progress.queued, 0);
    assert_eq!(progress.in_flight, 0);
}

#[tokio::test]
async fn page_limit_is_exact_with_concurrent_requests() {
    let site = Site::start().await;
    let (_, _, reason, progress) = collect(
        site.builder()
            .max_pages(3)
            .concurrency(8)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(progress.succeeded + progress.failed, 3);
    assert_eq!(reason, FinishReason::PageLimit);
    assert!(progress.queued > 0);
    let (_, _, reason, progress) =
        collect(site.builder().max_pages(0).build().unwrap().crawl()).await;
    assert_eq!(reason, FinishReason::PageLimit);
    assert_eq!(progress.succeeded, 0);
}

#[tokio::test]
async fn depth_and_native_policy_are_applied_before_network_requests() {
    let site = Site::start().await;
    let (pages, _, _, _) = collect(
        site.builder()
            .max_depth(1)
            .should_crawl(|url: &Url| !url.path().ends_with("b"))
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert!(
        !pages
            .iter()
            .any(|page| page.url.path() == "/b" || page.url.path() == "/deep")
    );
    assert_eq!(site.hits("b"), 0);
    assert_eq!(site.hits("deep"), 0);
}

#[tokio::test]
async fn always_rules_override_exclusions_and_robots() {
    let site = Site::start().await;
    let (pages, _, _, _) = collect(
        site.builder()
            .exclude("/secret$")
            .always_crawl("/secret$")
            .max_depth(1)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert!(pages.iter().any(|page| page.url.path() == "/secret"));
}

#[tokio::test]
async fn retries_transient_statuses_but_not_not_found() {
    let site = Site::start().await;
    for (path, attempts, failed) in [
        ("retry", 3, false),
        ("rate", 2, false),
        ("missing", 1, true),
    ] {
        let builder = Crawler::builder(format!("{}{path}", site.url))
            .unwrap()
            .fetcher(
                HttpFetcher::builder()
                    .allow_private_networks(true)
                    .build()
                    .unwrap(),
            )
            .retry_delay(Duration::ZERO);
        let (pages, events, _, progress) = collect(builder.build().unwrap().crawl()).await;
        assert_eq!(site.hits(path), attempts);
        assert_eq!(progress.failed, usize::from(failed));
        if failed {
            assert!(
                events
                    .iter()
                    .any(|event| matches!(event, CrawlEvent::Failed { attempts: 1, .. }))
            );
        } else {
            assert_eq!(pages[0].attempts, attempts);
        }
    }
}

#[tokio::test]
async fn follows_redirects_and_resolves_links_against_final_url() {
    let site = Site::start().await;
    let crawler = Crawler::builder(format!("{}redirect", site.url))
        .unwrap()
        .fetcher(
            HttpFetcher::builder()
                .allow_private_networks(true)
                .build()
                .unwrap(),
        )
        .build()
        .unwrap();
    let (pages, _, _, _) = collect(crawler.crawl()).await;
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].final_url.path(), "/dir/landing");
    assert_eq!(pages[0].redirects.len(), 1);
    assert_eq!(pages[1].url.path(), "/dir/child");
    assert_eq!(
        pages[1].discovered.found_on.as_ref().unwrap().path(),
        "/dir/landing"
    );
}

#[tokio::test]
async fn guards_redirect_scope_and_response_size() {
    let site = Site::start().await;
    for (path, expected) in [("external", "redirect refused"), ("huge", "exceeds 1024")] {
        let crawler = Crawler::builder(format!("{}{path}", site.url))
            .unwrap()
            .fetcher(
                HttpFetcher::builder()
                    .allow_private_networks(true)
                    .build()
                    .unwrap(),
            )
            .retries(0)
            .max_response_bytes(1024)
            .build()
            .unwrap();
        let (_, events, _, progress) = collect(crawler.crawl()).await;
        assert_eq!(progress.failed, 1);
        assert!(
            events.iter().any(
                |event| matches!(event,CrawlEvent::Failed {error,..} if error.contains(expected))
            ),
            "{events:?}"
        );
    }
}

#[tokio::test]
async fn bounded_concurrency_still_overlaps_requests() {
    let site = Site::start().await;
    let crawler = Crawler::builder(format!("{}fan", site.url))
        .unwrap()
        .fetcher(
            HttpFetcher::builder()
                .allow_private_networks(true)
                .build()
                .unwrap(),
        )
        .concurrency(2)
        .build()
        .unwrap();
    let (pages, _, _, _) = collect(crawler.crawl()).await;
    assert_eq!(pages.len(), 5);
    assert_eq!(site.data.peak.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn delay_spaces_request_starts_without_serializing_entire_responses() {
    use tokio::time::Instant;

    #[derive(Clone, Default)]
    struct DelayedFetcher {
        requests: Arc<Mutex<Vec<(Instant, Instant)>>>,
    }

    #[async_trait]
    impl Fetcher for DelayedFetcher {
        async fn fetch(&self, request: FetchRequest) -> spatie_crawler::Result<FetchResponse> {
            let start = Instant::now();
            tokio::time::sleep(Duration::from_millis(80)).await;
            self.requests.lock().unwrap().push((start, Instant::now()));
            Ok(FetchResponse::new(request.url, 200, ""))
        }
    }

    let fetcher = DelayedFetcher::default();
    let crawler = Crawler::builder("https://fixture.test/work/1")
        .unwrap()
        .fetcher(fetcher.clone())
        .respect_robots(false)
        .seed_urls(["/work/2", "/work/3", "/work/4"])
        .max_depth(0)
        .concurrency(4)
        .delay(Duration::from_millis(25))
        .build()
        .unwrap();
    let (pages, _, reason, progress) = collect(crawler.crawl()).await;
    assert_eq!(reason, FinishReason::Completed);
    assert_eq!(pages.len(), 4);
    assert_eq!(progress.failed, 0);
    let mut requests = fetcher.requests.lock().unwrap().clone();
    requests.sort_by_key(|request| request.0);
    assert_eq!(requests.len(), 4);
    for pair in requests.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= Duration::from_millis(25));
    }
    assert!(requests.windows(2).any(|pair| pair[1].0 < pair[0].1));
}

#[tokio::test]
async fn resumes_checkpoint_without_revisiting_completed_urls() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crawl.sqlite");
    let (first, _, reason, _) = collect(
        site.builder()
            .concurrency(1)
            .max_pages(1)
            .store(SqliteStore::open(&path).unwrap())
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(reason, FinishReason::PageLimit);
    assert_eq!(first.len(), 1);
    let (next, _, reason, progress) = collect(
        site.builder()
            .store(SqliteStore::open(&path).unwrap())
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(reason, FinishReason::Completed);
    assert!(!next.iter().any(|page| page.url.path() == "/"));
    assert_eq!(site.hits("/"), 1);
    assert_eq!(progress.queued, 0);
    assert!(progress.succeeded > 1);
}

#[tokio::test]
async fn cancellation_and_deadlines_requeue_claims() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crawl.sqlite");
    let seed = format!("{}slow", site.url);
    let builder = || {
        Crawler::builder(&seed)
            .unwrap()
            .respect_robots(false)
            .fetcher(
                HttpFetcher::builder()
                    .allow_private_networks(true)
                    .build()
                    .unwrap(),
            )
    };
    let mut crawl = builder()
        .store(SqliteStore::open(&path).unwrap())
        .build()
        .unwrap()
        .crawl();
    assert!(matches!(
        crawl.next().await,
        Some(CrawlEvent::Started { .. })
    ));
    tokio::time::sleep(Duration::from_millis(50)).await;
    crawl.cancel();
    let (_, _, reason, progress) = collect(crawl).await;
    assert_eq!(reason, FinishReason::Cancelled);
    assert_eq!(progress.queued, 1);
    assert_eq!(progress.in_flight, 0);
    let (_, _, reason, progress) = collect(
        builder()
            .time_limit(Duration::from_millis(50))
            .store(SqliteStore::open(&path).unwrap())
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(reason, FinishReason::TimeLimit);
    assert_eq!(progress.queued, 1);
    assert_eq!(progress.in_flight, 0);
}

#[tokio::test]
async fn sends_custom_headers_and_request_hooks() {
    let site = Site::start().await;
    let crawler = Crawler::builder(format!("{}mirror", site.url))
        .unwrap()
        .fetcher(
            HttpFetcher::builder()
                .allow_private_networks(true)
                .build()
                .unwrap(),
        )
        .configure_request(|request| {
            request
                .headers
                .insert("x-custom", "from-hook".parse().unwrap());
            Ok(())
        })
        .build()
        .unwrap();
    let (pages, _, _, _) = collect(crawler.crawl()).await;
    assert_eq!(pages[0].body, "from-hook");
}

struct FixtureFetcher;
#[async_trait]
impl Fetcher for FixtureFetcher {
    async fn fetch(&self, request: FetchRequest) -> spatie_crawler::Result<FetchResponse> {
        FetchResponse::new(request.url, 200, "<p>raw</p>").header("content-type", "text/html")
    }
}
struct FixtureRenderer;
#[async_trait]
impl Renderer for FixtureRenderer {
    async fn render(
        &self,
        request: FetchRequest,
        mut response: FetchResponse,
    ) -> spatie_crawler::Result<FetchResponse> {
        let heading = request.headers.get("x-heading").unwrap().to_str().unwrap();
        response.body = format!("<h1>{heading}</h1>").into();
        Ok(response)
    }
}

#[tokio::test]
async fn supports_custom_fetchers_renderers_and_stacked_observers() {
    let seen = Arc::new(AtomicUsize::new(0));
    let first = seen.clone();
    let second = seen.clone();
    let crawler = Crawler::builder("https://fixture.test")
        .unwrap()
        .respect_robots(false)
        .fetcher(FixtureFetcher)
        .renderer(FixtureRenderer)
        .configure_request(|request| {
            request
                .headers
                .insert("x-heading", "From request hook".parse().unwrap());
            Ok(())
        })
        .extractor(HtmlExtractor::default().markdown(true))
        .on_event(move |_| {
            first.fetch_add(1, Ordering::SeqCst);
        })
        .on_event(move |_| {
            second.fetch_add(1, Ordering::SeqCst);
        })
        .build()
        .unwrap();
    let (pages, events, _, _) = collect(crawler.crawl()).await;
    assert_eq!(
        pages[0].document.markdown.as_deref(),
        Some("# From request hook")
    );
    assert_eq!(seen.load(Ordering::SeqCst), events.len() * 2);
}

#[tokio::test]
async fn crawls_sitemap_indexes() {
    let site = Site::start().await;
    let crawler = Crawler::builder(format!("{}sitemap.xml", site.url))
        .unwrap()
        .fetcher(
            HttpFetcher::builder()
                .allow_private_networks(true)
                .build()
                .unwrap(),
        )
        .build()
        .unwrap();
    let (pages, _, _, _) = collect(crawler.crawl()).await;
    assert_eq!(
        pages.iter().map(|page| page.url.path()).collect::<Vec<_>>(),
        vec!["/sitemap.xml", "/nested.xml", "/mapped"]
    );
}

#[test]
fn rejects_invalid_builder_inputs_and_exports_unlabelled_metrics() {
    assert!(Crawler::builder("file:///etc/passwd").is_err());
    assert!(
        Crawler::builder("https://example.test")
            .unwrap()
            .concurrency(0)
            .build()
            .is_err()
    );
    assert!(
        Crawler::builder("https://example.test")
            .unwrap()
            .exclude("[")
            .build()
            .is_err()
    );
    assert!(
        Crawler::builder("https://example.test")
            .unwrap()
            .header("bad header", "value")
            .build()
            .is_err()
    );
    let metrics = Progress {
        queued: 7,
        succeeded: 13,
        elapsed_ms: 1250,
        ..Default::default()
    }
    .prometheus();
    assert!(metrics.contains("crawler_queued 7\n"));
    assert!(metrics.contains("crawler_succeeded 13\n"));
    assert!(metrics.contains("crawler_elapsed_seconds 1.25\n"));
}

#[tokio::test]
async fn built_in_http_transport_refuses_private_and_metadata_targets() {
    for target in [
        "http://127.0.0.1:1/",
        "http://[::1]:1/",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::ffff:127.0.0.1]:1/",
        "http://localhost:1/",
    ] {
        let (_, events, _, progress) = collect(
            Crawler::builder(target)
                .unwrap()
                .respect_robots(false)
                .retries(0)
                .build()
                .unwrap()
                .crawl(),
        )
        .await;
        assert_eq!(progress.failed, 1, "{target}");
        assert!(
            events
                .iter()
                .any(|event| matches!(event, CrawlEvent::Failed { .. }))
        );
    }
}

struct HangingFetcher;

#[async_trait]
impl Fetcher for HangingFetcher {
    async fn fetch(&self, _request: FetchRequest) -> spatie_crawler::Result<FetchResponse> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn request_deadline_also_bounds_custom_transports() {
    let (_, events, _, progress) = collect(
        Crawler::builder("https://fixture.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(HangingFetcher)
            .request_timeout(Duration::from_millis(20))
            .retries(0)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(progress.failed, 1);
    assert!(events.iter().any(|event| matches!(event, CrawlEvent::Failed { error, attempts: 1, .. } if error.contains("deadline exceeded"))));
}

struct FanoutFetcher(Arc<AtomicUsize>);

#[async_trait]
impl Fetcher for FanoutFetcher {
    async fn fetch(&self, request: FetchRequest) -> spatie_crawler::Result<FetchResponse> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let body = if request.url.path() == "/" {
            (0..20)
                .map(|i| format!("<a href='/{i}'>Page {i}</a>"))
                .collect::<String>()
        } else {
            "<p>Done</p>".into()
        };
        FetchResponse::new(request.url, 200, body).header("content-type", "text/html")
    }
}

#[tokio::test]
async fn slow_consumers_bound_work_and_draining_resumes_the_crawl() {
    let fetched = Arc::new(AtomicUsize::new(0));
    let produced = Arc::new(tokio::sync::Notify::new());
    let notify = produced.clone();
    let crawl = Crawler::builder("https://fixture.test")
        .unwrap()
        .respect_robots(false)
        .concurrency(1)
        .event_buffer(1)
        .fetcher(FanoutFetcher(fetched.clone()))
        .on_event(move |event| {
            if matches!(event, CrawlEvent::Page { .. }) {
                notify.notify_one();
            }
        })
        .build()
        .unwrap()
        .crawl();
    tokio::time::timeout(Duration::from_secs(5), produced.notified())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Started fills the channel; the first Page waits without fetching its children.
    assert_eq!(fetched.load(Ordering::SeqCst), 1);
    let (pages, _, reason, progress) = collect(crawl).await;
    assert_eq!(reason, FinishReason::Completed);
    assert_eq!(pages.len(), 21);
    assert_eq!(progress.succeeded, 21);
}
