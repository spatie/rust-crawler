---
title: Collecting URLs
weight: 4
---

The most common use case is to collect all URLs on a site. Collect `Page` events into a vector:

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
    match event {
        CrawlEvent::Page { page, .. } => urls.push(page.discovered),
        CrawlEvent::Failed { url, error, .. } => {
            eprintln!("{}: {error}", url.url)
        }
        CrawlEvent::Finished {
            error: Some(error), ..
        } => return Err(error.into()),
        _ => {}
    }
}
for crawled_url in &urls {
    println!("{} (depth {})", crawled_url.url, crawled_url.depth);
}
# Ok(())
# }
```

Each `CrawlUrl` has these properties:

- `url`
- `found_on`
- `link_text`
- `depth`
- `resource_type`

The example collects successful URLs only; handle `Failed` separately to include broken URLs.

The `resource_type` property defaults to `ResourceType::Link`. When you use `also_extract()` or `extract_all()`, collected URLs will include the appropriate resource type for each discovered asset. See [extracting resources](../configuring-the-crawler/extracting-resources.md) for details.

Any observers or closure callbacks you've registered will still be called alongside the URL collection.

## Map without downloading every page

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .discover_sitemaps(true)
    .map_only(true)
    .build()?
    .crawl();
while let Some(event) = crawl.next().await {
    match event {
        CrawlEvent::Discovered { url, .. } => println!("{}", url.url),
        CrawlEvent::Page { page, .. } if !page.document.is_sitemap => {
            println!("{}", page.url);
        }
        CrawlEvent::Failed { url, error, .. } => {
            eprintln!("{}: {error}", url.url)
        }
        CrawlEvent::Finished {
            error: Some(error), ..
        } => return Err(error.into()),
        _ => {}
    }
}
# Ok(())
# }
```

Mapping reports unfetched `Discovered` URLs, not reachability or recursive traversal.

See [Rust collection details](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#collecting-urls) for URL metadata, mapping and batch roots.
