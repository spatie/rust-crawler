---
title: Limits
weight: 2
---

By default, the crawler continues until it has crawled every page it can find. This behavior might cause issues if you are working in an environment with limitations such as a serverless environment.

## Crawl depth

You can limit how deep the crawler will go using the `max_depth` method.

```rust,no_run
use spatie_crawler::Crawler;

fn shallow_crawler() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .max_depth(2)
        .build()
}
```

A depth of 0 means only the start URL will be crawled. A depth of 1 means the start URL and any pages it links to, and so on. Additional `seed_urls` are independent roots at depth 0.

The crawler fetches pages at the maximum depth but does not schedule their discoveries. XML sitemap discoveries preserve the sitemap's depth rather than adding an HTML-link level, but discovery scheduling still stops at the configured maximum depth. First discovery wins during deduplication; concurrency does not guarantee that the recorded depth is the shortest path.

## Crawl and time limits

The crawl behavior can be controlled with these options:

| Method | Budget |
| --- | --- |
| `max_pages(count)` | URL jobs in this execution |
| `max_pages_total(count)` | Persisted URL-attempt budget across executions |
| `time_limit(duration)` | Elapsed time in this execution |
| `time_limit_total(duration)` | Cumulative elapsed time across executions |

All four default to unlimited. When both execution and cumulative limits are set, the tighter remaining budget wins. Zero pages is valid and fetches nothing. When a limit stops the crawl with work remaining, the final `CrawlEvent::Finished` reports `FinishReason::PageLimit` or `FinishReason::TimeLimit`. Inspect its `error` too for storage or scheduler failures.

Page budgets count URL jobs, including HTTP/transport failures, MIME skips and noindex skips. A retry stays in the same job. Scope, depth and robots.txt refusals before fetching do not consume page attempts. Robots requests are not page attempts. Attempt slots are reserved before concurrent work, preventing page-budget overshoot. For persisted budget and crash behavior, see [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees).

## Using the total crawl limit

The `max_pages_total` method allows you to limit the total number of URL jobs across executions. Use the same `SqliteStore` checkpoint to resume the crawl.

```rust,no_run
use std::path::Path;
use spatie_crawler::{Crawler, SqliteStore};

fn total_limit(database: &Path) -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .store(SqliteStore::open(database)?)
        .max_pages_total(5)
        .build()
}
```

Once the stored attempt count reaches 5, reopening the same checkpoint with this limit will not fetch more URLs. See [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees) for ownership, recovery and durability requirements.

## Using the current crawl limit

The `max_pages` method limits how many URL jobs will be processed in a single execution. This is especially useful when [crawling across multiple requests](../advanced-usage/crawling-across-requests.md).

```rust,no_run
use std::path::Path;
use spatie_crawler::{Crawler, SqliteStore};

fn current_limit(database: &Path) -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .store(SqliteStore::open(database)?)
        .max_pages(5)
        .build()
}
```

Each execution processes up to 5 URL jobs, without a total page limit. Reopen the checkpoint after the previous stream has ended to process the next batch.

## Using time limits

The `time_limit_total` method sets the maximum execution time across all executions. The `time_limit` method sets the maximum execution time for a single crawl. Both accept a `Duration`.

```rust,no_run
use std::path::Path;
use std::time::Duration;
use spatie_crawler::{Crawler, SqliteStore};

fn timed_crawler(database: &Path) -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .store(SqliteStore::open(database)?)
        .time_limit_total(Duration::from_secs(60))
        .time_limit(Duration::from_secs(30))
        .build()
}
```

Elapsed time includes initialization and output backpressure. `Progress::elapsed_ms` describes the current execution; `total_elapsed_ms` includes prior executions. See [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees) for when elapsed time is persisted.

Time limits are not process deadlines. They stop scheduling work and recover pending claims, but do not guarantee the process exits or output flushes at that instant. A blocked observer or event consumer can delay completion. Already-running blocking extraction can outlive cancellation. Keep draining the stream after cancellation to receive the final event.

Use [request timeouts](configuring-requests.md#timeouts) to bound individual asynchronous fetches and renderer calls. Use [response limits](handling-responses.md#maximum-response-size) to bound individual bodies. Neither those limits nor the event buffer provide a global memory bound, and there is no total-frontier-size limit.

## Combining limits

All limits can be combined to control the crawler. This function processes at most 5 URL jobs per invocation, up to 10 persisted attempts in total, with execution and cumulative time limits.

```rust,no_run
use std::path::Path;
use std::time::Duration;
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, SqliteStore};

async fn run_batch(database: &Path) -> Result<FinishReason, Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .store(SqliteStore::open(database)?)
        .max_pages(5)
        .max_pages_total(10)
        .time_limit(Duration::from_secs(30))
        .time_limit_total(Duration::from_secs(60))
        .build()?
        .crawl();

    let mut reason = FinishReason::Completed;
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Finished {
            reason: finished,
            error,
            ..
        } = event
        {
            if let Some(error) = error {
                return Err(error.into());
            }
            reason = finished;
        }
    }
    Ok(reason)
}
```

Reopening the same database resumes remaining work. Keep the same seed and apply the desired configuration on each invocation. See [checkpoint guarantees](../advanced-usage/crawling-across-requests.md#checkpoint-guarantees) before running batches against the same store.
