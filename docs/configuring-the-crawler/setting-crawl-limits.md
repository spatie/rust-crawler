---
title: Limits
weight: 2
---

By default, the crawler continues until it has crawled every page it can find. This behavior might cause issues if you are working in an environment with limitations such as a serverless environment.

## Crawl depth

You can limit how deep the crawler will go using the `max_depth` method.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_depth(2)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

A depth of 0 means only the start URL will be crawled. A depth of 1 means the start URL and any pages it links to, and so on. Additional `seed_urls` are independent roots at depth 0.

The crawler fetches pages at the maximum depth but does not schedule their discoveries. XML sitemap discoveries preserve the sitemap's depth rather than adding an HTML-link level, but discovery scheduling still stops at the configured maximum depth. First discovery wins during deduplication; concurrency does not guarantee that the recorded depth is the shortest path.

## Crawl and time limits

The crawl behavior can be controlled with these options:

- `max_pages_total()`: the maximum number of URLs to crawl across all executions
- `max_pages()`: how many URLs to process during the current crawl
- `time_limit_total()`: the maximum execution time across all executions, expressed as a `Duration`
- `time_limit()`: the maximum execution time for the current crawl, expressed as a `Duration`

When any of these limits are reached with work remaining, the crawler stops and reports a `FinishReason` in the final `CrawlEvent::Finished`. This will be `FinishReason::PageLimit` or `FinishReason::TimeLimit`. See [tracking progress](/docs/rust-crawler/v1/basic-usage/tracking-progress) for details. Inspect the final event's `error` too for storage or scheduler failures.

All four default to unlimited. When both execution and cumulative limits are set, the tighter remaining budget wins. Zero pages is valid and fetches nothing.

Page budgets count URL jobs, including HTTP/transport failures, MIME skips and noindex skips. A retry stays in the same job. Scope, depth and robots.txt refusals before fetching do not consume page attempts. Robots requests are not page attempts. Attempt slots are reserved before concurrent work, preventing page-budget overshoot. For persisted budget and crash behavior, see [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees).

## Using the total crawl limit

The `max_pages_total()` method allows you to limit the total number of URLs to crawl, no matter how often you call the crawler. You must use the same store, such as the `SqliteStore` checkpoint below, to retain the total across executions.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, SqliteStore};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let queue = Arc::new(SqliteStore::open("crawl.sqlite")?);

    // Crawls 5 URLs and ends.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages_total(5)
        .build()?
        .crawl();
    let mut reason = FinishReason::Completed;
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Finished {
            reason: finished, ..
        } = event
        {
            reason = finished;
        }
    }
    // reason will be FinishReason::PageLimit if work remains.

    // Doesn't crawl further as the total limit is reached.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages_total(5)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Once the stored attempt count reaches 5, reopening the same checkpoint with this limit will not fetch more URLs. See [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees) for ownership, recovery and durability requirements.

## Using the current crawl limit

The `max_pages()` method limits how many URLs will be crawled in a single execution. This is especially useful when [crawling across multiple requests](/docs/rust-crawler/v1/advanced-usage/crawling-across-requests). This code will process up to 5 pages with each execution, without a total limit of pages to crawl.

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let queue = Arc::new(SqliteStore::open("crawl.sqlite")?);

    // Crawls 5 URLs and ends.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages(5)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}

    // Crawls the next 5 URLs and ends.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages(5)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Reuse the store only after the previous stream has ended. Across processes, reopen the same checkpoint to process the next batch.

## Using time limits

The `time_limit_total()` method sets the maximum execution time across all executions. The `time_limit()` method sets the maximum execution time for a single crawl. Both accept a `Duration`.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, SqliteStore};
use std::sync::Arc;
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Stop crawling after 60 seconds total
    let mut crawl = Crawler::builder("https://example.com")?
        .time_limit_total(Duration::from_secs(60))
        .build()?
        .crawl();
    let mut reason = FinishReason::Completed;
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Finished {
            reason: finished, ..
        } = event
        {
            reason = finished;
        }
    }
    // reason will be FinishReason::TimeLimit if time ran out.

    // Stop each execution after 30 seconds, but allow resuming
    let queue = Arc::new(SqliteStore::open("crawl.sqlite")?);
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .time_limit(Duration::from_secs(30))
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Elapsed time includes initialization and output backpressure. `Progress::elapsed_ms` describes the current execution; `total_elapsed_ms` includes prior executions. See [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees) for when elapsed time is persisted.

Time limits are not process deadlines. They stop scheduling work and recover pending claims, but do not guarantee the process exits or output flushes at that instant. A blocked observer or event consumer can delay completion. Already-running blocking extraction can outlive cancellation. Keep draining the stream after cancellation to receive the final event.

Use [request timeouts](configuring-requests.md#timeouts) to bound individual asynchronous fetches and renderer calls. Use [response limits](handling-responses.md#maximum-response-size) to bound individual bodies. Neither those limits nor the event buffer provide a global memory bound, and there is no total-frontier-size limit.

## Combining limits

All limits can be combined to control the crawler:

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let queue = Arc::new(SqliteStore::open("crawl.sqlite")?);

    // Crawls 5 URLs and ends.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages_total(10)
        .max_pages(5)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}

    // Crawls the next 5 URLs and ends.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages_total(10)
        .max_pages(5)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}

    // Doesn't crawl further as the total limit is reached.
    let mut crawl = Crawler::builder("https://example.com")?
        .shared_store(queue.clone())
        .max_pages_total(10)
        .max_pages(5)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

These comments assume a fresh checkpoint and enough discoverable URLs. Reopening the same database resumes remaining work and retains its budgets. Keep the same seed and apply the desired configuration on each invocation. Never run crawls concurrently against the same shared store. See [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees) before running batches against the same store.
