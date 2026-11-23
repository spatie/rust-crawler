---
title: Testing
weight: 6
---

Use `FakeFetcher` to test crawl behavior without HTTP requests. Routes return repeatable `FakeResponse` values or consumable sequences. Clones share routes and request records. Fakes never fall back to real networking.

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

This checks fragment deduplication and the depth boundary. For an application test, use `#[tokio::test] async fn ...` instead of a standalone `main`.

## Matching and robots

Exact routes match serialized URLs, including trailing slashes and query ordering. `https://example.com` becomes `https://example.com/` when parsed. Patterns containing `*` match arbitrary substrings at that position; the full pattern must match, and the first registered route wins. Register specific routes before broad fallbacks.

Unlike PHP's fake handler, unmatched or exhausted routes return explicit request errors, not automatic 404 responses. Robots requests are not special-cased. Either disable robots for tests unrelated to them, as above, or add a `https://example.com/robots.txt` route. Use a 404 fake response there to represent a missing robots file.

## Statuses, headers and retries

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

`FakeResponse::html()` sets an HTML content type. `new()` does not. `header()` appends a header, including repeated values. A `.route()` response repeats indefinitely; `.sequence()` consumes one entry per fetch and errors when exhausted. Disable retries for tests not concerned with them, or provide enough sequence entries. Inspect `fake.requests()` to check URLs, headers, byte limits and timeouts.

The fake replaces transport, so it does not simulate cookies, redirects or DNS enforcement. Use local HTTP fixture servers to test those behaviors. The repository's transport tests demonstrate this pattern.

## Run this project's checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --doc
RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps
```

`cargo test --doc` checks the Rust examples in this guide as well as the README. Examples that would contact websites are compile-only. The network-free crawl example above also runs its assertions.

Normal tests use fixtures and need no external website, browser or Cloudflare credentials. The optional real-Chromium test runs with `cargo test --locked --test rendering -- --ignored`. See [JavaScript rendering](../advanced-usage/rendering-javascript.md) before changing browser sandbox settings.
