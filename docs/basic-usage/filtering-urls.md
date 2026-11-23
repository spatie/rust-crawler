---
title: Filtering URLs
weight: 5
---

By default, the crawler only crawls URLs on the same hostname. You can control which URLs are crawled using scope helpers or custom crawl policies.

## Scope helpers

The simplest way to filter URLs is with the built-in scope helpers. Same-host crawling is the default:

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Only crawl URLs on the same host.
    let mut crawl = Crawler::builder("https://example.com")?.build()?.crawl();
    while crawl.next().await.is_some() {}

    // Crawl URLs on the same host and its subdomains.
    let mut crawl = Crawler::builder("https://example.com")?
        .include_subdomains(true)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Use `allow_external_links(true)` to permit unrelated hosts.

### Matching www and non-www

By default, the crawler treats `example.com` and `www.example.com` as different hosts. If you want them to be treated as equivalent, chain the `match_www(true)` method:

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .match_www(true)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

This will crawl links on both `example.com` and `www.example.com`. It works in both directions: starting from `www.example.com` will also include `example.com` links.

### Combining match_www and include_subdomains

Both `match_www()` and `include_subdomains()` can be used together. When `include_subdomains(true)` is enabled, www is stripped from both hosts before the subdomain check. This means `blog.example.com` will match a base URL of `www.example.com`.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://www.example.com")?
        .match_www(true)
        .include_subdomains(true)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

This will crawl `www.example.com`, `example.com`, `blog.example.com`, `cdn.example.com`, and any other subdomain of `example.com`.

Host scope does not restrict schemes or ports and does not disable private-network checks. See [network safety](../configuring-the-crawler/configuring-requests.md#network-safety) before widening access to sites that receive credentials.

## Inline filtering

For custom filtering logic, use the `should_crawl` method with a closure:

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .should_crawl(|url| !url.as_str().contains("/admin"))
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The closure runs alongside the built-in scope checks. It must be `Send + Sync + 'static`. Use `move` with owned configuration when it needs captured values.

## Custom crawl policies

For reusable filtering logic, create a type that implements `spatie_crawler::CrawlPolicy`. Add `url = "2"` to your dependencies for this example:

```rust,no_run
use spatie_crawler::{CrawlPolicy, Crawler};
use url::Url;

struct MyCustomProfile;

impl CrawlPolicy for MyCustomProfile {
    fn should_crawl(&self, url: &Url) -> bool {
        url.host_str() == Some("example.com")
            && !url.as_str().contains("/private")
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .crawl_policy(MyCustomProfile)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Policies are synchronous. Do not block on network or database calls inside them. Scope and custom policy are checked before enqueueing and again for resumed work. The built-in HTTP transport also checks redirect destinations against crawl policy.

## Always crawl and never crawl

Sometimes you need to override your crawl profile for specific URL patterns. The `always_crawl_glob` and `exclude_glob` methods accept patterns using glob syntax that take priority over your crawl policy.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .always_crawl_glob("https://cdn.example.com/*")
        .exclude_glob("*/admin/*")
        .exclude_glob("*/tmp/*")
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

`always_crawl_glob` patterns bypass both the crawl policy and `robots.txt` rules. This is useful for checking external assets (like CDN resources) while keeping the crawl scoped to your own site.

`exclude_glob` patterns block matching URLs from being added to the crawl queue, regardless of what the crawl policy returns. When a URL matches both an `always_crawl_glob` and an `exclude_glob` pattern, `always_crawl_glob` wins.

`include`, `exclude` and `always_crawl` accept regular expressions instead. All patterns match the full URL string; invalid patterns make `build()` fail. When includes exist, a URL must match at least one. Exclusions win over includes, and the custom policy must agree too, unless an always-crawl rule matches.

Use that override carefully. It does not bypass depth, body-size, timeout or network limits, and is not a switch to ignore document-level robots directives. See [respecting robots.txt](../configuring-the-crawler/respecting-robots-txt.md).
