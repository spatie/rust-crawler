# Changelog

All notable changes to `spatie-crawler` will be documented in this file.

## 0.3.3 - 2026-12-27

- Keep transfer-rate calculation compatible with Rust 1.101's Clippy checks.
- Refresh compatible dependencies without changing the crawler API.

## 0.3.2 - 2026-12-16

- Update reqwest to 0.13 and htmd to 0.8. HTTPS certificate verification now uses the platform trust store through reqwest's Rustls backend.
- Re-exported HTTP header types remain compatible; Markdown conversion uses htmd's updated parser.

## 0.3.1 - 2026-12-16

- Update base64 to 0.23 and rusqlite to 0.44, including bundled SQLite 3.55.0.
- Preserve Basic authentication, binary response serialization and durable checkpoint behavior with the updated dependencies.

## 0.3.0 - 2026-12-14

- Only fetch robots.txt for sitemap discovery when the seed is in crawl scope.
- Refuse URLs longer than 8192 bytes, including seeds and redirect targets, so retained URL identities stay bounded.
- Stop queueing discoveries once attempted plus queued URLs reach `max_pages_total`; an exhausted total budget now finishes with `PageLimit`.
- Check scope patterns, policies and robots.txt rules against URLs with percent-encoded unreserved characters decoded.
- Only send configured headers (other than `User-Agent`), Basic authentication and default query parameters to the crawled site, checked on every redirect hop, and never over `http` on an `https` crawl. Add `CrawlerBuilder::send_credentials_to_hosts` for extra hosts. `HttpFetcherBuilder::cookie` marks cookies for `https` URLs `Secure`. **Breaking:** `FetchRequest` has a new public `credential_policy` field.
- Limit the cookies that responses can store: 50 per domain, 3,000 in total, 50 per response and 4,096 bytes per cookie.
- Refuse response cookies set for a public suffix such as `Domain=com` or `Domain=co.uk`.
- Parse responses without a `Content-Type` that start with an XML declaration as XML, so CDATA text never becomes links.
- Extract at most 8 MiB of resolved URLs per document, so a long `<base href>` cannot multiply into unbounded memory.
- Exclude the text of nested links from a link's text, so deeply nested links no longer take quadratic time.
- Deduplicate malformed links with a set instead of a linear scan, so pages full of malformed links no longer take quadratic time.
- Never render 3xx responses, since a browser would follow the redirect outside crawl policy.
- With a depth limit, start deeper jobs only after every shallower job completes, so concurrent crawls record each page's shortest depth.

## 0.2.6 - 2026-12-14

- Update htmd to 0.7, html5ever to 0.40.1 and lol_html to 3.0.3.
- Migrate streaming extraction to lol_html's settings builder without changing handler order or DOM fallback behavior.
- Add regression coverage for entity decoding, empty attributes, Unicode HTML serialization and Markdown table and code-block formatting.

## 0.2.3 - 2026-12-02

- Update htmd to 0.6, rusqlite to 0.43, scraper to 0.29, quick-xml to 0.42 and tokio-tungstenite to 0.30.
- Adapt sitemap extraction to quick-xml's updated string APIs.
- Return `Cow<'_, str>` from `FetchResponse::text` to borrow valid UTF-8 instead of allocating a `String`. Use `.into_owned()` when an owned string is needed.
- Make the internal header serialization module private and warn when configured crawlers, builders or crawl streams are unused.
- Update the README and cover throttle cancellation with paused-time tests.

## 0.2.2 - 2026-11-24

- Align repository structure and contributor tooling with Spatie's Rust package skeleton.
- Focus the guides on crawl behavior, checkpoint recovery and safety. No API changes.

## 0.2.1

See the [release history](https://github.com/spatie/rust-crawler/releases) for the existing published releases.
