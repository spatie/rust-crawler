---
title: Using observers
weight: 3
---

Register `on_event` closures for short synchronous logging or metrics. An observer receives a borrowed `CrawlEvent`, including its progress snapshot.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .on_will_crawl(|url| println!("Fetching {}", url.url))
        .on_event(|event| match event {
            CrawlEvent::Page { page, progress } => {
                println!("{}: {} ({} succeeded)", page.url, page.status, progress.succeeded);
            }
            CrawlEvent::Failed { url, error, .. } => eprintln!("{}: {error}", url.url),
            CrawlEvent::Finished { reason, .. } => println!("Finished: {reason:?}"),
            _ => {}
        })
        .build()
}
```

`on_will_crawl` runs once before a URL's first fetch, not before each retry. Request hooks run per attempt; see [configuring requests](../configuring-the-crawler/configuring-requests.md).

## Multiple observers

Call `on_event` more than once to register multiple observers. They run in registration order, before the event enters the stream. Stream consumers still receive the same events.

Rust does not require an observer base class. Use a function or capture an owned service in a `move` closure. Closures must be `Send + Sync + 'static`; use `Arc` and suitable synchronization for shared mutable state.

```rust,no_run
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
use spatie_crawler::{CrawlEvent, Crawler};

fn configured() -> spatie_crawler::Result<(Crawler, Arc<AtomicUsize>)> {
    let pages = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&pages);
    let crawler = Crawler::builder("https://example.com")?
        .on_event(move |event| {
            if matches!(event, CrawlEvent::Page { .. }) {
                observed.fetch_add(1, Ordering::Relaxed);
            }
        })
        .on_event(|event| {
            if let CrawlEvent::Finished { reason, .. } = event {
                println!("Finished: {reason:?}");
            }
        })
        .build()?;
    Ok((crawler, pages))
}
```

## Async work

Observers run on the scheduler. Blocking or slow work delays crawling, cancellation and event delivery. Consume the async stream for database writes and file output, or implement `CrawlHandler` when you need to modify a page before completion. See [custom request handlers](../advanced-usage/custom-request-handlers.md).

Observers do not acknowledge durable output. A completed checkpoint entry may exist without a delivered event after a crash. See [crawling across requests](../advanced-usage/crawling-across-requests.md).
