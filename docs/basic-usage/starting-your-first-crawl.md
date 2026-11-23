---
title: Your first crawl
weight: 1
---

The simplest way to start crawling is to build a crawler and read its events:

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

Each event contains a `Progress` snapshot with live crawl statistics. The `Finished` event also contains a `FinishReason` that tells you why the crawl stopped. Check its optional `error` for scheduler or storage failures. See [tracking progress](tracking-progress.md) for details.

By default, the crawler processes up to 10 URLs concurrently, stays on the same hostname and respects robots rules. Results arrive in completion order. Page and depth limits are unlimited unless you set them, as the example does.

Keep reading until `next()` returns `None`, including when cancelling a crawl. This lets the scheduler finish cleanup. See [graceful shutdown](../advanced-usage/graceful-shutdown.md).

You can also register [closure callbacks](using-observers.md) for logging or metrics. For asynchronous work such as saving pages to a database, use the event loop above.
