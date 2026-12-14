//! Regression tests for crawl scope, credential and resource-limit safeguards.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use spatie_crawler::{
    Crawl, CrawlEvent, Crawler, FakeFetcher, FakeResponse, FetchRequest, FetchResponse, Fetcher,
    RenderMode, Renderer,
};

async fn events(mut crawl: Crawl) -> Vec<CrawlEvent> {
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(10), crawl.next())
        .await
        .unwrap()
    {
        events.push(event);
    }
    assert!(
        matches!(
            events.last(),
            Some(CrawlEvent::Finished { error: None, .. })
        ),
        "{events:?}"
    );
    events
}

#[tokio::test]
async fn sitemap_discovery_does_not_fetch_robots_txt_of_an_out_of_scope_seed() {
    let fetcher = FakeFetcher::new().route("*", FakeResponse::html("page"));
    events(
        Crawler::builder("https://attacker.test/")
            .unwrap()
            .fetcher(fetcher.clone())
            .bearer_token("secret")
            .discover_sitemaps(true)
            .should_crawl(|url| url.host_str() == Some("trusted.test"))
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert!(fetcher.requests().is_empty(), "{:?}", fetcher.requests());
}

#[tokio::test]
async fn urls_longer_than_8192_bytes_are_not_crawled() {
    let long = format!("/{}", "a".repeat(9000));
    let fetcher = FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::html(format!("<a href='{long}'>long</a>")),
        )
        .route("https://example.test/*", FakeResponse::html("page"));
    let events = events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fetcher.clone())
            .respect_robots(false)
            .always_crawl(".*")
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let requested: Vec<_> = fetcher
        .requests()
        .iter()
        .map(|r| r.url.path().len())
        .collect();
    assert!(requested.iter().all(|len| *len < 9000), "{requested:?}");
    assert!(!events.iter().any(
        |event| matches!(event, CrawlEvent::Page { page, .. } if page.url.as_str().len() > 8192)
    ));
}

#[tokio::test]
async fn total_page_budget_also_bounds_the_queue() {
    let links: String = (0..1000)
        .map(|i| format!("<a href='/page/{i}'>{i}</a>"))
        .collect();
    let fetcher = FakeFetcher::new()
        .route("https://example.test/", FakeResponse::html(links.clone()))
        .route("https://example.test/*", FakeResponse::html(links));
    let events = events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fetcher.clone())
            .respect_robots(false)
            .max_pages_total(3)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let Some(CrawlEvent::Finished { progress, .. }) = events.last() else {
        unreachable!()
    };
    assert_eq!(fetcher.requests().len(), 3);
    assert!(progress.discovered <= 3, "{progress:?}");
}

#[tokio::test]
async fn exclusions_and_robots_see_percent_encoded_letters_decoded() {
    let fetcher = FakeFetcher::new()
        .route(
            "https://example.test/robots.txt",
            FakeResponse::new("User-agent: *\nDisallow: /private"),
        )
        .route(
            "https://example.test/",
            FakeResponse::html(
                "<a href='/%61dmin/x'>a</a><a href='/%70rivate/y'>p</a><a href='/ok'>ok</a>",
            ),
        )
        .route("https://example.test/*", FakeResponse::html("page"));
    events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fetcher.clone())
            .exclude("/admin")
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let paths: Vec<_> = fetcher
        .requests()
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect();
    assert_eq!(paths, ["/robots.txt", "/", "/ok"]);
}

fn authorization_by_url(fetcher: &FakeFetcher) -> Vec<(String, Option<String>, Option<String>)> {
    fetcher
        .requests()
        .iter()
        .map(|request| {
            let header = |name| {
                request
                    .headers
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            (
                request.url.to_string(),
                header("authorization"),
                header("x-api-key"),
            )
        })
        .collect()
}

#[tokio::test]
async fn credentials_only_reach_the_crawled_site_and_never_over_http() {
    let fetcher = FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::html(
                "<a href='https://other.test/'>other</a><a href='http://example.test/plain'>plain</a>",
            ),
        )
        .route("*", FakeResponse::html("page"));
    events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fetcher.clone())
            .respect_robots(false)
            .allow_external_links(true)
            .bearer_token("secret")
            .header("x-api-key", "key")
            .user_agent("TestAgent")
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let mut requests = authorization_by_url(&fetcher);
    requests.sort();
    assert_eq!(
        requests,
        [
            ("http://example.test/plain".into(), None, None),
            (
                "https://example.test/".into(),
                Some("Bearer secret".into()),
                Some("key".into())
            ),
            ("https://other.test/".into(), None, None),
        ]
    );
    assert!(
        fetcher
            .requests()
            .iter()
            .all(|request| request.headers["user-agent"] == "TestAgent")
    );
}

#[tokio::test]
async fn credentials_can_be_sent_to_named_hosts() {
    let fetcher = FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::html("<a href='https://api.example.test/'>api</a>"),
        )
        .route("*", FakeResponse::html("page"));
    events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fetcher.clone())
            .respect_robots(false)
            .include_subdomains(false)
            .allow_external_links(true)
            .bearer_token("secret")
            .send_credentials_to_hosts(["API.example.test"])
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert!(
        authorization_by_url(&fetcher)
            .iter()
            .all(|(_, authorization, _)| authorization.as_deref() == Some("Bearer secret"))
    );
}

struct CountingRenderer(Arc<AtomicUsize>);

#[async_trait::async_trait]
impl Renderer for CountingRenderer {
    async fn render(
        &self,
        _request: FetchRequest,
        response: FetchResponse,
    ) -> spatie_crawler::Result<FetchResponse> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(response)
    }
}

#[tokio::test]
async fn unfollowed_redirects_are_not_rendered() {
    let fetcher = FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::html("<a href='/moved'>moved</a>"),
        )
        .route(
            "https://example.test/moved",
            FakeResponse::html("")
                .status(302)
                .header("location", "https://elsewhere.test/")
                .unwrap(),
        );
    let renders = Arc::new(AtomicUsize::new(0));
    let events = events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fetcher)
            .respect_robots(false)
            .renderer(CountingRenderer(renders.clone()))
            .render_mode(RenderMode::Always)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(renders.load(Ordering::SeqCst), 1);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, CrawlEvent::Page { page, .. } if page.status == 302))
    );
}

/// Serves a fixed link graph; `/a` answers slowly.
struct SlowFetcher(FakeFetcher);

#[async_trait::async_trait]
impl Fetcher for SlowFetcher {
    async fn fetch(&self, request: FetchRequest) -> spatie_crawler::Result<FetchResponse> {
        if request.url.path() == "/a" {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        self.0.fetch(request).await
    }
}

#[tokio::test]
async fn depth_limit_uses_the_shortest_path_with_concurrency() {
    // Shortest path to /y: / -> /a -> /x -> /y (depth 3). A faster, longer
    // path / -> /b -> /c -> /x reaches /x first.
    let fake = FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::html("<a href='/a'>a</a><a href='/b'>b</a>"),
        )
        .route(
            "https://example.test/a",
            FakeResponse::html("<a href='/x'>x</a>"),
        )
        .route(
            "https://example.test/b",
            FakeResponse::html("<a href='/c'>c</a>"),
        )
        .route(
            "https://example.test/c",
            FakeResponse::html("<a href='/x'>x</a>"),
        )
        .route(
            "https://example.test/x",
            FakeResponse::html("<a href='/y'>y</a>"),
        )
        .route("https://example.test/y", FakeResponse::html("y"));
    events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(SlowFetcher(fake.clone()))
            .respect_robots(false)
            .concurrency(10)
            .max_depth(3)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let paths: Vec<_> = fake
        .requests()
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect();
    assert!(paths.iter().any(|path| path == "/y"), "{paths:?}");
}
