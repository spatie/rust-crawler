---
title: Concurrency & throttling
weight: 1
---

## Concurrency

To improve the speed of the crawl, the package concurrently crawls 10 URLs by default. You can change this number using the `concurrency` method.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .concurrency(1) // crawl URLs one by one
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Concurrency must be positive. Keep observers nonblocking; concurrency is not a memory limit.

<a id="request-delay"></a>

## Request delay

By default, there is no delay between requests. In some cases you might get rate limited when crawling too aggressively. You can add a pause between every request start on the same origin using the `delay` method. The value is expressed as a `Duration`.

```rust,no_run
use spatie_crawler::Crawler;
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .delay(Duration::from_millis(150)) // wait 150ms between request starts
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Pacing is per scheme/hostname/port, including retries but not robots fetches or redirect hops.

## Throttling

For more control over request pacing, you can use a throttle. Implement `Throttle` to add pacing alongside `delay` and robots `Crawl-delay`.

### Fixed delay

Use `delay` for fixed pacing; there is no `FixedDelayThrottle`.

### Adaptive throttle

The `AdaptiveThrottle` adjusts the delay based on how fast the server responds. When the server is slow, the crawler backs off. When it speeds up, the delay decreases. You can configure minimum and maximum bounds.

```rust,no_run
use spatie_crawler::{AdaptiveThrottle, Crawler};
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .throttle(AdaptiveThrottle::new(
        Duration::from_millis(50),
        Duration::from_millis(5000),
    )?)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The delay is calculated as an exponential moving average: `(current delay + latency) / 2`, clamped to the configured bounds. HTTP 429 and 5xx double it instead. Defaults are 50 ms to 5 seconds.

### Custom throttle

You can create your own throttle by implementing the `Throttle` trait. Add `async-trait = "0.1"` and `url = "2"`. Never block in `wait`.

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::Throttle;
use std::time::Duration;
use url::Url;

struct MyThrottle;

#[async_trait]
impl Throttle for MyThrottle {
    async fn wait(&self, _url: &Url) {
        // Called before each request attempt. Pause asynchronously here.
    }

    fn observe(&self, _url: &Url, _status: Option<u16>, _elapsed: Duration) {
        // Called with the fetch time of each response or failed attempt.
    }
}

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# Ok(())
# }
```

## Default scheme

By default, URLs without a scheme are prefixed with `https`. You can change this using the `builder_with_scheme` method.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder_with_scheme("example.com", "http")?
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Host scope

Scope defaults to the seed's exact hostname, across schemes and ports. Widening it can leak credentials; read [network safety](configuring-requests.md#network-safety) first.

See [Rust behavior](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#crawl-behavior) for scheduling, scope options and throttle contracts.
