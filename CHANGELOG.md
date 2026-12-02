# Changelog

All notable changes to `spatie-crawler` will be documented in this file.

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
