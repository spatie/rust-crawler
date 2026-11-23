---
title: Crawling across requests
weight: 4
---

You can use `max_pages()` to break up long running crawls across multiple HTTP requests. This is useful in serverless environments or when you want to avoid timeouts. See [setting crawl limits](../configuring-the-crawler/setting-crawl-limits.md) for all available limit options.

## Initial request

To start crawling across different requests, create a queue instance and pass it to the crawler. The crawler will fill the queue as pages are processed and new URLs are discovered. Use `SqliteStore` to save queued URLs and their processing state without a separate serialization step:

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let queue = SqliteStore::open("crawl.sqlite")?;

let mut crawl = Crawler::builder("https://example.com")?
    .store(queue)
    .max_pages(10)
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Subsequent requests

For following requests, reopen the queue and pass it to the crawler:

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let queue = SqliteStore::open("crawl.sqlite")?;

let mut crawl = Crawler::builder("https://example.com")?
    .store(queue)
    .max_pages(10)
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The behavior is based on the information in the queue. Only if the same database is opened will the crawler continue where it left off. When a completely new database is passed, the limits of previous crawls won't apply.

<a id="checkpoint-guarantees"></a>

## Checkpoint guarantees

Use one crawl per store, drain the stream before reopening it, and reapply the same seed and configuration. Checkpoints save URL state, not output; crashes can lose output or elapsed time. Read the [checkpoint and delivery contracts](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#crawling-across-requests) before using persistent crawls.
