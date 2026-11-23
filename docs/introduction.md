---
title: Introduction
weight: 1
---

This package crawls websites concurrently using Rust and Tokio. Configure a crawler with a builder, then consume its async event stream. You can replace the URL policy, HTTP transport, link extractor, renderer, throttle, handlers and crawl store.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_pages(100)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => println!("{}: {}", page.url, page.status),
            CrawlEvent::Failed { url, error, .. } => eprintln!("{}: {error}", url.url),
            CrawlEvent::Finished { error: Some(error), .. } => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}
```

The default crawl stays on the seed's hostname and respects robots rules. Responses arrive through a bounded stream, so you do not have to keep every page body in memory. The default URL queue still grows with discoveries; use a SQLite checkpoint for a disk-backed queue.

The library and CLI do not require PHP or Node. Optional JavaScript rendering controls an installed Chromium directly through CDP, or uses Cloudflare Browser Rendering. Native browser networking requires a trusted environment; read the [rendering security notes](advanced-usage/rendering-javascript.md) before enabling it.

## Coming from the PHP crawler

These docs follow the [PHP crawler's documentation](https://spatie.be/docs/crawler) structure. Rust uses owned builder values, traits and async streams rather than PHP inheritance and a blocking `start()` call.

Some defaults differ. Rust stays on the same host by default, uses a 30-second request timeout and retries twice. Trailing slashes and query ordering remain significant URL identities. The default HTTP transport cannot report curl-equivalent DNS, TCP, TLS or exact wire-first-byte timings. See [crawl responses](basic-usage/handling-crawl-responses.md) for the measurements it does provide.

This is a crawler library and command-line tool, not a hosted Firecrawl replacement. It includes Markdown extraction, metadata and sitemap-based mapping, but no HTTP server, AI extraction, cloud search or PDF/Office parsing.

Continue with [installation & setup](installation-setup.md).
