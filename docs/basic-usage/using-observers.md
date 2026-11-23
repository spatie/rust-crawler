---
title: Using observers
weight: 3
---

For more structured crawl handling, you can register observers using `on_event` closures:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The `Page` event contains a `Progress` object with live crawl statistics and a `Page` that provides access to `found_on`, `link_text`, `resource_type`, and other response data. URL metadata lives on `page.discovered`. See [tracking progress](tracking-progress.md) for more on `Progress`.

The `Failed` event also includes `found_on`, `link_text`, and `resource_type` metadata since there is no `Page` available for failed requests. These fields live on `url`. See [crawl responses](handling-crawl-responses.md) for the optional HTTP response.

## Using multiple observers

You can add multiple observers. They will all be notified of every crawl event. You can also chain separate `on_event` calls:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

They will all be called in the order they were added. Callbacks run before events enter the stream. Rust uses closures rather than PHP observer subclasses.

## Async work

Use the [async event stream](starting-your-first-crawl.md) for slow or asynchronous work; callbacks are synchronous. See [Rust observer details](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#using-observers) for callback requirements and request handlers.
