---
title: Graceful shutdown
weight: 6
---

Call `Crawl::cancel()` or cancel a clone of `Crawl::cancellation_token()` to interrupt an execution. Then keep draining the stream. The scheduler recovers unfinished claims, records elapsed time, and emits `Finished` with `FinishReason::Cancelled` unless cleanup itself fails.

Cancellation does not wait for every HTTP request to complete normally. It drops pending async processing and requeues unfinished claims. A blocking extractor or backend operation may continue after its future is dropped. Allow cleanup to finish before shutting down the Tokio runtime or reopening a checkpoint.

## Handling Ctrl+C and SIGTERM

Unlike the PHP crawler's automatic `pcntl` integration, the Rust library installs no signal handlers. The executable handles Ctrl+C and, on Unix, SIGTERM. Library users choose how application signals map to cancellation.

This example handles Ctrl+C on every supported platform and SIGTERM on Unix. Your application's Tokio dependency needs the `signal` feature in addition to `macros` and `rt-multi-thread`.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, SqliteStore};

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .store(SqliteStore::open("crawl.sqlite")?)
        .build()?
        .crawl();
    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);
    let mut cancelling = false;

    loop {
        tokio::select! {
            result = &mut shutdown, if !cancelling => {
                result?;
                crawl.cancel();
                cancelling = true;
            }
            event = crawl.next() => {
                let Some(event) = event else { break };
                match event {
                    CrawlEvent::Finished { reason, error, .. } => {
                        if reason == FinishReason::Cancelled {
                            eprintln!("Crawl cancelled; unfinished URLs can be resumed");
                        }
                        if let Some(error) = error {
                            eprintln!("Crawl cleanup failed: {error}");
                        }
                    }
                    other => println!("{other:?}"),
                }
            }
        }
    }
    Ok(())
}
```

The signal branch runs only once. After cancellation the event branch continues until `next()` returns `None`; it does not break at `Finished`. A bounded event channel needs a consumer, including during shutdown. Slow output and observers can delay final-event delivery.

To cancel from another task, clone `crawl.cancellation_token()` before moving the stream and call `token.cancel()` from that task. Dropping the stream also requests cancellation, but cannot await recovery or guarantee receipt of the final event. Do not drop the stream as your normal shutdown procedure.

## Stopping after a completed page

If you want the current handled page committed and emitted before stopping, return `PageAction::Stop` from a [custom handler](custom-request-handlers.md), or use `stop_when` to inspect progress between jobs. Both finish with `FinishReason::Stopped`. Concurrency means other requests may already be in flight; their unfinished claims are recovered rather than drained to normal completion.

## Resuming after shutdown

Reopen the checkpoint with the same seed and configuration after the scheduler releases it. SQLite's exclusive `.lock` lease prevents concurrent opens; shared references can keep that lease alive after the stream ends. Recovery preserves terminal URLs and requeues in-flight ones. See [crawling across requests](crawling-across-requests.md).

SIGKILL, process crashes, and runtime termination do not run graceful cleanup. Startup recovery handles abandoned claims, but elapsed time from the interrupted execution may not have been saved. Persisted attempt budgets remain consumed. Completion commits before event emission, so checkpoint recovery is not an exactly-once output guarantee.
