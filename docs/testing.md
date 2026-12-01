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

CI runs stable Rust on Linux, macOS and Windows, plus MSRV and audit jobs on Linux. Linux also exercises native Chromium rendering. See [testing crawl logic](basic-usage/testing.md) for fake-fetcher examples.

## Throttle timing

Test custom throttles directly through `Throttle::wait` and `Throttle::observe`.
Tokio's `test-util` feature provides `#[tokio::test(start_paused = true)]` and
`tokio::time::advance` so a test can exercise pacing without real-time sleeps.
Use `tokio::time::Instant` when checking elapsed time on that clock.

`AdaptiveThrottle` preserves spacing from the last completed wait when a pending
wait is cancelled. Cancellation releases the pending slot; it must neither
reserve an extra interval nor reset the origin's pacing. The throttle tests cover
this with paused time, alongside the concurrent-origin and delayed-executor tests.

## Native Chromium integration

Tests use local fixture servers rather than public websites. The default suite needs no external service, browser or API key. To run the native browser integration test, install Chromium and run:

```sh
cargo test --locked --test rendering -- --ignored
```

Set `CHROME_PATH` if automatic discovery cannot find Chromium. Only in an already isolated container without sandbox support, set `RUST_CRAWLER_CHROME_NO_SANDBOX=1` for that test. Cloudflare behavior is checked against local mock endpoints, not a live account.
