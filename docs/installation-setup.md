---
title: Installation & setup
weight: 2
---

Install [Rust](https://rustup.rs/). The minimum supported version is Rust 1.89. You also need a C compiler for bundled SQLite. PHP, Node and a system OpenSSL installation are not required; HTTP uses rustls.

## Use the library

Add the Git dependency and Tokio to your application's `Cargo.toml`:

```toml
[dependencies]
spatie-crawler = { git = "https://github.com/spatie/rust-crawler", branch = "main" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Cargo records the resolved Git revision in your lockfile. Commit that lockfile for an application. You can use `rev` instead of `branch` to pin a reviewed revision explicitly. These instructions do not assume a crates.io release.

For a local checkout, replace the Git dependency with a path dependency:

```toml
[dependencies]
spatie-crawler = { path = "../rust-crawler" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The Cargo package is `spatie-crawler`; Rust imports use `spatie_crawler`. The examples in these docs run on a Tokio runtime. Add dependencies such as `async-trait`, `url`, `reqwest` or `scraper` when an example imports them directly; Rust does not expose transitive dependencies as your application's dependencies.

## Install the CLI

From a checkout of this repository:

```sh
cargo build --locked
cargo install --locked --path .
rust-crawler crawl https://example.com --limit 20 --depth 2
```

Or run without installing:

```sh
cargo run --locked -- scrape https://example.com
cargo run --locked -- map https://example.com
```

`crawl` and `scrape` emit JSONL events. `map` prints discovered URLs without fetching target pages by default. Add `--full` to traverse linked pages too. Diagnostics go to stderr. Run each subcommand with `--help` for its options.

## Optional browser rendering

Install Chrome or Chromium separately and set `CHROME_PATH` if automatic discovery cannot find it. Chromium is not bundled. The [JavaScript rendering](advanced-usage/rendering-javascript.md) page covers browser configuration, Cloudflare and the trusted-network requirement.

## Network access

The built-in HTTP transport blocks private and loopback destinations by default. Local fixture servers require an explicit `HttpFetcher::builder().allow_private_networks(true)` opt-in, or `--allow-private` in the CLI. This still blocks certain reserved destinations. Do not expose the opt-in to untrusted input. See [configuring requests](configuring-the-crawler/configuring-requests.md).

Continue with [your first crawl](basic-usage/starting-your-first-crawl.md).
