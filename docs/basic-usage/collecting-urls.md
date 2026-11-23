---
title: Collecting URLs
weight: 4
---

The most common use case is to collect all URLs on a site. Collect `Page` events into a vector:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    Ok(())
}
```

This collects a vector of `CrawlUrl` objects. Each `CrawlUrl` has these properties: `url`, `found_on`, `link_text`, `depth` and `resource_type`. Unlike PHP's `foundUrls()`, the example collects successful URLs only. Collect `page.status` and `page.final_url` too if you need them. Handle `Failed` separately to include broken URLs.

The `resource_type` property defaults to `ResourceType::Link`. When you use `also_extract()` or `extract_all()`, collected URLs will include the appropriate resource type for each discovered asset. See [extracting resources](../configuring-the-crawler/extracting-resources.md) for details.

Any observers or closure callbacks you've registered will still be called alongside the URL collection. See [URL normalization](../advanced-usage/using-a-custom-crawl-queue.md#url-normalization) for deduplication rules.

## Map without downloading every page

Enable sitemap discovery and mapping mode to fetch roots and sitemap documents, then report target URLs as `Discovered` events:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    Ok(())
}
```

Mapping proves discovery, not that a target is reachable or indexable. Without sitemap coverage, it cannot find links buried inside unfetched pages. Use a normal crawl for recursive link traversal.

The CLI equivalents are `rust-crawler map https://example.com` and `rust-crawler map https://example.com --full` for full traversal.

## Batch roots

Use `.seed_urls(["/about", "/contact"]).max_depth(0)` to fetch the primary seed and additional roots without following links. Relative roots resolve against the primary seed and still obey its scope. Use `.allow_external_links(true)` explicitly for roots on unrelated hosts.
