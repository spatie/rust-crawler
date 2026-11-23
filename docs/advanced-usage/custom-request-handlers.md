---
title: Custom request handlers
weight: 3
---

The crawler uses two handler methods to process results: one for fulfilled requests and one for failed requests. You can replace these with your own implementations to customize how responses and errors are processed.

## Custom fulfilled handler

Create a type that implements `CrawlHandler`, then pass it to the crawler. Add `async-trait = "0.1"` to your dependencies:

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::{CrawlHandler, Crawler, Page, PageAction};

struct MyFulfilledHandler;

#[async_trait]
impl CrawlHandler for MyFulfilledHandler {
    async fn page(
        &self,
        _response: &mut Page,
    ) -> spatie_crawler::Result<PageAction> {
        // Your custom logic here.
        Ok(PageAction::Continue)
    }
}

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .handler(MyFulfilledHandler)
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Custom failed handler

Create a type that implements the `failed` method, then pass it to the crawler:

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::{CrawlFailure, CrawlHandler, Crawler};

struct MyFailedHandler;

#[async_trait]
impl CrawlHandler for MyFailedHandler {
    async fn failed(
        &self,
        _failure: &mut CrawlFailure,
    ) -> spatie_crawler::Result<()> {
        // Your custom logic here.
        Ok(())
    }
}

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .handler(MyFailedHandler)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Keep page URL identities unchanged. Handler actions, error propagation and hook alternatives are described in the [handler reference](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#custom-request-handlers).
