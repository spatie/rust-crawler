---
title: Your first crawl
weight: 1
---

The simplest way to start crawling is to use closure callbacks:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::Page { page: response, .. } = event {
                println!("{}: {}", response.url, response.status);
            }
        })
        .build()?
        .crawl();

    while crawl.next().await.is_some() {}
    Ok(())
}
```

`crawl()` starts the crawler on Tokio. Keep reading its events until `next()` returns `None`, even when using callbacks, so the crawl can finish. Rust examples use a parameterless async `main` for Tokio and `?` for errors. Examples that contact a website compile as doctests without making requests; the [fake-fetcher examples](testing.md) also run.

The following events are available:

| Event | Meaning |
| --- | --- |
| `Started` | The store has initialized and scheduling is starting. |
| `Page` | A fetched, extracted page is available. |
| `Failed` | A URL job failed after applicable retries; HTTP failures retain a response. |
| `Skipped` | A URL was refused or its page output was suppressed; inspect `reason`. |
| `Discovered` | A mapping crawl found a target URL without downloading it. |
| `MalformedUrl` | A page contained an invalid URL reference. |
| `Finished` | Scheduling has stopped; inspect the finish reason and optional error. |

Each `on_event` callback receives a `Progress` object with live crawl statistics through its event. See [tracking progress](tracking-progress.md) for details.

The `Finished` event also contains a `FinishReason` enum that tells you why the crawl stopped. Check its optional `error` for scheduler or storage failures.

By default, the crawler processes up to 10 URLs concurrently, stays on the same hostname and respects robots rules. Results arrive in completion order. Page and depth limits are unlimited unless you set them.

Keep reading until `next()` returns `None`, including when cancelling a crawl. This lets the scheduler finish cleanup. See [graceful shutdown](../advanced-usage/graceful-shutdown.md).

You can register multiple callbacks of the same type. They will all be called in the order they were added.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::Page { page: response, .. } = event {
                // First callback: log the crawled URL.
                println!("{}: {}", response.url, response.status);
            }
        })
        .on_event(|event| {
            if let CrawlEvent::Page { page: response, .. } = event {
                // Second callback: send a notification.
                println!("Crawled {}", response.url);
            }
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

For asynchronous work such as saving pages to a database, handle events in the `while let Some(event) = crawl.next().await` loop instead of a synchronous callback. See [using observers](using-observers.md).
