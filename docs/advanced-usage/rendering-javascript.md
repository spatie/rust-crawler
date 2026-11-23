---
title: JavaScript rendering
weight: 1
---

By default, the crawler will not execute JavaScript. You can enable JavaScript rendering by passing a renderer to `renderer()`.

## Configuring Chrome or Chromium

`NativeBrowserRenderer` requires Chrome or Chromium to be installed. No PHP or Node runtime is needed. Only use it in a trusted or network-isolated environment; read [browser safety](#browser-safety) before enabling it.

```rust,no_run
use spatie_crawler::{Crawler, NativeBrowserRenderer, RenderMode, RenderOptions};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = NativeBrowserRenderer::trusted_network(2)?
        .options(RenderOptions {
            wait_for_selector: Some("main a".into()),
            wait_for_expression: Some("window.appReady === true".into()),
            wait_after_load: Duration::from_millis(100),
            ..RenderOptions::default()
        });

    let mut crawl = Crawler::builder("https://example.com")?
        .renderer(renderer)
        .render_mode(RenderMode::Always)
        .max_pages(20)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        println!("{event:?}");
    }
    Ok(())
}
```

Set `CHROME_PATH` or call `.executable("/path/to/chromium")` to select an executable. Otherwise the renderer searches common Chromium names on `PATH`. The positive argument to `trusted_network` limits concurrent browser contexts, separately from crawler concurrency. One browser process is reused, with a fresh incognito context per render; cookies and local storage do not carry between pages.

Rendering waits for `DOMContentLoaded`, then the selector, expression and post-load delay in that order. `initialization_script` runs before page scripts. `javascript` runs after the waits and before HTML capture. Only use trusted application code for these script options.

## Choosing when to render

- `RenderMode::Always` invokes the renderer for responses with an empty content type or a `text/html` content type. This is the default mode when a renderer is registered.
- `RenderMode::Auto` uses a script/shell heuristic or HTTP challenge status to decide whether to render. It will miss some JavaScript-dependent pages.

Rendering gets a separate `request_timeout` deadline after fetching. The crawler checks the returned body size and URL policy before extraction. Rendering preserves the original HTTP status and transfer statistics; it does not turn an HTTP error into a success.

## Using Cloudflare Browser Rendering

The `CloudflareRenderer` uses a Cloudflare Browser Rendering `/content` endpoint or compatible gateway to render JavaScript. Pass the full endpoint URL and load the token from your application's secrets:

```rust,no_run
use spatie_crawler::{CloudflareRenderer, Crawler, RenderMode};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("CLOUDFLARE_API_TOKEN")?;
    let endpoint = std::env::var("CLOUDFLARE_CONTENT_ENDPOINT")?.parse()?;
    let renderer = CloudflareRenderer::new(endpoint, token)?;
    let mut crawl = Crawler::builder("https://example.com")?
        .renderer(renderer)
        .render_mode(RenderMode::Always)
        .max_pages(20)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        println!("{event:?}");
    }
    Ok(())
}
```

The request contains `url`, `setExtraHTTPHeaders` and `gotoOptions.timeout`. The adapter accepts HTML in `content`, a string `result` or `result.content`, and checks a returned final URL when present. Endpoint redirects are refused. The rendering service must provide its own network isolation; see [browser safety](#browser-safety).

## Custom renderers

You can create your own JavaScript renderer by implementing `Renderer`. Add `async-trait = "0.1"` to your dependencies. This example accepts an application-supplied async function that returns rendered HTML:

```rust,no_run
use async_trait::async_trait;
use spatie_crawler::{Crawler, FetchRequest, FetchResponse, Renderer};
use std::future::Future;

struct ApplicationRenderer<F>(F);

#[async_trait]
impl<F, Fut> Renderer for ApplicationRenderer<F>
where
    F: Fn(FetchRequest) -> Fut + Send + Sync,
    Fut: Future<Output = spatie_crawler::Result<String>> + Send,
{
    async fn render(
        &self,
        request: FetchRequest,
        mut response: FetchResponse,
    ) -> spatie_crawler::Result<FetchResponse> {
        let html = (self.0)(request).await?;
        response.body = html.into();
        response.headers.remove("content-length");
        response.headers.remove("content-encoding");
        response.headers.remove("content-type");
        response.header("content-type", "text/html; charset=utf-8")
    }
}

fn crawler_with_renderer<F, Fut>(render_html: F) -> spatie_crawler::Result<Crawler>
where
    F: Fn(FetchRequest) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = spatie_crawler::Result<String>> + Send,
{
    Crawler::builder("https://example.com")?
        .renderer(ApplicationRenderer(render_html))
        .build()
}
```

A custom renderer manages its browser or service lifecycle. Honor the request's timeout, size limit, headers and redirect policy, and update `final_url` and redirect history when navigation changes. Async deadlines cannot preempt blocking code.

## Disabling JavaScript execution

If you've registered a renderer but want to disable it, set `.render_mode(RenderMode::Never)` on the builder. Without a registered renderer, no mode executes JavaScript.

<a id="browser-safety"></a>

## Browser safety

The HTTP fetcher's [network safeguards](../configuring-the-crawler/configuring-requests.md#network-safety) do not protect browser requests. Scripts, frames, workers, WebSockets and subresources can reach the browser's host network. Main-page URL checks are not an SSRF firewall. Use OS/container network isolation before rendering untrusted sites, whether locally or through a remote service.

Keep Chromium's OS sandbox enabled. Use `.chromium_sandbox(false)` only inside an already isolated environment whose kernel cannot provide that sandbox, not as a general installation fix.

The HTML size limit bounds captured HTML, not browser RAM or subresource downloads. Custom renderers must bound their own allocations. The native renderer forwards request headers only to the original request's origin; a remote rendering service owns its credential and subresource policies.
