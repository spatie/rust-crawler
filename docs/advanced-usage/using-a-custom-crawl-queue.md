---
title: Custom crawl queue
weight: 5
---

When crawling a site, the crawler stores URLs to be crawled in a queue. By default, this queue is stored in memory using the built-in `MemoryStore`.

When a site is very large you may want to store that queue elsewhere, for example in a database. Use the built-in `SqliteStore` for on-disk or resumable crawls. You can write your own crawl queue by implementing the `spatie_crawler::CrawlStore` trait. Use only one active scheduler per store; see [checkpoint guarantees](crawling-across-requests.md#checkpoint-guarantees).

<a id="url-normalization"></a>

## URL normalization

The built-in `MemoryStore` normalizes URLs before using them as deduplication keys. `SqliteStore` uses the same rules. This means that `https://Example.com/page` and `https://example.com/page` are treated as the same URL, preventing redundant requests.

The following normalizations are applied:

- Lowercasing scheme and host
- Removing default ports (`:80` for http, `:443` for https)
- Stripping URL fragments

Unlike the PHP queue, trailing slashes, query ordering and empty query strings remain significant.

The original URL is preserved on the `CrawlUrl` object and used for HTTP requests and observer notifications. Only the internal deduplication key uses the normalized form.

If you implement a custom crawl queue, consider applying similar normalizations to avoid crawling duplicate URLs. Use `spatie_crawler::url_key` to apply the built-in rules. The first discovery determines parent URL, link text, depth and resource type; with concurrent crawling, this may not be the shortest path to a page. Keep terminal identities too, so rediscovery does not enqueue completed URLs again.

## Required operations

The `CrawlStore` trait requires the following methods:

| Method | Contract |
| --- | --- |
| `initialize(seed)` | Bind the store to a normalized seed identity. Repeating that seed is allowed; a different seed must fail. |
| `enqueue(urls)` | Insert new identities as queued, preserving first-discovery payloads and ignoring duplicates in every state. |
| `claim()` | Atomically move one queued URL to in-flight and return it, or return `None` when no queued URL exists. |
| `complete(url, outcome, discovered)` | Atomically make an in-flight URL terminal and enqueue its new discoveries. Reject completion of an unclaimed or already completed URL. |
| `recover()` | Return abandoned in-flight claims to queued state without losing payloads or terminal identities. Safe to repeat under exclusive scheduler ownership. |
| `counts()` | Report consistent discovered, queued, in-flight, succeeded, failed, skipped, and mapped totals. |
| `budget()` | Return cumulative `attempted` and `elapsed_ms` values. |
| `record_attempt()` | Persist one URL-job attempt before its first fetch, not once per retry. |
| `add_elapsed(duration)` | Add execution elapsed time to the persisted budget. |

`Outcome`, `StoreCounts` and `StoreBudget` live in `spatie_crawler::store`. Outcomes are `Succeeded`, `Failed`, `Skipped` or `Mapped`. Counts describe state: discovered URLs equal queued, in-flight and terminal URLs combined. The `counts()` method is used by the `Progress` object to report queue statistics. See [tracking progress](../basic-usage/tracking-progress.md) for details.

## Implementing an adapter

This example delegates to `MemoryStore`. Replace those calls with your own storage operations to persist the queue. Add `async-trait = "0.1"` to your dependencies:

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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .store(MyCustomQueue::default())
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

## Durability and cancellation

Completion and discovery insertion must share one transaction, so a crash cannot save the parent without its children. Claims, deduplication, counts and budget updates also need atomic operations.

Cancellation can drop a store future while backend work is still running. Prevent late writes from racing with recovery: keep exclusive scheduler ownership and finish prior writes before recovery runs. The built-in SQLite store serializes blocking work through its connection.

Recovery runs at startup and during cleanup. Preserve recorded attempts and terminal URLs. Follow the [checkpoint guarantees](crawling-across-requests.md#checkpoint-guarantees) for recovery, elapsed-time accounting and output delivery. `complete` receives discoveries and an outcome, not the page body.

## Testing a store

Test duplicate URLs, invalid completions, all terminal outcomes, recovery, counts and cumulative limits. Reopen persistent storage after an interrupted claim and check that it can be claimed again. Reject different seeds and prevent concurrent schedulers. The repository's `tests/storage.rs` exercises these operations on both built-in stores.
