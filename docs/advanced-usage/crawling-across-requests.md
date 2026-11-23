---
title: Crawling across requests
weight: 4
---

You can use `max_pages` to break up long running crawls across multiple requests or worker jobs. This is useful in serverless environments or when you want to avoid timeouts. See [setting crawl limits](../configuring-the-crawler/setting-crawl-limits.md) for all available options.

## Initial request

To start crawling across different requests, create a `SqliteStore` and pass it to the crawler. The store saves queued URLs and their processing state as the crawl progresses, without a separate serialization step:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, SqliteStore};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_pages(10)
        .max_pages_total(1_000)
        .time_limit_total(Duration::from_secs(3_600))
        .store(SqliteStore::open("crawl.sqlite")?)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => println!("{}", page.url),
            CrawlEvent::Finished { reason, error, .. } => {
                eprintln!("{reason:?}: {error:?}");
            }
            _ => {}
        }
    }
    Ok(())
}
```

Keep reading until the stream ends before reopening the checkpoint. If your request is about to time out, [cancel early and let cleanup finish](graceful-shutdown.md).

## Subsequent requests

For following requests, reopen the same database and pass it to the crawler:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, SqliteStore};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_pages(10)
        .max_pages_total(1_000)
        .time_limit_total(Duration::from_secs(3_600))
        .store(SqliteStore::open("crawl.sqlite")?)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Finished { reason, progress, error } = event {
            eprintln!(
                "{reason:?}, {} queued, {} attempts total, error: {error:?}",
                progress.queued, progress.attempted,
            );
        }
    }
    Ok(())
}
```

This processes another batch of up to ten URLs, up to 1,000 attempts and one hour across executions. Use the same seed and reapply your configuration: the database stores crawl state, not headers, filters or renderer settings. A different seed is rejected. Use a new database for a fresh crawl.

<a id="checkpoint-guarantees"></a>

## Checkpoint guarantees

### Recovery and limits

On startup, unfinished claims return to the queue. Completed, failed, skipped and mapped URLs stay terminal and are not fetched again. New scope and depth settings apply to queued work; URLs refused on resume become terminal skips.

Attempt counts are saved before fetching, so interrupted attempts still consume the total page limit. Elapsed time includes initialization and output backpressure, but is saved during cleanup. A crash can lose elapsed time from the interrupted execution; it does not refund attempts. See [limits](../configuring-the-crawler/setting-crawl-limits.md) for what counts toward each limit.

### Exclusive access

Use only one scheduler per store, including stores passed through `shared_store`. `SqliteStore::open` takes an exclusive OS lease through a companion `.lock` file, but sharing an already open store does not prevent concurrent schedulers.

Release all store references before reopening or moving a checkpoint. Keep the database, WAL and related files together. Do not delete a lock file to bypass a live lease. Crashed processes release their OS leases automatically.

### Saving output

A checkpoint saves URL state, not page bodies or acknowledged output. Completion and new discoveries commit before the page, failure or mapping event is emitted. A crash between that commit and delivery can leave a completed URL with no saved result. Interrupted fetches can run again after recovery.

Neither the event stream, observers nor appending JSONL guarantees exactly-once output. Save results separately. If you need completion and result storage to commit atomically, you'll need a storage protocol that covers both; implementing a [custom store](using-a-custom-crawl-queue.md) alone does not provide it.
