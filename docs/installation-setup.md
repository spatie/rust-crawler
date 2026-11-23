---
title: Installation & setup
weight: 2
---

This package can be installed via Cargo:

## Use the library

Add the package and Tokio to your application's `Cargo.toml`:

```toml
[dependencies]
spatie-crawler = "0.2.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

You'll need [Rust](https://rustup.rs/) 1.89 or later and a C compiler for bundled SQLite. No additional setup is needed. The crawler works out of the box.

Examples hide their Tokio `main` wrapper and event-draining setup. Imports remain visible; [setup and dependency details](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#installation-and-examples) are in the reference.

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

## Optional browser rendering

If you want to crawl JavaScript rendered pages, you'll need a JavaScript renderer. The crawler ships with two built-in renderers: `NativeBrowserRenderer` and `CloudflareRenderer`. You can also create your own by implementing `Renderer`. See [JavaScript rendering](advanced-usage/rendering-javascript.md) for details.

## Network access

The built-in HTTP transport blocks private and loopback destinations by default. Read [network safety](configuring-the-crawler/configuring-requests.md#network-safety) before enabling internal access.
