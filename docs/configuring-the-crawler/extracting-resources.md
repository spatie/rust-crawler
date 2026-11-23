---
title: Extracting resources
weight: 3
---

By default, the crawler only extracts links (`<a>` tags, `<area>` tags and some `<link>` tags) from each page, along with metadata. You can also instruct it to extract images, scripts, stylesheets, and Open Graph images. This is useful for broken asset checking, content auditing, or building a complete inventory of a site's resources.

## Extracting specific resource types

Use the `also_extract` method to extract additional resource types alongside links. In Rust, this is configured on `HtmlExtractor`, which you pass to the crawler using the `extractor` method:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor, ResourceType};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The available resource types are:

| Type | What it extracts |
| --- | --- |
| `ResourceType::Link` | `<a href>`, `<area href>`, next/previous links, hreflang links, and alternate HTML links; always enabled |
| `ResourceType::Image` | `<img src>` and `<img data-src>` (lazy loaded images) |
| `ResourceType::Script` | `<script src>` and `<link rel="modulepreload">` |
| `ResourceType::Stylesheet` | `<link rel="stylesheet">`, `<link type="text/css">`, `<link as="style">` |
| `ResourceType::OpenGraphImage` | Supported `og:image`, `og:image:url`, `og:image:secure_url`, `twitter:image`, and `twitter:image:src` meta properties or names |
| `ResourceType::Sitemap` | Child sitemap locations in supported XML sitemap indexes |

## Extracting all resource types

To extract everything at once, use `extract_all`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .extractor(HtmlExtractor::default().extract_all())
        .on_event(|event| {
            if let CrawlEvent::Page { page, .. } = event {
                // page.discovered.resource_type tells you what kind of resource this is
            }
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

This enables all optional HTML asset types. It does not discover every possible browser subresource, such as CSS imports or image `srcset` candidates.

Discovered assets enter the same frontier as pages. They share host scope, deduplication, robots checks and [crawl limits](setting-crawl-limits.md). Assets on a CDN may be outside the default same-host scope. Enabling asset discovery does not bypass [MIME filtering](handling-responses.md).

## Resource types in observers

When using observers, the resource type is available through the `CrawlEvent`. Successful pages expose `page.discovered.resource_type`, while failed events expose `url.resource_type`. It describes the URL's first discovery. `page.document.links` contains the resources extracted from that response. The store deduplicates by URL identity, so a URL found as multiple resource types is not fetched once per type. Rust observers are closures passed to `on_event` rather than subclasses.

```rust,no_run
use spatie_crawler::{CrawlEvent, ResourceType};

fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    Ok(())
}
```

HTTP failures such as broken-image 404s produce `Failed`, not `Page`. Their `response` retains the HTTP status and body; transport failures have no response.

## Base href support

When extracting resources (images, scripts, stylesheets, and Open Graph images), the crawler respects the `<base href>` tag in the HTML. If a page contains `<base href="https://example.com/assets/">`, relative resource URLs will be resolved against that base URL instead of the page URL.

Links (`<a>` tags) also respect `<base href>`. Without a valid base href, links and resources resolve against the page's final URL.

## Malformed URLs

When the crawler encounters a malformed URL in the HTML, it will report it through your `on_event` callback or event stream instead of silently ignoring it. The `CrawlEvent::MalformedUrl` event will contain the reason the URL could not be parsed.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::MalformedUrl { url, .. } = event {
                println!("Found malformed URL: {url}");
            }
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Malformed references are separate events, not failed network requests, and do not suppress the containing page. Non-HTTP references are not crawl targets.

The same references appear in `document.malformed_links`. Within a document, they deduplicate by raw URL and resource type, keeping the first link text. An anchor and image with the same invalid URL produce two records. Only enabled types are reported. Anchor text is whitespace-normalized and limited to 512 characters; resources have no link text.

Malformed references increment `Progress::malformed`, not network attempts or failed fetches, and are never enqueued. With robots handling enabled, document-level nofollow suppresses their events.

## Resource types in collected URLs

When collecting URLs from the event stream, each `CrawlUrl` includes the resource type. Rust does not have a `foundUrls()` method. You can collect the resource type, URL and HTTP status from successful and failed responses:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    Ok(())
}
```

Transport failures without an HTTP response have no status to collect. Skipped URLs are separate events too.

## Sitemaps

The default extractor also parses XML sitemap URL sets and indexes. Enable `discover_sitemaps(true)` to discover sitemap locations, or combine it with `map_only(true)` to list targets without fetching them. See [crawling sitemaps](../advanced-usage/extracting-custom-links.md#crawling-sitemaps) for examples.

Other response types produce an empty `Document` unless you configure an [additional parsing MIME type](handling-responses.md#allowed-mime-types) or a custom extractor. Text is decoded as UTF-8 with invalid sequences replaced, without charset detection.

## Metadata and Markdown

Metadata is extracted independently of Markdown selection. `page.document.metadata` includes optional title, description, language and canonical URL, plus an `open_graph` map with a vector of values for each property. Repeated Open Graph values are preserved. `document.title` and `document.description` also expose the title and description directly.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    Ok(())
}
```

Markdown appears in `page.document.markdown` only when enabled. `only_main_content(true)` removes common navigation and surrounding elements and prefers main/article containers, falling back to the body.

Include selectors choose Markdown roots. Exclude selectors remove matching elements. Repeated selectors form unions, and invalid selectors return configuration errors. These selectors affect Markdown only; they do not narrow link discovery or metadata. Links outside the selected content can still be crawled. See [robots handling](respecting-robots-txt.md) for link-level and document-level nofollow behavior.
