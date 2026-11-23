---
title: Your first crawl
weight: 1
---

The simplest way to start crawling is to use closure callbacks:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .on_event(|event| {
        if let CrawlEvent::Page { page: response, .. } = event {
            println!("{}: {}", response.url, response.status);
        }
    })
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Keep reading events until `next()` returns `None`, even with callbacks or cancellation, so the scheduler can finish cleanup.

Each callback (except `on_will_crawl`) receives a `Progress` object with live crawl statistics through its event. See [tracking progress](tracking-progress.md) for details.

The `Finished` event also contains a `FinishReason` enum that tells you why the crawl stopped. Check its optional `error` for scheduler or storage failures.

You can register multiple callbacks of the same type. They will all be called in the order they were added.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

For asynchronous work, use the event loop instead of a synchronous callback. See [Rust event and lifecycle details](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#starting-your-first-crawl).
