---
title: Tracking progress
weight: 6
---

Every event contains a `Progress` snapshot. Use it to report work without counting events yourself. Event counts and URL counts differ because a URL can cause several events.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::Page { page, progress } = event {
                println!("{} succeeded, {} failed, {} queued: {}",
                    progress.succeeded, progress.failed, progress.queued, page.url);
            }
        })
        .build()
}
```

## Progress fields

| Field | Meaning |
| --- | --- |
| `discovered` | URLs accepted into the store. |
| `queued` | URLs waiting for work. |
| `in_flight` | Claimed URL jobs. |
| `succeeded` / `failed` / `skipped` | Stored terminal outcomes. |
| `attempted` | URL fetch jobs started, excluding retries. |
| `retries` | Extra fetch attempts in this execution. |
| `mapped` | Stored mapping discoveries not fetched as pages. |
| `malformed` | Invalid references reported in this execution, not fetch failures. |
| `elapsed_ms` | Elapsed time in this execution. |
| `total_elapsed_ms` | Persisted elapsed time plus the current execution. |

Stored counts and attempt budgets survive checkpoint resumes. `retries`, `malformed` and `elapsed_ms` describe the current execution. Scope refusals can produce a `Skipped` event without becoming stored outcomes. A noindex page can contribute links while counting as a stored skip.

## Finish reasons

The `Finished` event reports why scheduling stopped:

| Reason | Meaning |
| --- | --- |
| `Completed` | No work remains. |
| `PageLimit` | An execution or cumulative page budget was reached. |
| `TimeLimit` | An execution or cumulative elapsed budget was reached. |
| `Stopped` | A handler or `stop_when` condition requested a stop. |
| `Cancelled` | The cancellation token was cancelled. |
| `Failed` | The scheduler or store failed; inspect `error`. |

`Completed` does not imply every URL succeeded. Check `progress.failed` too. Limits and application stops leave work for a later checkpoint execution. See [limits](../configuring-the-crawler/setting-crawl-limits.md).

## Prometheus

`Progress::prometheus()` returns a text-format snapshot with fixed `crawler_*` gauge names and no URL labels. It includes `crawler_elapsed_seconds` for the current execution. Serve the latest snapshot from your application's metrics endpoint; the library does not start a server.

```rust,no_run
use spatie_crawler::CrawlEvent;

fn final_metrics(event: &CrawlEvent) -> Option<String> {
    match event {
        CrawlEvent::Finished { progress, .. } => Some(progress.prometheus()),
        _ => None,
    }
}
```

The CLI can write a final snapshot:

```sh
rust-crawler crawl https://example.com --limit 100 --metrics crawl.prom
```

This writes a file at completion, not a live metrics endpoint. The CLI also supports `RUST_LOG` filtering for structured diagnostics on stderr. Protect logs and output files; URLs and page content can contain secrets.
