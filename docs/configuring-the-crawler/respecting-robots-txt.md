---
title: Respecting robots.txt
weight: 6
---

By default, the crawler will respect robots data from `robots.txt` files, meta tags, and response headers. More information on the spec can be found at [robotstxt.org](http://www.robotstxt.org/).

Parsing robots data is done by the `texting_robots` crate.

## Ignoring robots rules

You can disable robots.txt and document-level robots checks using `respect_robots(false)`.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .respect_robots(false)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

You can re-enable robots checking after disabling it using the `respect_robots` method, passing `true`.

```rust,no_run
use spatie_crawler::Crawler;

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let crawler =
    Crawler::builder("https://example.com")?.respect_robots(false);

// later...
let crawler = crawler.respect_robots(true);
# Ok(())
# }
```

Link-level nofollow is separate. Sitemap discovery can still fetch robots.txt.

## Accepting nofollow links

By default, the crawler will reject all links containing `rel="nofollow"`. You can disable this check using the `follow_nofollow` method on the extractor, passing `true`.

```rust,no_run
use spatie_crawler::{Crawler, HtmlExtractor};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let extractor = HtmlExtractor::default().follow_nofollow(true);
let mut crawl = Crawler::builder("https://example.com")?
    .extractor(extractor)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

You can re-enable nofollow rejection using the `follow_nofollow` method, passing `false`. Document-level nofollow still prevents scheduling discoveries when robots enforcement is enabled.

```rust,no_run
use spatie_crawler::HtmlExtractor;

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let extractor = HtmlExtractor::default().follow_nofollow(true);

// later...
let extractor = extractor.follow_nofollow(false);
# Ok(())
# }
```

## Custom user agent

The [user agent](/docs/rust-crawler/v1/configuring-the-crawler/configuring-requests#user-agent) is also used when checking robots.txt rules. When you set a custom user agent, robots.txt rules specific to that agent will be respected. For example, if your robots.txt contains:

```txt
User-agent: my-agent
Disallow: /
```

The crawler (when using `my-agent` as user agent) will not crawl any pages on the site.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .user_agent("my-agent")
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Fetching robots.txt

Robots fetch errors and HTTP 401, 403 or 5xx deny access. Other 4xx responses impose no rules. Robots checks do not cover intermediate page redirect hops.

## Document indexing and following

With robots enabled, noindex produces `Skipped`, not `Page`, but can still contribute links unless following is forbidden.

See [Rust robots behavior](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#respecting-robots-txt) for fetching, crawl delay, events and policy overrides.
