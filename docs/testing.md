---
title: Development checks
weight: 12
---

Run these checks from the package directory:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
cargo test --locked --doc --all-features
cargo doc --locked --no-deps --all-features
cargo package --locked
```

Set `RUSTFLAGS` and `RUSTDOCFLAGS` to `-D warnings` to match CI. Check the minimum supported Rust version with `cargo +1.89.0 test --locked --all-targets --all-features` and `cargo +1.89.0 test --locked --doc --all-features`. Install it with `rustup toolchain install 1.89.0 --profile minimal` first.

Install `cargo-audit` with `cargo install cargo-audit --locked`, then run `cargo audit` to check dependencies against the RustSec advisory database.

CI runs stable Rust on Linux, macOS and Windows, plus MSRV and audit jobs on Linux. Linux also exercises native Chromium rendering. See the [README testing section](https://github.com/spatie/rust-crawler#testing) for the browser test requirements and [testing crawl logic](basic-usage/testing.md) for fake-fetcher examples.
