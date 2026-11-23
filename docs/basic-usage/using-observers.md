---
title: Using observers
weight: 3
---

You can use closure callbacks to log crawl results or update metrics. Register an observer with `on_event`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_will_crawl(|url| println!("Fetching {}", url.url))
        .on_event(|event| match event {
            CrawlEvent::Page { page, progress } => {
                println!(
                    "{}: {} ({} succeeded)",
                    page.url, page.status, progress.succeeded
                );
            }
            CrawlEvent::Failed { url, error, .. } => {
                eprintln!("{}: {error}", url.url)
            }
            CrawlEvent::Finished { reason, .. } => {
                println!("Finished: {reason:?}")
            }
            _ => {}
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

For successful crawls, the callback receives a `Progress` object with live crawl statistics and a `Page` that provides access to `discovered.found_on`, `discovered.link_text`, `discovered.resource_type`, and other response data. See [tracking progress](tracking-progress.md) for more on `Progress`.

Failed events also include `url.found_on`, `url.link_text`, and `url.resource_type`. Their optional `response` provides transfer timing data for HTTP failures. See [crawl responses](handling-crawl-responses.md). `on_will_crawl` runs once before a URL's first fetch, not before each retry.

## Using multiple observers

You can add multiple observers. They will all be notified of every crawl event. Chain separate `on_event` calls:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::Page { page, .. } = event {
                println!("{}: {}", page.url, page.status);
            }
        })
        .on_event(|event| {
            if let CrawlEvent::Page { progress, .. } = event {
                println!("{} pages crawled", progress.succeeded);
            }
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

They will all be called in the order they were added, before the event enters the stream. Rust uses closures rather than PHP observer subclasses. Use a `move` closure and `Arc` when sharing application state; callbacks must be `Send + Sync + 'static`.

## Async work

Keep callbacks short: blocking or slow work delays the crawl and cancellation. Use the [async event stream](starting-your-first-crawl.md) for database writes and file output. To modify pages before they are completed, use a [custom request handler](../advanced-usage/custom-request-handlers.md).
