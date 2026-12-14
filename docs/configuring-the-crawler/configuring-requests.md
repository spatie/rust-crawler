---
title: Configuring requests
weight: 4
---

<a id="user-agent"></a>

## User agent

By default, the crawler identifies itself as `SpatieCrawler/0.1`. You can set a custom user agent using the `user_agent` method.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .user_agent("MyBot/1.0")
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The user agent is also used when checking `robots.txt` rules, so make sure it matches any user agent specific rules you want to respect.

## Extra headers

You can add extra headers to every request the crawler makes using the `header` method.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .header("Accept-Language", "en-US")
    .header("X-Custom-Header", "value")
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The headers will be merged with the default headers. You can call `header` multiple times. Each call will merge the new headers with the previously set ones. Reusing a name replaces its value. Custom secret headers can cross origins; see [network safety](#network-safety).

<a id="timeouts"></a>

## Timeouts

By default, the crawler uses a 10 second timeout for connecting and a 30 second timeout for receiving a response. You can change these values using the `connect_timeout` and `request_timeout` methods. Both accept a `Duration`.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder()
    .connect_timeout(Duration::from_secs(5))
    .build()?;

let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .request_timeout(Duration::from_secs(30))
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The `connect_timeout` method sets the maximum amount of time to wait while trying to connect to the server. The `request_timeout` method sets the maximum amount of time to wait for the entire request (including the response) to complete.

## Authentication

When crawling sites that require authentication, you can use the `basic_auth` or `bearer_token` methods.

The `basic_auth` method configures HTTP Basic authentication for the requests to the crawled site.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder()
    .basic_auth("username", "password")
    .build()?;
let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The `bearer_token` method sets an `Authorization` header with type `Bearer`.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .bearer_token("your-api-token")
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Set `Authorization` directly for other token types.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .header("Authorization", "Token your-api-token")
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Authentication also reaches robots.txt.

### Which hosts receive credentials

Headers set with `header` or `bearer_token`, `basic_auth` and `query_parameters` are only sent to the crawled site: the seed's host, plus the hosts that `match_www` and `include_subdomains` add. Pages on other hosts, whether a link or a redirect leads there, are requested without them, also with `allow_external_links(true)`. This is checked again for every redirect hop. When the seed uses `https`, they are not sent over plain `http` either, and cookies passed to `cookie` for an `https` URL are marked `Secure`. The `User-Agent` is no secret, so every host receives it.

If your credentials are also meant for other hosts, name them with `send_credentials_to_hosts`.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .bearer_token("your-api-token")
    .allow_external_links(true)
    .send_credentials_to_hosts(["api.example.com", "cdn.example.com"])
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## TLS verification

When crawling sites with self-signed or invalid TLS certificates (for example, a staging environment), you can disable certificate verification using the `accept_invalid_certificates` method.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder()
    .accept_invalid_certificates(true)
    .build()?;
let mut crawl = Crawler::builder("https://staging.example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

You should only use this for trusted environments. In production, always keep TLS verification enabled. See [network safety](#network-safety).

## Proxy

You can route all crawler requests through a proxy server using the `proxy` method.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder()
    .allow_private_networks(true)
    .proxy("http://proxy-server:8080")
    .build()?;
let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

This accepts any proxy URL supported by reqwest, including authenticated proxies.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder()
    .allow_private_networks(true)
    .proxy("http://username:password@proxy-server:8080")
    .build()?;
let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

An explicit proxy requires `allow_private_networks(true)`. Only use a trusted proxy that enforces destination and DNS restrictions.

## Cookies

You can send cookies with every matching request using the `cookie` method. A cookie for an `https` URL is marked `Secure`, so it is never sent over `http`. This is useful when you need to crawl a site that requires a session cookie or other cookie based authentication. The built-in transport also stores response cookies by default.

Add `url = "2"` for this example.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};
use url::Url;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Cookies that crawled sites set are kept for the duration of the crawl, in a cookie jar that is shared by all hosts. To keep a site from filling it up, responses can store at most 50 cookies per domain and 3,000 cookies in total. Only the first 50 `Set-Cookie` headers of a response are used, and cookies larger than 4,096 bytes are ignored. Like a browser, the jar refuses a cookie that a site sets for a public suffix, such as `Domain=com` or `Domain=co.uk`, so one site cannot plant cookies for all others. Cookies you add yourself, with `cookie` or directly to a shared jar, are not limited.

Keep credentials out of source control, output and logs.

## Query parameters

You can append default query parameters to the initial requests for the crawled site using the `query_parameters` method. This is useful for passing API keys or other parameters that need to be present on every request to that site. Existing keys win. Prefer headers for secrets.

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder()
    .query_parameters([("api_key", "your-key")])
    .build()?;

let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

You can call `query_parameters` multiple times. Each call will merge the new parameters with the previously set ones. Reusing a key replaces its default. Defaults reach robots.txt, but are not reattached after redirects.

## Retrying failed requests

Some servers occasionally return 5xx errors or drop connections. You can configure the crawler to automatically retry failed requests using the `retries` and `retry_delay` methods.

```rust,no_run
use spatie_crawler::Crawler;
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .retries(2)
    .retry_delay(Duration::from_millis(500))
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Defaults are 2 retries and a 500 ms base delay. The delay increases linearly with each attempt (500ms, 1000ms, 1500ms, ...). `retries(0)` disables retries.

A request will be retried when it results in a request error or a 429 or 5xx response status code. Body-size and extraction errors are not retried. Robots.txt has no page retries.

Use `retry_backoff` for a custom schedule:

```rust,no_run
use spatie_crawler::Crawler;
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .retries(4)
    .retry_backoff(|retry| Duration::from_secs(2 * retry as u64))
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

`Retry-After` can increase either wait.

## Request and response hooks

`configure_request` changes page attempts, including retries but not robots.txt:

```rust,no_run
use spatie_crawler::{Crawler, fetch::header_value};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .configure_request(|request| {
        request
            .headers
            .insert("x-custom-header", header_value("value")?);
        Ok(())
    })
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

`configure_response` changes responses before extraction.

## Asynchronous middleware

You can add custom middleware to the underlying HTTP client using the `middleware` method. This lets you hook into the request/response lifecycle for logging, caching, modifying headers, or any other purpose.

You can call `middleware` multiple times to add multiple middlewares. Implement `FetchMiddleware`; registration order applies, including for robots.txt.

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

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder().middleware(AddCustomHeader).build()?;
let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Custom transports

Implement `Fetcher` to replace HTTP fetching. Custom transports must enforce their own network and allocation safeguards.

## Redirects

By default, the crawler follows redirects and tracks the redirect chain. This means that when a URL redirects to another location, the crawler will follow the redirect and use the final URL as the base for extracting links. The `page.redirects` field contains the chain.

The default cap is 10 redirects. Set `max_redirects` to zero to refuse redirects:

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let fetcher = HttpFetcher::builder().max_redirects(0).build()?;
let mut crawl = Crawler::builder("https://example.com")?
    .fetcher(fetcher)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Zero refuses the redirect; it does not return a 3xx page. See [network safety](#network-safety).

## Streaming responses

Response bodies are read in chunks, then retained within the [size cap](handling-responses.md). There is no streaming toggle or body-event API.

<a id="network-safety"></a>

## Network safety

Private and loopback destinations require `allow_private_networks(true)`; some reserved destinations remain blocked. This is not isolation for hostile workloads.

Redirect targets must pass crawl policy, but get no robots checks or pacing. Credentials only go to the [crawled site](#which-hosts-receive-credentials), checked on every hop. Standard authorization and cookie headers are also stripped across origins.

See also [browser safety](../advanced-usage/rendering-javascript.md#browser-safety).
