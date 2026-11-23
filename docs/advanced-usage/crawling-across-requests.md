---
title: Crawling across requests
weight: 4
---

Use a `SqliteStore` checkpoint to split a crawl into executions. This works for CLI batches, background workers, or an application that starts a batch from an HTTP request. The crate does not provide an HTTP server.

Unlike PHP queue serialization, the SQLite store updates the frontier as work completes. There is no separate serialization step after each batch.

## Initial request

Choose a checkpoint path and seed that identify one crawl. `max_pages` limits the current execution; `max_pages_total` and `time_limit_total` constrain the same crawl across executions.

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

Keep consuming through the end of the stream, not just until the first page or the `Finished` event. The scheduler must finish and release the checkpoint before another execution opens it. If your request is about to time out, request cancellation early and keep draining. See [graceful shutdown](graceful-shutdown.md).

## Subsequent requests

Reopen the same file, use the same seed, and supply the intended configuration again. Running this example repeatedly takes further batches of up to ten URL jobs.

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

Startup returns in-flight claims to the queue. Completed, failed, skipped, and mapped URLs remain terminal; they are not automatically retried on resume. Newly supplied scope and depth policies apply to queued work. A URL refused on resume becomes a terminal skip.

Configuration is not stored. Reapply headers, authentication, scope, extractors, renderers, and limits yourself. A checkpoint with a different seed is rejected. Use a new checkpoint for a fresh crawl or to fetch terminal URLs again.

## Budgets and progress

`max_pages` and `time_limit` are per-execution limits. Their `_total` counterparts subtract persisted attempts or elapsed time from the configured total. The tighter remaining limit wins. Repeating a total of 1,000 does not grant another 1,000 attempts on every resume.

An attempt is one URL job, not one retry. The store records it before its first fetch, so interrupted attempts still consume the total budget. Scope/depth/robots refusals and mapped targets do not consume fetch attempts. Discovery and terminal counts are cumulative; retries and malformed-reference counts describe the current execution.

Elapsed time includes initialization and event-stream backpressure. It is persisted during scheduler cleanup, including normal completion and handled cancellation. A hard process crash can lose elapsed time from the interrupted execution. Persisted attempts are not refunded. Total elapsed time is therefore not a crash-proof wall-clock deadline or a billing limit.

## Checkpoint leases

`SqliteStore::open` takes an exclusive OS lease using a companion `.lock` file. Another open of the same checkpoint fails while the store is alive, including before a crawl starts or after it finishes if your application retains a shared store reference. You must also ensure only one scheduler uses an existing store instance. `shared_store` does not enforce that requirement; sharing one instance bypasses the separate-open protection.

Do not delete a lock file to bypass an active lease. Keep the database, WAL, and related files together. Stop the scheduler and release all store references before moving or reopening a checkpoint. A stale filename is not itself an active OS lease; a crashed process releases the lease.

## Output is not a checkpoint

The store atomically commits completion and discoveries **before** emitting the page/failure/mapping event. A crash after that commit can leave a terminal URL whose event never reached your output. An interrupted fetch can also run again after recovery.

Neither the event stream nor `on_event` provides exactly-once output, output acknowledgements, or a durable page archive. Appending JSONL is not an atomic transaction with the frontier. Persist results separately. If your application needs atomic completion and result storage, design a storage protocol for that requirement rather than treating emitted events as an acknowledged queue. See the [custom store contract](using-a-custom-crawl-queue.md).
