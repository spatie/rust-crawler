---
title: Respecting robots.txt
weight: 6
---

The crawler respects robots.txt, HTML meta robots and `X-Robots-Tag` response headers by default. Robots.txt matching uses the `texting_robots` Rust dependency and the configured user agent, `SpatieCrawler/0.1` by default.

## Enabling and disabling robots rules

Use the boolean `respect_robots` builder method. These methods consume the builder, so retain the returned value when changing it later.

```rust,no_run
use spatie_crawler::Crawler;

fn robots_disabled() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .respect_robots(false)
        .build()
}

fn robots_reenabled() -> spatie_crawler::Result<Crawler> {
    let builder = Crawler::builder("https://example.com")?.respect_robots(false);
    builder.respect_robots(true).build()
}
```

Disabling robots enforcement disables robots.txt access decisions and document-level noindex/nofollow enforcement. It does not automatically enable link-level `rel="nofollow"` extraction, which has a separate option. `discover_sitemaps(true)` can still fetch robots.txt for Sitemap declarations even when enforcement is disabled.

## Fetching robots.txt

Robots.txt is loaded separately and cached per scheduled origin for the execution. Its request uses the configured transport, headers, timeout and body-size cap, but not crawler request hooks or the page retry loop. Transport middleware does wrap it. Robots fetches do not emit page events or count toward page attempts. Path include/exclude filters do not prevent fetching the origin's robots file; robots redirects must stay within that origin.

A robots.txt response with status 401, 403 or 5xx, or a network/body-size/deadline error, denies access. Other HTTP 4xx responses impose no rules. Matching `Crawl-delay` can increase [per-origin pacing](crawl-behavior.md), up to the implementation's one-day clamp.

Robots access decisions and pacing apply to scheduled URLs, not intermediate HTTP redirect hops. A redirect target still has to pass the built-in transport's network and crawl-policy checks, but following a redirect does not first fetch that target origin's robots.txt or wait for its pacing lane. Do not treat robots support as enforcement on every network hop.

`always_crawl` and `always_crawl_glob` bypass robots.txt checks for matching URLs as well as normal host and include/exclude policy. They do not disable document-level noindex/nofollow enforcement, depth, timeout, body-size or network safeguards. Use these overrides only deliberately.

## Accepting nofollow links

The default `HtmlExtractor` excludes links with `rel="nofollow"`. Configure the extractor, not the crawler, to include them.

```rust,no_run
use spatie_crawler::{Crawler, HtmlExtractor};

fn include_nofollow_links() -> spatie_crawler::Result<Crawler> {
    let extractor = HtmlExtractor::default().follow_nofollow(true);
    Crawler::builder("https://example.com")?
        .extractor(extractor)
        .build()
}
```

Use `.follow_nofollow(false)` to restore rejection. This only affects link-level extraction. With robots enabled, a page's meta robots or `X-Robots-Tag` nofollow directive still prevents scheduling its discoveries, even when `follow_nofollow(true)` is set.

## Document indexing and following

Document flags appear as `page.document.may_index` and `page.document.may_follow` before enforcement. Meta robots and repeated `X-Robots-Tag` headers can set noindex/nofollow; `none` sets both.

With robots enabled, noindex produces a `Skipped` event with reason `"noindex"` instead of a `Page` event. The page was fetched and counts toward its page budget. Unless it also forbids following, it can still contribute links. Document-level nofollow prevents discovery scheduling; it does not make the page itself a failed request. A robots.txt refusal produces `Skipped` with reason `"robots.txt"` before a page fetch and does not consume a page attempt.

## Custom user agent

Use `user_agent` to keep the HTTP header and robots matching identity consistent.

```rust,no_run
use spatie_crawler::Crawler;

fn named_robot() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .user_agent("DocumentationBot/1.0")
        .build()
}
```

See [configuring requests](configuring-requests.md) for authentication, headers and transport configuration, and [extracting resources](extracting-resources.md) for the distinction between extraction and scheduling.
