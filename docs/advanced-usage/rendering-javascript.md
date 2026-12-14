---
title: JavaScript rendering
weight: 1
---

By default, the crawler will not execute JavaScript. You can enable JavaScript rendering using the `renderer` method.

```rust,no_run
use spatie_crawler::{Crawler, NativeBrowserRenderer};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .renderer(NativeBrowserRenderer::trusted_network(2)?)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Redirect responses are never rendered. When a redirect reaches the crawler unfollowed, for example from a custom fetcher, a browser would still follow it, so the crawler reports the redirect response as it was received.

## Configuring Chrome or Chromium

To customize Chrome or Chromium, pass a configured instance to the crawler:

```rust,no_run
use spatie_crawler::{Crawler, NativeBrowserRenderer, RenderOptions};
use std::time::Duration;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let renderer =
    NativeBrowserRenderer::trusted_network(2)?.options(RenderOptions {
        wait_after_load: Duration::from_millis(100),
        ..RenderOptions::default()
    });

let mut crawl = Crawler::builder("https://example.com")?
    .renderer(renderer)
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Requires Chrome or Chromium. Only render untrusted sites with network isolation; see [browser safety](#browser-safety).

## Using Cloudflare Browser Rendering

The `CloudflareRenderer` uses a Cloudflare Browser Rendering endpoint to render JavaScript. It sends a POST request with the URL and expects a JSON response containing a `content` field with the rendered HTML. Pass a full `/content` endpoint and token:

```rust,no_run
use spatie_crawler::{CloudflareRenderer, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let token = std::env::var("CLOUDFLARE_API_TOKEN")?;
let endpoint = std::env::var("CLOUDFLARE_CONTENT_ENDPOINT")?.parse()?;
let renderer = CloudflareRenderer::new(endpoint, token)?;
let mut crawl = Crawler::builder("https://example.com")?
    .renderer(renderer)
    .build()?
    .crawl();

# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Custom renderers

You can create your own JavaScript renderer by implementing the `Renderer` trait. Requires `async-trait = "0.1"`. This example returns fixed HTML:

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::{Crawler, FetchRequest, FetchResponse, Renderer};

struct MyRenderer;

#[async_trait]
impl Renderer for MyRenderer {
    async fn render(
        &self,
        _request: FetchRequest,
        mut response: FetchResponse,
    ) -> spatie_crawler::Result<FetchResponse> {
        let html = "<html><body>Rendered page</body></html>";
        response.body = html.into();
        response.headers.remove("content-length");
        response.headers.remove("content-encoding");
        response.headers.remove("content-type");
        response.header("content-type", "text/html; charset=utf-8")
    }
}

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .renderer(MyRenderer)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

## Disabling JavaScript execution

If you've enabled JavaScript rendering but want to disable it later in a chain:

```rust,no_run
use spatie_crawler::{Crawler, NativeBrowserRenderer, RenderMode};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let crawler = Crawler::builder("https://example.com")?
    .renderer(NativeBrowserRenderer::trusted_network(2)?);

let crawler = crawler.render_mode(RenderMode::Never).build()?;
# Ok(())
# }
```

Without a registered renderer, no mode executes JavaScript.

<a id="browser-safety"></a>

## Browser safety

HTTP safeguards do not cover browser traffic. Keep Chromium's sandbox enabled and isolate untrusted sites at the OS/container network level. The HTML size limit does not bound browser memory or subresource downloads. Remote rendering services manage their own credential and network policies.
