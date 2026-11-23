---
title: Graceful shutdown
weight: 6
---

When running the crawler as a long-lived CLI process, you may want to stop it cleanly with `Ctrl+C` (SIGINT) or `SIGTERM` instead of killing it mid-request.

The CLI handles both signals on Unix and Ctrl+C on other platforms.

The library does not register signal handlers. Call `crawl.cancel()` and keep reading until the stream ends. Unlike PHP, cancellation does not wait for in-flight requests to complete normally.

## Handling Ctrl+C and SIGTERM

Enable Tokio's `signal` feature alongside `macros` and `rt-multi-thread`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, FinishReason};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# Ok(())
# }
```

## Resuming after shutdown

This is especially useful when combining with [crawling across requests](crawling-across-requests.md). A graceful shutdown ensures that the crawl queue remains in a consistent state, so you can resume crawling later.

Wait for cleanup before reopening a checkpoint. SIGKILL cannot run cleanup; see the [cancellation and recovery contracts](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#graceful-shutdown).
