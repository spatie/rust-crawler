---
title: Filtering URLs
weight: 5
---

By default, the crawler only crawls URLs on the same hostname. You can control which URLs are crawled using scope helpers or custom crawl policies.

## Scope helpers

Use `include_subdomains(true)` to crawl subdomains too, or `allow_external_links(true)` to permit unrelated hosts:

```rust,no_run
use spatie_crawler::Crawler;

fn with_subdomains() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .include_subdomains(true)
        .build()
}
```

### Matching www and non-www

By default, `example.com` and `www.example.com` are different hosts. Use `match_www(true)` to treat them as equivalent. This works in both directions.

### Combining match_www and include_subdomains

Both settings can be used together. With subdomain matching, `www.` is stripped from both hosts before the comparison, so `blog.example.com` matches a seed of `www.example.com`:

```rust,no_run
use spatie_crawler::Crawler;

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://www.example.com")?
        .match_www(true)
        .include_subdomains(true)
        .build()
}
```

Host scope does not restrict schemes or ports and does not disable private-network checks. See [network safety](../configuring-the-crawler/configuring-requests.md#network-safety) before widening access to sites that receive credentials.

## Inline filtering

For custom filtering logic, use `should_crawl` with a closure:

```rust,no_run
use spatie_crawler::Crawler;

fn configured() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .should_crawl(|url| !url.path().starts_with("/admin"))
        .build()
}
```

The closure runs alongside the built-in scope checks. It must be `Send + Sync + 'static`. Use `move` with owned configuration when it needs captured values.

## Custom crawl policies

For reusable filtering logic, create a type that implements `CrawlPolicy`. Add `url = "2"` to your dependencies for this example:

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

## Always crawl and never crawl

Sometimes you need to override your crawl policy for specific URL patterns. Use `exclude_glob` to block matches and `always_crawl_glob` to force them. `include`, `exclude` and `always_crawl` accept regular expressions instead. All patterns match the full URL string; invalid patterns make `build()` fail.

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
