---
title: Custom link extraction
weight: 2
---

Implement `Extractor` to change discovery or document extraction. Its synchronous `extract` method receives the decoded response body, the final response URL, and the content type. The crawler runs extraction on Tokio's blocking pool.

## Custom extraction

This extractor keeps the default HTML/XML behavior and adds a known related URL to HTML pages. Add `url = "2"` to your dependencies to name the `Url` type in an implementation.

```rust,no_run
use spatie_crawler::{
    Crawler, Document, ExtractedLink, Extractor, HtmlExtractor, ResourceType,
};
use url::Url;

struct RelatedLinks {
    html: HtmlExtractor,
}

impl Extractor for RelatedLinks {
    fn extract(
        &self,
        body: &str,
        base_url: &Url,
        content_type: &str,
    ) -> spatie_crawler::Result<Document> {
        let mut document = self.html.extract(body, base_url, content_type)?;
        let mime = content_type.split(';').next().unwrap_or("").trim();
        if mime.eq_ignore_ascii_case("text/html") {
            let mut related = base_url.clone();
            related.set_path("/related");
            related.set_query(None);
            related.set_fragment(None);
            document.links.push(ExtractedLink {
                url: related,
                link_text: Some("Related pages".into()),
                resource_type: ResourceType::Link,
            });
        }
        Ok(document)
    }
}

fn custom_crawler() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .extractor(RelatedLinks {
            html: HtmlExtractor::default().markdown(true),
        })
        .build()
}
```

An `ExtractedLink` contains a parsed `url`, optional `link_text`, and `resource_type`. Types are `Link`, `Sitemap`, `Image`, `Script`, `Stylesheet`, and `OpenGraphImage`. The crawler adds parent URL and depth when scheduling discoveries, then applies scope, depth, robots policy, and store deduplication. Returning a link does not guarantee it will be fetched.

For malformed references, add a `MalformedLink { url, error, resource_type, link_text }` to `Document::malformed_links` instead of failing the whole page. `Document::default()` permits indexing and following. A replacement extractor must set `may_index`, `may_follow`, and `is_sitemap` correctly for the formats it supports. Delegating to `HtmlExtractor` preserves its metadata and HTML robots handling. Header-level `X-Robots-Tag` rules are applied by the crawler after extraction.

The default extractor follows page links, including supported next/previous and alternate links. Resource extraction is opt-in through `HtmlExtractor::also_extract` or `extract_all`. Markdown selectors affect Markdown only, not discovery. See [extracting resources](../configuring-the-crawler/extracting-resources.md).

## Crawling sitemaps

`HtmlExtractor` parses XML sitemap URL sets and sitemap indexes when the response has an XML content type. Index entries become `ResourceType::Sitemap`; URL-set entries become `ResourceType::Link`. Sitemap nesting does not increase HTML link depth. To start from a known sitemap, use its URL as the seed.

To discover sitemap locations as well as ordinary links, enable `discover_sitemaps(true)`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .discover_sitemaps(true)
        .max_pages(100)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => println!("{}", page.url),
            CrawlEvent::Finished { reason, error, .. } => {
                eprintln!("{reason:?}: {error:?}");
            }
            _ => {}
        }
    }
    Ok(())
}
```

Discovery reads `Sitemap` declarations from the seed origin's robots.txt and probes `/sitemap.xml`. These URLs and nested indexes use the regular scope, limits, and deduplication. A 404 for a sitemap discovery is a skip. Sitemap fetching requires no separate parser registration, but a custom extractor must preserve XML support if you need it.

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

The library requires both settings explicitly; `map_only(true)` alone does not turn on sitemap discovery. Independent roots added with `seed_urls` are fetched too. `Discovered` means a URL was mapped, not that it is reachable or indexable. Mapping cannot find links inside pages it does not fetch. Robots refusals still produce skips, and mapped targets count in `progress.mapped`, not in fetched-page successes.

Mapped URLs are terminal in the store. Use a fresh store for a later content crawl rather than expecting a checkpoint from mapping to refetch mapped targets. See [crawling across requests](crawling-across-requests.md).
