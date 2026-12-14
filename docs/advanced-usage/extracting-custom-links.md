---
title: Custom link extraction
weight: 2
---

You can customize how links are extracted from a page by creating a type that implements the `Extractor` trait. The `extract` method should return a `Document` containing discovered `ExtractedLink` objects:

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

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .extractor(MyUrlParser)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Each `ExtractedLink` has the following properties:

- `url`: the discovered URL.
- `link_text`: the text content of the link, if any.
- `resource_type`: `Link`, `Sitemap`, `Image`, `Script`, `Stylesheet` or `OpenGraphImage`.

By default, `HtmlExtractor` is used. It extracts URLs from `<a>` tags, `<link rel="next/prev">`, and `<link hreflang>` elements. When [resource extraction](../configuring-the-crawler/extracting-resources.md) is enabled, it also extracts images, scripts, stylesheets, and Open Graph images.

Preserve robots flags and sitemap support when replacing the extractor.

`HtmlExtractor` reads a response as XML when its `Content-Type` is an XML type (`application/xml`, `text/xml` or another `+xml` type apart from XHTML), or when it has no `Content-Type` and starts with an XML declaration, also after a byte order mark or whitespace. As XML, only sitemap locations are extracted, so the text of CDATA sections is never taken for links.

<a id="crawling-sitemaps"></a>

## Crawling sitemaps

There is a built-in option to parse sitemaps in addition to following links. It supports sitemap index files.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .discover_sitemaps(true)
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

This reads robots.txt sitemap declarations and probes `/sitemap.xml`. You can also use a sitemap URL as the seed.

## Mapping without fetching discovered pages

See [collecting URLs](../basic-usage/collecting-urls.md) for the mapping example. Mapping does not check target reachability or indexability; use a fresh store for a later content crawl.
