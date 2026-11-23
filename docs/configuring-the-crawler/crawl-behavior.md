---
title: Concurrency & throttling
weight: 1
---

## Concurrency

To improve the speed of the crawl, the package concurrently crawls 10 URLs by default. You can change this number using the `concurrency` method.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .concurrency(1) // crawl URLs one by one
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Concurrency must be positive. Set it to 1 to crawl URLs one by one. It bounds page-processing jobs, including pacing waits, retries, rendering and extraction. Results otherwise arrive in completion order, not discovery order.

`event_buffer(8)` is the default bounded event-channel capacity. Slow event consumers apply backpressure to scheduling. Synchronous `on_event` observers run before events enter that channel, so keep them short and nonblocking.

These bounds are not a global memory ceiling. Concurrent response bodies, parsed documents, browser state and queued events all consume memory. The default `MemoryStore` also retains discovered URL identities. Use `SqliteStore` for an on-disk frontier, and set [response and crawl limits](setting-crawl-limits.md) for your workload.

<a id="request-delay"></a>

## Request delay

By default, there is no delay between requests. In some cases you might get rate limited when crawling too aggressively. You can add a pause between every request start on the same origin using the `delay` method. The value is expressed as a `Duration`.

```rust,no_run
use spatie_crawler::Crawler;
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .delay(Duration::from_millis(150)) // wait 150ms between request starts
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

An origin includes the scheme, hostname and port. Different origins have independent pacing. The first request does not wait for this fixed delay.

With robots enabled, `Crawl-delay` can increase the fixed interval. A shorter explicit delay cannot override it. Pacing also runs before each retry. Robots requests themselves are separate. See [network safety](configuring-requests.md#network-safety) for redirect-hop checks.

## Throttling

For more control over request pacing, you can use a throttle. A throttle is a type that implements `Throttle`. When a throttle is set, it runs in addition to the `delay` method and robots `Crawl-delay`; it does not replace them.

### Fixed delay

There is no separate `FixedDelayThrottle` type. Use `delay(Duration::from_millis(150))`, as shown above, for a fixed delay.

### Adaptive throttle

The `AdaptiveThrottle` adjusts the delay based on how fast the server responds. When the server is slow, the crawler backs off. When it speeds up, the delay decreases. You can configure minimum and maximum bounds.

```rust,no_run
use spatie_crawler::{AdaptiveThrottle, Crawler};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .throttle(AdaptiveThrottle::new(
            Duration::from_millis(50),
            Duration::from_millis(5000),
        )?)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The delay is calculated as an exponential moving average: `(current delay + latency) / 2`, clamped to the configured bounds. HTTP 429 and 5xx responses double the delay instead, with a minimum of 1 ms before clamping. `AdaptiveThrottle::default()` uses bounds of 50 ms and 5 seconds. Observations include failed fetches and retries, but not rendering or extraction time.

Starts are coordinated per origin, including an initial delay. New observations affect the next wait. By default, 1024 origins have dedicated pacing state; extra origins share a lane. `with_origin_capacity` changes this positive capacity. Invalid delay bounds are rejected.

The crawler separately limits scheduled origins with `max_origins(1024)`. Exceeding it fails the crawl.

### Custom throttle

You can create your own throttle by implementing the `Throttle` trait. Add `async-trait = "0.1"` and `url = "2"` to your application's dependencies for this example. Do not use blocking thread sleeps in `wait`.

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}
```

Unlike `AdaptiveThrottle`, a custom throttle must coordinate concurrent jobs itself if it needs to space their start times.

## Default scheme

By default, URLs without a scheme are prefixed with `https`. You can change this using the `builder_with_scheme` method.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder_with_scheme("example.com", "http")?
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

## Host scope

The default scope is the seed's exact hostname, not its origin. Other schemes and ports on that hostname can be in scope. Subdomains and the `www` variant are not included automatically. `include_subdomains(true)`, `match_www(true)`, and `allow_external_links(true)` widen scope without disabling network safeguards. See [network safety](configuring-requests.md#network-safety) before sending credentials across a wider scope.
