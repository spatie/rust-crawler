---
title: Collecting URLs
weight: 4
---

Consume `Page` events to collect URLs that were fetched successfully. There is no separate blocking `foundUrls()` method.

```rust,no_run
use spatie_crawler::{CrawlEvent, CrawlUrl, Crawler};

async fn collect_urls() -> Result<Vec<CrawlUrl>, Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_depth(3)
        .max_pages(1000)
        .build()?
        .crawl();
    let mut urls = Vec::new();
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => urls.push(page.discovered),
            CrawlEvent::Failed { url, error, .. } => eprintln!("{}: {error}", url.url),
            CrawlEvent::Finished { error: Some(error), .. } => return Err(error.into()),
            _ => {}
        }
    }
    Ok(urls)
}
```

This retains URL metadata, not page bodies. Each `CrawlUrl` contains `url`, `found_on`, `link_text`, `depth` and `resource_type`. To retain status codes or redirect destinations, collect those fields from the page as well. Handle `Failed` separately if you need an inventory including broken URLs.

Deduplication uses the URL without its fragment. Query ordering and trailing slashes remain significant. The first discovery determines provenance and resource type; concurrency means it need not be the shortest path to a page.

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
            CrawlEvent::Failed { url, error, .. } => eprintln!("{}: {error}", url.url),
            CrawlEvent::Finished { error: Some(error), .. } => return Err(error.into()),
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

For images and other asset types, see [extracting resources](../configuring-the-crawler/extracting-resources.md).
