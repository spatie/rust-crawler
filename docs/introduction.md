---
title: Introduction
weight: 1
---

This package provides a powerful, easy to use type to crawl links on a website. Under the hood, Tokio tasks are used to crawl multiple URLs concurrently.

Because the crawler can execute JavaScript, it can crawl JavaScript rendered sites. Under the hood, Chrome or Chromium can power this feature. See the [JavaScript rendering](advanced-usage/rendering-javascript.md) page for details.

Here's a quick example:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .on_event(|event| {
        if let CrawlEvent::Page { page: response, .. } = event {
            println!("{}: {}", response.url, response.status);
        }
    })
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Or collect all URLs on a site:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .max_depth(3)
    .build()?
    .crawl();
let mut urls = Vec::new();

while let Some(event) = crawl.next().await {
    if let CrawlEvent::Page { page, .. } = event {
        urls.push(page.discovered);
    }
}
# Ok(())
# }
```

The crawler stays on the same hostname and respects robots rules by default. Continue with [installation & setup](installation-setup.md).
