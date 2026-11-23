---
title: Configuring requests
weight: 4
---

You can configure headers, the request timeout and retries using `Crawler::builder()`. Connection settings, cookies, query parameters and middleware are configured using `HttpFetcher::builder()`, which you pass to the crawler using the `fetcher` method.

<a id="user-agent"></a>

## User agent

By default, the crawler identifies itself as `SpatieCrawler/0.1`. You can set a custom user agent using the `user_agent` method.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .user_agent("MyBot/1.0")
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The user agent is also used when checking `robots.txt` rules, so make sure it matches any user agent specific rules you want to respect. `header("user-agent", ...)` updates both identities too. Changing it through a request hook does not update the configured robots identity.

## Extra headers

You can add extra headers to every request the crawler makes using the `header` method.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .header("Accept-Language", "en-US")
        .header("X-Custom-Header", "value")
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The headers will be merged with the default headers. You can call `header` multiple times. Each call will merge the new header with the previously set ones, replacing any previous value for the same name. Invalid header names or values cause `.build()` to fail. Headers also reach robots.txt requests. See [network safety](#network-safety) before adding secret headers.

<a id="timeouts"></a>

## Timeouts

By default, the crawler uses a 10 second timeout for connecting and a 30 second timeout for receiving a response. You can change these values using the `connect_timeout` and `request_timeout` methods. Both accept a `Duration`.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()?;

    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .request_timeout(Duration::from_secs(30))
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The `connect_timeout` method sets the maximum amount of time to wait while trying to connect to the server. The `request_timeout` method sets the maximum amount of time to wait for the entire request (including the response) to complete. With the built-in transport, this includes all redirect hops and body reads. An optional renderer gets a separate deadline of the same `request_timeout` duration.

## Authentication

When crawling sites that require authentication, you can use the `basic_auth` or `bearer_token` methods. The `basic_auth` method is configured on the transport, while `bearer_token` is configured on the crawler.

The `basic_auth` method configures HTTP Basic authentication for all requests.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder()
        .basic_auth("username", "password")
        .build()?;
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The `bearer_token` method sets an `Authorization` header. It uses the `Bearer` type.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .bearer_token("your-api-token")
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

You can change the token type by setting the `Authorization` header directly.

```rust,no_run
use spatie_crawler::Crawler;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .header("Authorization", "Token your-api-token")
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Explicit request authorization takes precedence over Basic authentication defaults. These defaults apply to every initial fetch, including robots.txt, not just the seed. Widen host scope cautiously and read [network safety](#network-safety) before sending credentials.

## TLS verification

When crawling sites with self-signed or invalid TLS certificates (for example, a staging environment), you can disable certificate verification using the `accept_invalid_certificates` method.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder()
        .accept_invalid_certificates(true)
        .build()?;
    let mut crawl = Crawler::builder("https://staging.example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

You should only use this for trusted environments. In production, always keep TLS verification enabled. See [network safety](#network-safety).

## Proxy

You can route all crawler requests through a proxy server using the `proxy` method.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder()
        .allow_private_networks(true)
        .proxy("http://proxy-server:8080")
        .build()?;
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

This accepts any proxy URL supported by reqwest, including authenticated proxies.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder()
        .allow_private_networks(true)
        .proxy("http://username:password@proxy-server:8080")
        .build()?;
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

An explicit proxy requires `allow_private_networks(true)` and must enforce its own destination and DNS restrictions. Only use a proxy you trust. See [network safety](#network-safety).

## Cookies

You can send cookies with every matching request using the `cookie` method. This is useful when you need to crawl a site that requires a session cookie or other cookie based authentication. The built-in transport also stores response cookies by default.

The first argument is the URL the cookie belongs to. The second argument is a Set-Cookie string containing the cookie name, value and any domain/path attributes. Add `url = "2"` to your application for the URL type.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};
use url::Url;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let site = Url::parse("https://example.com")?;
    let fetcher = HttpFetcher::builder()
        .cookie(
            &site,
            "session_id=abc123; Domain=example.com; Path=/; Secure",
        )
        .cookie(&site, "token=xyz; Domain=example.com; Path=/; Secure")
        .build()?;

    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

To share cookies across transports, pass an `Arc<reqwest::cookie::Jar>` to `cookie_jar`. Add `reqwest = { version = "0.12", default-features = false, features = ["cookies"] }` to your application for that type. Cookie scope follows reqwest's domain/path rules. Keep credentials out of source control, output and logs. See [network safety](#network-safety) for redirect behavior.

## Query parameters

You can append default query parameters to every initial request the crawler makes using the `query_parameters` method. This is useful for passing API keys or other parameters that need to be present on every request. These defaults only fill missing keys. Existing keys, including duplicate values and empty values, win.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder()
        .query_parameters([("api_key", "your-key")])
        .build()?;

    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

You can call `query_parameters` multiple times. Each call will merge the new parameters with the previously set ones, replacing defaults with the same key. Defaults also reach robots.txt fetches, but are not reattached to redirect targets and do not rewrite the frontier's stored URL identity. Prefer headers over query-string secrets when the target supports them.

## Retrying failed requests

Some servers occasionally return 5xx errors or drop connections. You can configure the crawler to automatically retry failed requests using the `retries` and `retry_delay` methods.

```rust,no_run
use spatie_crawler::Crawler;
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .retries(2)
        .retry_delay(Duration::from_millis(500))
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The `retries` method sets the maximum number of retries per request. The `retry_delay` method sets the base delay between retries as a `Duration`. The delay increases linearly with each attempt (500ms, 1000ms, 1500ms, ...). The default is 2 retries with a base delay of 500 ms, meaning up to 3 attempts per URL job. `retries(0)` disables retries.

A request will be retried when it results in a request error or a 429 or 5xx response status code. Body-size and extraction errors are not retried. A valid `Retry-After` header in seconds or HTTP-date form can increase the wait. [Per-origin pacing](crawl-behavior.md#request-delay) also applies to each attempt. Robots.txt fetches do not use this page retry loop.

You can configure a different retry schedule using the `retry_backoff` method. Its synchronous closure receives the retry number starting at 1 and must be `Send + Sync + 'static`. This example waits 2, 4, 6 and 8 seconds:

```rust,no_run
use spatie_crawler::Crawler;
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .retries(4)
        .retry_backoff(|retry| Duration::from_secs(2 * retry as u64))
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

`Retry-After` remains a lower bound for custom schedules. Calling `retry_delay` after `retry_backoff` restores linear pacing; calling `retry_backoff` last selects the closure. The crawl-wide time limit can cancel a retry wait.

## Request and response hooks

Use synchronous hooks for small mutations. Repeated hooks compose in registration order. Request hooks run for page attempts, including retries, but not robots.txt fetches. They may rewrite a URL within its original origin and crawl policy; rewritten paths are checked against robots again.

```rust,no_run
use spatie_crawler::{Crawler, fetch::header_value};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .configure_request(|request| {
            request
                .headers
                .insert("x-custom-header", header_value("value")?);
            Ok(())
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Use `configure_response` for response hooks. They run after fetching/rendering and before extraction and may replace headers or body. The body-size limit is checked again afterward. The renderer receives the successful fetch attempt's request, including request-hook mutations.

## Asynchronous middleware

You can add custom middleware to the underlying HTTP client using the `middleware` method. This lets you hook into the request/response lifecycle for logging, caching, modifying headers, or any other purpose.

The argument is a type that implements `FetchMiddleware`. It wraps a complete transport fetch, including its guarded redirects and body download, and can await work or return a cached response instead of calling `next`. You can call `middleware` multiple times to add multiple middlewares. They will be entered in the order they are added, and responses unwind in reverse. Middleware wraps robots.txt fetches too, unlike crawler request hooks. It does not run once per redirect hop.

Add `async-trait = "0.1"` to your application for this example.

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::{
    Crawler, FetchMiddleware, FetchRequest, FetchResponse, Fetcher,
    HttpFetcher, fetch::header_value,
};

struct AddCustomHeader;

#[async_trait]
impl FetchMiddleware for AddCustomHeader {
    async fn handle(
        &self,
        mut request: FetchRequest,
        next: &dyn Fetcher,
    ) -> spatie_crawler::Result<FetchResponse> {
        request
            .headers
            .insert("x-custom-header", header_value("value")?);
        next.fetch(request).await
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder().middleware(AddCustomHeader).build()?;
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Unlike Guzzle, `middleware` does not accept a name argument. Register logging middleware before caching middleware when you want logging to wrap the cache as well as network requests.

## Custom transports

To replace HTTP fetching, implement `Fetcher` and pass it to `.fetcher(...)`. There is no raw reqwest client injection or untyped client option map. Custom transports must enforce their own network safeguards. See [network safety](#network-safety).

## Redirects

By default, the crawler follows redirects and tracks the redirect chain. This means that when a URL redirects to another location, the crawler will follow the redirect and use the final URL as the base for extracting links. The `page.redirects` field contains the chain.

The transport follows at most 10 redirects by default. If you need to disable redirect following, you can set `max_redirects` to zero:

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = HttpFetcher::builder().max_redirects(0).build()?;
    let mut crawl = Crawler::builder("https://example.com")?
        .fetcher(fetcher)
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

Setting the cap to zero refuses the first redirect instead of returning its 3xx response as an unfollowed page. See [network safety](#network-safety) for policy and credential checks on redirects.

## Streaming responses

The built-in transport always reads bodies in chunks with a decompressed-size cap, then retains the accepted body as bytes. There is no separate streaming toggle or streaming-body event API. See [response filtering](handling-responses.md).

<a id="network-safety"></a>

## Network safety

The built-in HTTP transport refuses private and loopback destinations by default. For trusted internal sites, opt in with `HttpFetcher::builder().allow_private_networks(true)`. Even with this setting, link-local, unspecified, multicast and selected metadata/reserved destinations remain blocked. DNS and IP checks apply to each redirect target unless delegated to an explicit proxy. These controls are not an isolation boundary for arbitrary hostile workloads.

Environment proxy settings are disabled. An explicit `proxy` requires `allow_private_networks(true)` and delegates destination and DNS enforcement to the proxy owner. Only use a proxy that enforces the restrictions your workload needs. TLS certificate verification is enabled by default; keep it enabled outside trusted test environments.

Redirect targets must pass crawl policy. Robots access decisions and per-origin pacing apply to scheduled URLs, not intermediate redirect hops. Following a redirect does not first fetch the target origin's robots.txt or wait for its pacing lane. Robots.txt redirects themselves must remain within their original origin.

Authentication defaults and configured headers apply to every initial fetch, including robots.txt, not just the seed. Widening host scope can send credentials to other sites. Standard `Authorization`, `Cookie` and `Proxy-Authorization` headers are stripped on cross-origin redirects; arbitrary custom secret headers are not. Cookie-jar entries follow their own domain/path rules. Embedded URL credentials are rejected; use the authentication APIs instead.

Custom fetchers and middleware that return cached responses without calling `next` own their response validity and network safeguards. Honor `FetchRequest` headers, timeout, redirect policy, `body_policy` and maximum bytes. Bound allocation while streaming. The scheduler adds an asynchronous deadline and checks returned body size, but cannot preempt blocking code or undo allocations already made.

Browser renderers have separate security requirements. See [browser safety](../advanced-usage/rendering-javascript.md#browser-safety).
