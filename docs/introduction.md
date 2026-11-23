---
title: Introduction
weight: 1
---

This package lets you crawl links on a website. Under the hood, Rust and Tokio are used to crawl multiple URLs concurrently.

Because the crawler can execute JavaScript, it can crawl JavaScript rendered sites. You can use an installed Chrome or Chromium, or Cloudflare Browser Rendering. See [JavaScript rendering](advanced-usage/rendering-javascript.md) for setup and browser safety.

Here's a quick example:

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

The crawler stays on the same hostname and respects robots rules by default. You can process pages as they arrive without keeping every response body in memory, or [collect the URLs](basic-usage/collecting-urls.md) for later use.

You can also extract [images, scripts, metadata and Markdown](configuring-the-crawler/extracting-resources.md), track [progress](basic-usage/tracking-progress.md), or [resume a crawl](advanced-usage/crawling-across-requests.md) from a SQLite checkpoint.

Continue with [installation & setup](installation-setup.md).
