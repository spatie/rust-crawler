---
title: Testing
weight: 6
---

The crawler provides a `FakeFetcher` that lets you test your crawl logic without making real HTTP requests. Pass URLs mapped to HTML responses:

```rust
use spatie_crawler::{CrawlEvent, Crawler, FakeFetcher, FakeResponse};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawled = Vec::new();
    let fake = FakeFetcher::new()
        .route(
            "https://example.com/",
            FakeResponse::html(
                r#"<html><body><a href="/about">About</a></body></html>"#,
            ),
        )
        .route(
            "https://example.com/about",
            FakeResponse::html("<html><body>About page</body></html>"),
        );

    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fake)
        .respect_robots(false)
        .build()?
        .crawl();
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => crawled.push(page.url.to_string()),
            CrawlEvent::Failed { error, .. } => {
                panic!("unexpected failure: {error}")
            }
            CrawlEvent::Finished {
                error: Some(error), ..
            } => return Err(error.into()),
            _ => {}
        }
    }
    crawled.sort();
    assert_eq!(
        crawled,
        ["https://example.com/", "https://example.com/about"]
    );
    Ok(())
}
```

`crawled` contains both URLs. In an application test, use `#[tokio::test] async fn ...` instead of a standalone `main`.

## How faking works

When `FakeFetcher` is used, the crawler replaces the HTTP transport with a fake handler that returns responses from the routes you provided. Requests use parsed URLs: `https://example.com` becomes `https://example.com/`. Route patterns are literal strings, so include that trailing slash. Query ordering remains significant. You can use `*` for wildcard matching; the first registered route wins.

Unmatched or exhausted routes return request errors; they never make real HTTP requests. Either disable robots checks as above, or add a `https://example.com/robots.txt` route. A 404 response there represents a missing robots file with no restrictions.

## Faking with custom status codes and headers

```rust
use spatie_crawler::{CrawlEvent, Crawler, FakeFetcher, FakeResponse};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fake = FakeFetcher::new()
        .route(
            "https://example.com/",
            FakeResponse::html(r#"<html><a href="/redirect">Link</a></html>"#),
        )
        .route(
            "https://example.com/redirect",
            FakeResponse::new("")
                .status(301)
                .header("location", "https://example.com/new-location")?,
        )
        .route(
            "https://example.com/protected",
            FakeResponse::html("Forbidden").status(403),
        )
        .route(
            "https://example.com/audio.mp3",
            FakeResponse::new("audio data")
                .header("content-type", "audio/mpeg")?,
        );
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fake)
        .respect_robots(false)
        .build()?
        .crawl();
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Failed { error, .. } => {
                panic!("unexpected failure: {error}")
            }
            CrawlEvent::Finished {
                error: Some(error), ..
            } => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}
```

`FakeResponse::html()` returns status 200 and an HTML content type. `new()` does not set a content type. `header()` appends a header. A `.route()` response repeats; `.sequence()` consumes one entry per fetch. Disable retries or provide enough entries when testing failures. Clones share routes and request records; use `fake.requests()` to inspect requests.

The fake does not simulate cookies, redirects or DNS enforcement. Use local HTTP fixture servers for those tests.

## Faking with URL collection

You can collect URLs from a fake crawl too:

```rust
use spatie_crawler::{CrawlEvent, Crawler, FakeFetcher, FakeResponse};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fake = FakeFetcher::new()
        .route("https://example.com/", FakeResponse::html(
            r#"<html><a href="/page-1">Page 1</a><a href="/page-2">Page 2</a></html>"#,
        ))
        .route("https://example.com/page-1", FakeResponse::html("<html>Page 1</html>"))
        .route("https://example.com/page-2", FakeResponse::html("<html>Page 2</html>"));
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fake)
        .respect_robots(false)
        .build()?
        .crawl();
    let mut urls = Vec::new();
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => urls.push(page.url.to_string()),
            CrawlEvent::Failed { error, .. } => {
                panic!("unexpected failure: {error}")
            }
            CrawlEvent::Finished {
                error: Some(error), ..
            } => return Err(error.into()),
            _ => {}
        }
    }
    urls.sort();
    assert_eq!(
        urls,
        [
            "https://example.com/",
            "https://example.com/page-1",
            "https://example.com/page-2"
        ]
    );
    Ok(())
}
```

## Testing depth limits

```rust
use spatie_crawler::{CrawlEvent, Crawler, FakeFetcher, FakeResponse};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fake = FakeFetcher::new()
        .route(
            "https://example.com/",
            FakeResponse::html(
                r#"<html><a href="/level-1">Level 1</a></html>"#,
            ),
        )
        .route(
            "https://example.com/level-1",
            FakeResponse::html(
                r#"<html><a href="/level-2">Level 2</a></html>"#,
            ),
        )
        .route(
            "https://example.com/level-2",
            FakeResponse::html("<html>Level 2</html>"),
        );
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fake)
        .respect_robots(false)
        .max_depth(1)
        .build()?
        .crawl();
    let mut urls = Vec::new();
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => urls.push(page.url.to_string()),
            CrawlEvent::Failed { error, .. } => {
                panic!("unexpected failure: {error}")
            }
            CrawlEvent::Finished {
                error: Some(error), ..
            } => return Err(error.into()),
            _ => {}
        }
    }
    urls.sort();
    assert_eq!(
        urls,
        ["https://example.com/", "https://example.com/level-1"]
    );
    Ok(())
}
```

Only the start URL and level-1 are crawled, at depths 0 and 1.

## Testing finish reasons

You can assert which `FinishReason` arrived in the `Finished` event:

```rust
use spatie_crawler::{
    CrawlEvent, Crawler, FakeFetcher, FakeResponse, FinishReason,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fake = FakeFetcher::new()
        .route(
            "https://example.com/",
            FakeResponse::html(r#"<html><a href="/page">Page</a></html>"#),
        )
        .route(
            "https://example.com/page",
            FakeResponse::html("<html>Page</html>"),
        );
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fake)
        .respect_robots(false)
        .max_pages_total(1)
        .build()?
        .crawl();
    let mut reason = None;
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Finished {
            reason: finished,
            error,
            ..
        } = event
        {
            assert!(error.is_none());
            reason = Some(finished);
        }
    }
    assert_eq!(reason, Some(FinishReason::PageLimit));
    Ok(())
}
```
