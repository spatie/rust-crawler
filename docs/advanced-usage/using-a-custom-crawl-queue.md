---
title: Custom crawl queue
weight: 5
---

When crawling a site, the crawler stores URLs to be crawled in a queue. By default, this queue is stored in memory using the built-in `MemoryStore`.

<a id="url-normalization"></a>

## URL normalization

The built-in `MemoryStore` normalizes URLs before using them as deduplication keys. `SqliteStore` uses the same rules. This means that `https://Example.com/page` and `https://example.com/page` are treated as the same URL, preventing redundant requests.

The following normalizations are applied:

- Lowercasing scheme and host
- Removing default ports (`:80` for http, `:443` for https)
- Stripping URL fragments

Trailing slashes, query ordering and empty query strings remain significant.

The original URL is preserved on the `CrawlUrl` object and used for HTTP requests and observer notifications. Only the internal deduplication key uses the normalized form.

If you implement a custom crawl queue, consider applying similar normalizations to avoid crawling duplicate URLs.

When a site is very large you may want to store that queue elsewhere, for example in a database. You can write your own crawl queue by implementing the `CrawlStore` trait:

This example delegates to `MemoryStore`. Add `async-trait = "0.1"` to your dependencies:

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::store::{Outcome, StoreBudget, StoreCounts};
use spatie_crawler::{CrawlStore, CrawlUrl, Crawler, MemoryStore};
use std::time::Duration;

#[derive(Default)]
struct MyCustomQueue {
    inner: MemoryStore,
}

#[async_trait]
impl CrawlStore for MyCustomQueue {
    async fn initialize(&self, seed: &str) -> spatie_crawler::Result<()> {
        self.inner.initialize(seed).await
    }

    async fn enqueue(&self, urls: Vec<CrawlUrl>) -> spatie_crawler::Result<()> {
        self.inner.enqueue(urls).await
    }

    async fn claim(&self) -> spatie_crawler::Result<Option<CrawlUrl>> {
        self.inner.claim().await
    }

    async fn complete(
        &self,
        url: &CrawlUrl,
        outcome: Outcome,
        discovered: Vec<CrawlUrl>,
    ) -> spatie_crawler::Result<()> {
        self.inner.complete(url, outcome, discovered).await
    }

    async fn recover(&self) -> spatie_crawler::Result<()> {
        self.inner.recover().await
    }

    async fn counts(&self) -> spatie_crawler::Result<StoreCounts> {
        self.inner.counts().await
    }

    async fn budget(&self) -> spatie_crawler::Result<StoreBudget> {
        self.inner.budget().await
    }

    async fn record_attempt(&self) -> spatie_crawler::Result<()> {
        self.inner.record_attempt().await
    }

    async fn add_elapsed(
        &self,
        elapsed: Duration,
    ) -> spatie_crawler::Result<()> {
        self.inner.add_elapsed(elapsed).await
    }
}

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .store(MyCustomQueue::default())
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Use only one crawl per store. A custom store must atomically complete a URL and enqueue its discoveries. Finish pending writes before recovering interrupted claims, including during cancellation. Claim queued URLs in the order they were added, like the built-in stores; the [depth limit](../configuring-the-crawler/setting-crawl-limits.md) relies on that order to crawl one depth at a time.

Here are the built-in queue implementations:

- `MemoryStore`: in memory.
- `SqliteStore`: on disk, with checkpoint recovery.
