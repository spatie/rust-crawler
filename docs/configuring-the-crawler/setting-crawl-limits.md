---
title: Limits
weight: 2
---

By default, the crawler continues until it has crawled every page it can find. This behavior might cause issues if you are working in an environment with limitations such as a serverless environment.

## Crawl depth

You can limit how deep the crawler will go using the `max_depth` method.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .max_depth(2)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

A depth of 0 means only the start URL will be crawled. A depth of 1 means the start URL and any pages it links to, and so on. Additional `seed_urls` are independent roots at depth 0.

The depth of a page is the smallest number of links needed to reach it from a root. To guarantee this, the crawler waits for all jobs of one depth to finish before it starts jobs of the next depth when a depth limit is set.

## Crawl and time limits

The crawl behavior can be controlled with these options:

- `max_pages_total()`: the maximum number of URLs to crawl across all executions
- `max_pages()`: how many URLs to process during the current crawl
- `time_limit_total()`: the maximum execution time across all executions
- `time_limit()`: the maximum execution time for the current crawl

When any of these limits are reached with work remaining, the crawler stops and reports a `FinishReason` in `CrawlEvent::Finished`. See [tracking progress](/docs/rust-crawler/v1/basic-usage/tracking-progress) for details. Inspect its `error` too.

All four default to unlimited. The tighter remaining budget wins.

Page limits count jobs, including failures and fetched skips, not retry attempts or pre-fetch refusals.

## URL length

URLs longer than 8192 bytes are not crawled. They are not added to the queue, and a redirect to such a URL is not followed: the redirecting URL is reported as failed.

## Using the total crawl limit

The `max_pages_total()` method allows you to limit the total number of URLs to crawl, no matter how often you call the crawler. Reuse the same store to retain totals.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, SqliteStore};
use std::sync::Arc;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Once attempted and queued URLs together reach the total limit, newly discovered URLs are no longer added to the queue, as they would never be crawled. This keeps the queue from growing beyond the limit. A crawl whose total limit is used up finishes with `FinishReason::PageLimit`, even when its queue is empty. The per-execution `max_pages()` does not stop discoveries from being queued, so a later execution can still crawl them.

## Using the current crawl limit

The `max_pages()` method limits how many URLs will be crawled in a single execution. This is especially useful when [crawling across multiple requests](/docs/rust-crawler/v1/advanced-usage/crawling-across-requests). This code will process up to 5 pages with each execution, without a total limit of pages to crawl.

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};
use std::sync::Arc;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let queue = Arc::new(SqliteStore::open("crawl.sqlite")?);

// Crawls 5 URLs and ends.
let mut crawl = Crawler::builder("https://example.com")?
    .shared_store(queue.clone())
    .max_pages(5)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}

// Crawls the next 5 URLs and ends.
let mut crawl = Crawler::builder("https://example.com")?
    .shared_store(queue.clone())
    .max_pages(5)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Wait for the previous stream to end before reusing its store.

## Using time limits

The `time_limit_total()` method sets the maximum execution time across all executions. The `time_limit()` method sets the maximum execution time for a single crawl. Both accept a `Duration`.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, SqliteStore};
use std::sync::Arc;
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Time limits are not process deadlines or memory limits. Blocking work can delay completion; keep draining the stream after cancellation.

## Combining limits

All limits can be combined to control the crawler:

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};
use std::sync::Arc;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let queue = Arc::new(SqliteStore::open("crawl.sqlite")?);

// Crawls 5 URLs and ends.
let mut crawl = Crawler::builder("https://example.com")?
    .shared_store(queue.clone())
    .max_pages_total(10)
    .max_pages(5)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}

// Crawls the next 5 URLs and ends.
let mut crawl = Crawler::builder("https://example.com")?
    .shared_store(queue.clone())
    .max_pages_total(10)
    .max_pages(5)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}

// Doesn't crawl further as the total limit is reached.
let mut crawl = Crawler::builder("https://example.com")?
    .shared_store(queue.clone())
    .max_pages_total(10)
    .max_pages(5)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

These comments assume a fresh checkpoint and enough URLs. Never run concurrent crawls against the same store.
