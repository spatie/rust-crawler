---
title: Tracking progress
weight: 6
---

The crawler provides real-time progress tracking through the `Progress` object and reports why a crawl stopped through the `FinishReason` enum.

## Progress

Here's an example that logs progress during a crawl:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .on_event(|event| {
        if let CrawlEvent::Page { page, progress } = event {
            println!(
                "[{}/{}] {}",
                progress.succeeded + progress.failed,
                progress.discovered,
                page.url
            );
        }
    })
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## FinishReason

The `Finished` event contains a `FinishReason` enum that tells you why the crawl stopped:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .max_pages_total(100)
    .build()?
    .crawl();
while let Some(event) = crawl.next().await {
    if let CrawlEvent::Finished {
        reason,
        progress,
        error,
    } = event
    {
        println!("Crawl finished: {reason:?}");
        println!(
            "Crawled {} URLs, {} failed",
            progress.succeeded, progress.failed
        );
        if reason == FinishReason::Completed {
            println!("All URLs have been processed");
        }
        if let Some(error) = error {
            return Err(error.into());
        }
    }
}
# Ok(())
# }
```

Check `progress.failed` and `error` even when `Completed`.

## Prometheus

Serve this snapshot yourself:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?.build()?.crawl();
while let Some(event) = crawl.next().await {
    if let CrawlEvent::Finished { progress, .. } = event {
        println!("{}", progress.prometheus());
    }
}
# Ok(())
# }
```

The CLI writes a final snapshot:

```sh
rust-crawler crawl https://example.com --limit 100 --metrics crawl.prom
```

Protect output files containing URLs or page content.

See [Rust progress contracts](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#tracking-progress).
