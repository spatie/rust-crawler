---
title: Extracting resources
weight: 3
---

By default, the crawler only extracts links (`<a>` tags, `<area>` tags and some `<link>` tags) from each page, along with metadata. You can also instruct it to extract images, scripts, stylesheets, and Open Graph images. This is useful for broken asset checking, content auditing, or building a complete inventory of a site's resources.

## Extracting specific resource types

Use the `also_extract` method to extract additional resource types alongside links:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor, ResourceType};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let extractor = HtmlExtractor::default()
    .also_extract(ResourceType::Image)
    .also_extract(ResourceType::Stylesheet);

let mut crawl = Crawler::builder("https://example.com")?
    .extractor(extractor)
    .on_event(|event| {
        if let CrawlEvent::Page { page, .. } = event {
            println!("{:?}: {}", page.discovered.resource_type, page.url);
        }
    })
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The available resource types are:

| Type | What it extracts |
| --- | --- |
| `ResourceType::Link` | `<a>` tags, `<area>` tags, next/previous, hreflang and alternate HTML links (always included) |
| `ResourceType::Image` | `<img src>` and `<img data-src>` (lazy loaded images) |
| `ResourceType::Script` | `<script src>` and `<link rel="modulepreload">` |
| `ResourceType::Stylesheet` | `<link rel="stylesheet">`, `<link type="text/css">`, `<link as="style">` |
| `ResourceType::OpenGraphImage` | Open Graph and Twitter image metadata |
| `ResourceType::Sitemap` | Child sitemap locations |

## Extracting all resource types

To extract everything at once, use `extract_all`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .extractor(HtmlExtractor::default().extract_all())
    .on_event(|event| {
        if let CrawlEvent::Page { page, .. } = event {
            // page.discovered.resource_type tells you what kind of resource this is
        }
    })
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

This enables optional HTML assets, not every browser subresource. Scope, robots checks, [limits](setting-crawl-limits.md) and [MIME filtering](handling-responses.md) still apply.

## Resource types in observers

When using observers, the resource type is available through the `CrawlEvent`:

```rust,no_run
use spatie_crawler::{CrawlEvent, ResourceType};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let asset_checker = |event: &CrawlEvent| {
    if let CrawlEvent::Failed {
        url,
        response: Some(response),
        ..
    } = event
    {
        if url.resource_type == ResourceType::Image
            && response.status == 404
        {
            println!(
                "Broken image: {} (found on {})",
                url.url,
                url.found_on.as_ref().map_or("", |url| url.as_str())
            );
        }
    }
};
# Ok(())
# }
```

HTTP errors produce `Failed`, not `Page`. Transport failures have no response.

## Base href support

When extracting resources (images, scripts, stylesheets, and Open Graph images), the crawler respects the `<base href>` tag in the HTML. If a page contains `<base href="https://example.com/assets/">`, relative resource URLs will be resolved against that base URL instead of the page URL.

Links (`<a>` tags) also respect `<base href>`.

## Malformed URLs

When the crawler encounters a malformed URL in the HTML, it will report it through your `on_event` callback or observer instead of silently ignoring it. The `MalformedUrl` event will contain the reason the URL could not be parsed.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .on_event(|event| {
        if let CrawlEvent::MalformedUrl { url, .. } = event {
            println!("Found malformed URL: {url}");
        }
    })
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Resource types in collected URLs

When collecting URLs from the event stream, each `CrawlUrl` includes the resource type:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .extractor(HtmlExtractor::default().extract_all())
    .build()?
    .crawl();
let mut urls = Vec::new();
while let Some(event) = crawl.next().await {
    match event {
        CrawlEvent::Page { page, .. } => {
            urls.push((
                page.discovered.resource_type,
                page.url,
                page.status,
            ));
        }
        CrawlEvent::Failed {
            url,
            response: Some(response),
            ..
        } => {
            urls.push((url.resource_type, url.url, response.status));
        }
        _ => {}
    }
}

for (resource_type, url, status) in urls {
    println!("{resource_type:?}: {url} ({status})");
}
# Ok(())
# }
```

## Sitemaps

See [crawling sitemaps](../advanced-usage/extracting-custom-links.md#crawling-sitemaps).

## Metadata and Markdown

Metadata is available in `page.document.metadata`. Enable Markdown as follows:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let extractor = HtmlExtractor::default()
    .markdown(true)
    .only_main_content(true)
    .include_selector("main, article")?
    .exclude_selector(".advertisement")?;

let mut crawl = Crawler::builder("https://example.com")?
    .extractor(extractor)
    .build()?
    .crawl();
while let Some(event) = crawl.next().await {
    if let CrawlEvent::Page { page, .. } = event {
        println!("Title: {:?}", page.document.metadata.title);
        println!("Canonical: {:?}", page.document.metadata.canonical);
        if let Some(markdown) = &page.document.markdown {
            println!("{markdown}");
        }
    }
}
# Ok(())
# }
```

Markdown selectors do not restrict link discovery or metadata.

See [Rust extraction details](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#extracting-resources) for resource variants, metadata and Markdown options.
