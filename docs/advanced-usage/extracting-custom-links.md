---
title: Custom link extraction
weight: 2
---

You can customize how links are extracted from a page by creating a type that implements the `Extractor` trait. The `extract` method should return a `Document` containing discovered `ExtractedLink` objects. It receives the response text, final URL and content type.

To use your custom parser, pass it to the `extractor` method. Add `url = "2"` to your dependencies:

```rust,no_run
use spatie_crawler::{
    Crawler, Document, ExtractedLink, Extractor, ResourceType,
};
use url::Url;

struct MyUrlParser;

impl Extractor for MyUrlParser {
    fn extract(
        &self,
        _html: &str,
        _base_url: &Url,
        _content_type: &str,
    ) -> spatie_crawler::Result<Document> {
        // Parse the HTML and return the discovered URLs.
        Ok(Document {
            links: vec![ExtractedLink {
                url: Url::parse("https://example.com/page")
                    .expect("valid example URL"),
                link_text: Some("Example page".into()),
                resource_type: ResourceType::Link,
            }],
            ..Document::default()
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .extractor(MyUrlParser)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Each `ExtractedLink` has the following properties:

- `url`: the discovered URL.
- `link_text`: the text content of the link, if any.
- `resource_type`: `Link`, `Sitemap`, `Image`, `Script`, `Stylesheet` or `OpenGraphImage`.

Add invalid references to `Document::malformed_links` as `MalformedLink { url, error, resource_type, link_text }` rather than failing the whole page. The crawler adds parent URL and depth, then applies scope, limits, robots rules and deduplication before fetching discoveries.

By default, `HtmlExtractor` is used. It extracts URLs from `<a>` tags, `<link rel="next/prev">`, and `<link hreflang>` elements. When [resource extraction](../configuring-the-crawler/extracting-resources.md) is enabled, it also extracts images, scripts, stylesheets, and Open Graph images.

The crawler runs extraction on Tokio's blocking pool. A replacement extractor should set `may_index`, `may_follow` and `is_sitemap` for its supported formats. `Document::default()` permits indexing and following. If you need the built-in metadata and HTML robots parsing too, delegate to `HtmlExtractor` before adding your links. The crawler applies `X-Robots-Tag` headers afterward.

<a id="crawling-sitemaps"></a>

## Crawling sitemaps

There is a built-in option to parse sitemaps in addition to following links. It supports sitemap index files.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .discover_sitemaps(true)
        .build()?
        .crawl();

    while crawl.next().await.is_some() {}
    Ok(())
}
```

This reads `Sitemap` declarations from the seed origin's robots.txt and probes `/sitemap.xml`. To start from a known sitemap, use its URL as the seed. The default extractor parses XML sitemap responses without extra setup; custom extractors need to preserve XML support.

Sitemap locations use `ResourceType::Sitemap`; page locations use `Link`. Nesting sitemaps does not increase HTML link depth. Normal scope and crawl limits apply. A 404 for a sitemap probe is a skip.

## Mapping without fetching discovered pages

Combine sitemap discovery with `map_only(true)` to fetch roots and sitemap documents, then record their target URLs without fetching those targets.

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
            CrawlEvent::Finished { reason, error, .. } => {
                eprintln!("{reason:?}: {error:?}");
            }
            _ => {}
        }
    }
    Ok(())
}
```

Enable both settings: `map_only(true)` alone does not discover sitemaps. The primary seed and additional `seed_urls` are still fetched. Mapped targets count in `progress.mapped`, not successes, and remain terminal in the store. Use a fresh store for a later content crawl.

Mapping finds URLs without establishing reachability or indexability. It cannot find links inside pages it does not fetch. See [collecting URLs](../basic-usage/collecting-urls.md) for the CLI equivalents.
