---
title: Graceful shutdown
weight: 6
---

When running the crawler as a long-lived CLI process, you may want to stop it cleanly with `Ctrl+C` (SIGINT) or `SIGTERM` instead of killing it mid-request.

The CLI handles both signals on Unix and Ctrl+C on other platforms.

In a library application, call `crawl.cancel()` and keep reading until the stream ends. The crawler cancels pending async work, recovers unfinished claims and emits `Finished` with `FinishReason::Cancelled`, unless cleanup fails. It does not wait for every HTTP request to complete normally.

## Handling Ctrl+C and SIGTERM

The library does not install signal handlers. To handle signals in your application, enable Tokio's `signal` feature alongside `macros` and `rt-multi-thread`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?.build()?.crawl();
    let shutdown = async {
        #[cfg(unix)]
        {
            let mut terminate = tokio::signal::unix::signal(
                tokio::signal::unix::SignalKind::terminate(),
            )?;
            tokio::select! {
                result = tokio::signal::ctrl_c() => result,
                _ = terminate.recv() => Ok(()),
            }
        }
        #[cfg(not(unix))]
        {
            tokio::signal::ctrl_c().await
        }
    };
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

After cancellation, keep reading until `next()` returns `None`, not just until `Finished`. Slow output and observers can delay cleanup. Blocking extractors and backend operations can continue after cancellation; let cleanup finish before stopping the runtime or reopening the checkpoint.

To cancel from another task, clone `crawl.cancellation_token()` and call `token.cancel()` there. Dropping the stream requests cancellation too, but cannot wait for cleanup or return the final event.

## Stopping after a completed page

Return `PageAction::Stop` from a [custom handler](custom-request-handlers.md) to commit and emit the current page before stopping. You can also use `stop_when` to inspect progress between jobs. Both finish with `FinishReason::Stopped`; other unfinished claims are recovered for later.

## Resuming after shutdown

This is especially useful when combining with [crawling across requests](crawling-across-requests.md). A graceful shutdown ensures that the crawl queue remains in a consistent state, so you can resume crawling later.

After cleanup, reopen the checkpoint with the same seed and configuration to continue. SIGKILL and process crashes do not run cleanup. See [checkpoint guarantees](crawling-across-requests.md#checkpoint-guarantees) for recovery and output delivery after a crash.
