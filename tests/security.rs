//! Regression tests for crawl scope, credential and resource-limit safeguards.

use std::time::Duration;

use spatie_crawler::{Crawl, CrawlEvent, Crawler, FakeFetcher, FakeResponse};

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
