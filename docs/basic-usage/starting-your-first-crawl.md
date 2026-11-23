---
title: Your first crawl
weight: 1
---

Build a crawler, start it with `crawl()`, and keep reading events until the stream ends:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_pages(100)
        .max_depth(3)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => println!("{}: {}", page.url, page.status),
            CrawlEvent::Failed { url, error, .. } => eprintln!("{}: {error}", url.url),
            CrawlEvent::Finished { reason, error, .. } => {
                println!("Finished: {reason:?}");
                if let Some(error) = error {
                    return Err(error.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}
```

`Crawler::builder()` validates the seed URL. Builder methods consume and return the builder; `build()` validates the remaining configuration. `crawl()` consumes the crawler and starts a background scheduler on the current Tokio runtime.

`Crawl` has an async `next()` method and implements `Stream`. You do not need a stream extension import for the example above. Request failures arrive as events rather than an error from `next()`. Also inspect the final event's `error`, which can report scheduler or storage failures.

## Events

| Event | Meaning |
| --- | --- |
| `Started` | The store has initialized and scheduling is starting. |
| `Page` | A fetched, extracted page is available. |
| `Failed` | A URL job failed after applicable retries; HTTP failures retain a response. |
| `Skipped` | A URL was refused or its page output was suppressed; inspect `reason`. |
| `Discovered` | A mapping crawl found a target URL without downloading it. |
| `MalformedUrl` | A page contained an invalid URL reference. |
| `Finished` | Scheduling has stopped; inspect the finish reason and optional error. |

Every event contains a progress snapshot. See [tracking progress](tracking-progress.md).

## Defaults

The crawler stays on the seed's exact hostname, runs up to 10 URL jobs concurrently and respects robots rules. Page and depth limits are unlimited unless you set them. The example deliberately sets both.

The seed has depth zero. Results arrive in concurrent completion order, not URL order. Network checks block private destinations by default.

The event buffer defaults to eight. Slow consumers apply backpressure; collecting all events into a vector gives up that memory advantage. Do not simply drop the stream when you need a completed checkpoint or final statistics. See [graceful shutdown](../advanced-usage/graceful-shutdown.md).

For short synchronous callbacks, use [observers](using-observers.md). For async storage or processing, consume the stream or implement a [custom request handler](../advanced-usage/custom-request-handlers.md).
