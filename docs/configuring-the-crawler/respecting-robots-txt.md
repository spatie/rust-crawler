---
title: Respecting robots.txt
weight: 6
---

By default, the crawler will respect robots data from robots.txt files, meta tags, and response headers. Robots.txt matching uses the `texting_robots` crate and the configured user agent.

## Ignoring robots rules

You can disable robots enforcement using `respect_robots(false)`.

```rust,no_run
use spatie_crawler::Crawler;

fn robots_disabled() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .respect_robots(false)
        .build()
}
```

You can re-enable robots checking after disabling it using `respect_robots(true)`. Builder methods consume the builder, so retain the returned value when changing it later.

```rust,no_run
use spatie_crawler::Crawler;

fn robots_reenabled() -> spatie_crawler::Result<Crawler> {
    let builder = Crawler::builder("https://example.com")?.respect_robots(false);
    builder.respect_robots(true).build()
}
```

Disabling robots enforcement disables robots.txt access decisions and document-level noindex/nofollow enforcement. It does not automatically enable link-level `rel="nofollow"` extraction, which has a separate option. `discover_sitemaps(true)` can still fetch robots.txt for Sitemap declarations even when enforcement is disabled.

## Accepting nofollow links

By default, the crawler will reject all links containing `rel="nofollow"`. You can disable this check using `follow_nofollow(true)` on the extractor.

```rust,no_run
use spatie_crawler::{Crawler, HtmlExtractor};

fn include_nofollow_links() -> spatie_crawler::Result<Crawler> {
    let extractor = HtmlExtractor::default().follow_nofollow(true);
    Crawler::builder("https://example.com")?
        .extractor(extractor)
        .build()
}
```

You can re-enable nofollow rejection using `follow_nofollow(false)`. This only affects link-level extraction. With robots enabled, a page's meta robots or `X-Robots-Tag` nofollow directive still prevents scheduling its discoveries, even when `follow_nofollow(true)` is set.

## Custom user agent

The [user agent](configuring-requests.md#user-agent) is also used when checking robots.txt rules. When you set a custom user agent, rules specific to that agent will be respected. For example, if robots.txt contains:

```txt
User-agent: my-agent
Disallow: /
```

The crawler using `my-agent` will not crawl any pages on the site.

```rust,no_run
use spatie_crawler::Crawler;

fn named_robot() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .user_agent("my-agent")
        .build()
}
```

## Fetching robots.txt

Robots.txt is loaded separately and cached per scheduled origin for the execution. Its request uses the configured transport, headers, timeout and body-size cap, but not crawler request hooks or the page retry loop. Transport middleware does wrap it. Robots fetches do not emit page events or count toward page attempts. Path include/exclude filters do not prevent fetching the origin's robots file.

A robots.txt response with status 401, 403 or 5xx, or a network/body-size/deadline error, denies access. Other HTTP 4xx responses impose no rules. Matching `Crawl-delay` can increase [per-origin pacing](crawl-behavior.md#request-delay), up to one day.

Robots checks do not cover intermediate page redirect hops. See [network safety](configuring-requests.md#network-safety) for redirect checks and credential handling.

`always_crawl` and `always_crawl_glob` bypass robots.txt checks for matching URLs as well as normal host and include/exclude policy. They do not disable document-level noindex/nofollow enforcement, depth, timeout, body-size or network safeguards. Use these overrides only deliberately.

## Document indexing and following

Document flags appear as `page.document.may_index` and `page.document.may_follow` before enforcement. Meta robots and repeated `X-Robots-Tag` headers can set noindex/nofollow; `none` sets both.

With robots enabled, noindex produces a `Skipped` event with reason `"noindex"` instead of a `Page` event. The page was fetched and counts toward its page budget. Unless it also forbids following, it can still contribute links. Document-level nofollow prevents discovery scheduling; it does not make the page itself a failed request. A robots.txt refusal produces `Skipped` with reason `"robots.txt"` before a page fetch and does not consume a page attempt.

See [extracting resources](extracting-resources.md) for the distinction between extraction and scheduling.
