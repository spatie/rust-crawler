---
title: Installation & setup
weight: 2
---

This package can be installed via Cargo. You'll need [Rust](https://rustup.rs/) 1.89 or later and a C compiler for bundled SQLite. PHP, Node and a system OpenSSL installation are not required.

## Use the library

Add the package and Tokio to your application's `Cargo.toml`:

```toml
[dependencies]
spatie-crawler = "0.2.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The Cargo package is `spatie-crawler`; Rust imports use `spatie_crawler`. No additional setup is needed. Examples that use `async-trait`, `url`, `reqwest` or `scraper` directly mention the extra dependency you'll need.

## Install the CLI

You can also install the command-line tool:

```sh
cargo install spatie-crawler --version 0.2.1 --locked
rust-crawler crawl https://example.com --limit 20 --depth 2
```

Use `scrape` to extract content, or `map` to list URLs:

```sh
rust-crawler scrape https://example.com
rust-crawler map https://example.com
```

`crawl` and `scrape` emit JSONL events. `map` prints discovered URLs without fetching target pages by default. Add `--full` to traverse linked pages too. Diagnostics go to stderr. Run each subcommand with `--help` for its options.

## Optional browser rendering

If you want to crawl JavaScript rendered pages, you'll need a JavaScript renderer. The crawler ships with two built-in renderers: `NativeBrowserRenderer` and `CloudflareRenderer`. You can also create your own by implementing `Renderer`. See [JavaScript rendering](advanced-usage/rendering-javascript.md) for details.

## Network access

The built-in HTTP transport blocks private and loopback destinations by default. For a trusted local server, use `HttpFetcher::builder().allow_private_networks(true)` or `--allow-private` in the CLI. Read [network safety](configuring-the-crawler/configuring-requests.md#network-safety) before enabling this in an application.

Continue with [your first crawl](basic-usage/starting-your-first-crawl.md).
