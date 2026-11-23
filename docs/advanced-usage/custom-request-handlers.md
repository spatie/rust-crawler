---
title: Custom request handlers
weight: 3
---

You can customize how pages and errors are processed by implementing `CrawlHandler`. Its `page` and `failed` methods run before the result is completed and emitted to the event stream.

## Custom page handler

Create a type that implements `CrawlHandler`. Add `async-trait = "0.1"` to your dependencies:

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::{CrawlFailure, CrawlHandler, Crawler, Page, PageAction};

struct ApplicationHandler;

#[async_trait]
impl CrawlHandler for ApplicationHandler {
    async fn page(&self, page: &mut Page) -> spatie_crawler::Result<PageAction> {
        if page.url.path().starts_with("/preview/") {
            return Ok(PageAction::Skip("preview page".into()));
        }
        if page.url.path() == "/stop-here" {
            return Ok(PageAction::Stop);
        }
        page.document.links.retain(|link| link.url.path() != "/logout");
        Ok(PageAction::Continue)
    }

    async fn failed(&self, failure: &mut CrawlFailure) -> spatie_crawler::Result<()> {
        eprintln!("{}: {}", failure.url.url, failure.error);
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .handler(ApplicationHandler)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        println!("{event:?}");
    }
    Ok(())
}
```

The `page` method receives a mutable page after extraction. You can change its discovered links; the crawler still applies scope and depth checks. Keep the page's URL identity unchanged.

Return one of these actions:

- `Continue`: complete the page and schedule its permitted discoveries, subject to robots directives.
- `Skip(reason)`: emit `Skipped` instead of the page and do not schedule its discoveries.
- `Stop`: complete and emit this page, save its discoveries, then stop with `FinishReason::Stopped`. Other unfinished requests are recovered for later.

## Custom failed handler

The `failed` method receives a mutable `CrawlFailure`. You can change error details before the `Failed` event is emitted, but cannot turn it into a successful page or request another retry. Use `failure.kind` to distinguish timeouts, connection errors and other [failure types](../basic-usage/handling-crawl-responses.md#http-and-transport-failures).

An error returned by `page` becomes a page failure without invoking `failed` again. An error returned by `failed` stops the crawl with an error.

## Middleware and hooks

To wrap HTTP requests, use `FetchMiddleware`. For small synchronous request or response changes, use `configure_request` and `configure_response`. See [configuring requests](../configuring-the-crawler/configuring-requests.md) for examples and transport safety requirements.

For logging without changing a result, use [observers](../basic-usage/using-observers.md). For asynchronous output, consume the event stream. See [checkpoint guarantees](crawling-across-requests.md#checkpoint-guarantees) if you need durable result storage.
