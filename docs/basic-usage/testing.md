---
title: Testing
weight: 6
---

The crawler provides a `FakeFetcher` that lets you test your crawl logic without making real HTTP requests. Map URLs to `FakeResponse` values:

```rust
use spatie_crawler::{CrawlEvent, Crawler, FakeFetcher, FakeResponse, FinishReason};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fake = FakeFetcher::new()
        .route("https://example.com/", FakeResponse::html(
            r#"<a href="/one">One</a> <a href="/one#details">One again</a>"#,
        ))
        .route("https://example.com/one", FakeResponse::html("<a href='/two'>Two</a>"));

    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fake.clone())
        .respect_robots(false)
        .retries(0)
        .max_depth(1)
        .build()?
        .crawl();
    let mut urls = Vec::new();
    let mut finished = false;
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => urls.push(page.url.to_string()),
            CrawlEvent::Failed { error, .. } => panic!("unexpected failure: {error}"),
            CrawlEvent::Finished { reason, error, .. } => {
                assert_eq!(reason, FinishReason::Completed);
                assert!(error.is_none());
                finished = true;
            }
            _ => {}
        }
    }
    urls.sort();
    assert_eq!(urls, ["https://example.com/", "https://example.com/one"]);
    assert_eq!(fake.requests().len(), 2);
    assert!(finished);
    Ok(())
}
```

This collects the seed and its direct link, while checking deduplication and the depth limit. In an application test, use `#[tokio::test] async fn ...` instead of a standalone `main`.

## How faking works

`FakeFetcher` replaces the HTTP transport. Routes match parsed URLs, including trailing slashes and query ordering. `https://example.com` becomes `https://example.com/`. You can use `*` for wildcard matching; the first registered route wins.

Unmatched or exhausted routes return request errors; they never make real HTTP requests. Either disable robots checks as above, or add a `https://example.com/robots.txt` route. A 404 response there represents a missing robots file with no restrictions.

## Faking with custom status codes and headers

```rust,no_run
use spatie_crawler::{FakeFetcher, FakeResponse};

fn fixtures() -> spatie_crawler::Result<FakeFetcher> {
    Ok(FakeFetcher::new()
        .route("https://example.com/robots.txt", FakeResponse::new("").status(404))
        .sequence("https://example.com/temporary", [
            FakeResponse::html("Busy").status(503).header("retry-after", "0")?,
            FakeResponse::html("Recovered"),
        ])
        .route("https://example.com/private", FakeResponse::html("Forbidden").status(403))
        .route("https://example.com/network-error", FakeResponse::error("connection reset")))
}
```

`FakeResponse::html()` returns status 200 and an HTML content type. `new()` does not set a content type. `header()` appends a header. A `.route()` response repeats; `.sequence()` consumes one entry per fetch. Disable retries or provide enough entries when testing failures. Clones share routes and request records; use `fake.requests()` to inspect requests.

The fake does not simulate cookies, redirects or DNS enforcement. Use local HTTP fixture servers for those tests.

## Testing depth limits

Use `max_depth(1)` to fetch only the seed and its direct links. The example above links to `/two` from `/one`, then asserts that `/two` was not fetched. Use an asymmetric fixture like this to catch an off-by-one depth error.

## Testing finish reasons

You can assert which `FinishReason` arrived in the `Finished` event, as the example does for `Completed`. Set `max_pages(1)` on the same crawl to test `PageLimit` instead. Always inspect the optional `error` too, so a scheduler failure cannot pass unnoticed.
