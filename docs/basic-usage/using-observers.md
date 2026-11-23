---
title: Using observers
weight: 3
---

You can use closure callbacks to log crawl results or update metrics. Register an observer with `on_event`:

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

The callback receives a `CrawlEvent` with the page or failure and live crawl statistics. See [crawl responses](handling-crawl-responses.md) and [tracking progress](tracking-progress.md). `on_will_crawl` runs once before a URL's first fetch, not before each retry.

## Using multiple observers

You can add multiple observers. They will all be notified in the order they were added, before the event enters the stream:

Use a `move` closure and `Arc` to share state with your application. Callbacks must be `Send + Sync + 'static`.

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

Keep callbacks short: blocking or slow work delays the crawl and cancellation. Use the [async event stream](starting-your-first-crawl.md) for database writes and file output. To modify pages before they are completed, use a [custom request handler](../advanced-usage/custom-request-handlers.md).
