---
title: Filtering URLs
weight: 5
---

By default, the crawler only schedules URLs on the seed's exact hostname. Unlike the PHP crawler, external access is opt-in. Host scope does not restrict the scheme or port, so it is not an origin boundary.

## Scope helpers

```rust,no_run
use spatie_crawler::Crawler;

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://www.example.com")?
        .match_www(true)
        .include_subdomains(true)
        .build()
}
```

`match_www(true)` treats `example.com` and `www.example.com` as equivalent. `include_subdomains(true)` includes subdomains; the subdomain comparison strips a leading `www.` from both hosts. The two settings compose. To permit unrelated hosts, use `allow_external_links(true)`.

These settings never disable the HTTP transport's private-network checks.

## Inline filtering

```rust,no_run
use spatie_crawler::Crawler;

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .should_crawl(|url| !url.path().starts_with("/admin"))
        .build()
}
```

The closure runs alongside the built-in scope checks. It must be `Send + Sync + 'static`. Use `move` with owned configuration when it needs captured values.

## Reusable policies

Implement `CrawlPolicy` for filtering shared across crawls. Add `url = "2"` to your application's dependencies for this example.

```rust,no_run
use spatie_crawler::{CrawlPolicy, Crawler};
use url::Url;

struct PublicPages;

impl CrawlPolicy for PublicPages {
    fn should_crawl(&self, url: &Url) -> bool {
        !url.path().starts_with("/private") && url.query().is_none()
    }
}

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .crawl_policy(PublicPages)
        .build()
}
```

Policies are synchronous. Do not block on network or database calls inside them. Scope and custom policy are checked before enqueueing and again for resumed work. The built-in HTTP transport also checks redirect destinations against crawl policy.

## Regular expressions and globs

`include`, `exclude` and `always_crawl` accept regular expressions against the full URL string. Their `_glob` counterparts accept glob patterns. Invalid patterns make `build()` fail.

```rust,no_run
use spatie_crawler::Crawler;

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com/docs")?
        .include(r"/docs(?:/|$)")
        .exclude_glob("*/archive/*")
        .always_crawl_glob("https://cdn.example.com/*")
        .build()
}
```

When includes exist, a URL must match at least one. Exclusions win over includes, and the custom policy must agree too. `always_crawl` matches override all of these, host scope and robots.txt checks. An always-match wins even if an exclude matches the same URL.

Use that override carefully. It does not bypass depth, body-size, timeout or network limits, and is not a switch to ignore document-level robots directives. See [respecting robots.txt](../configuring-the-crawler/respecting-robots-txt.md).
