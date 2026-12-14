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
