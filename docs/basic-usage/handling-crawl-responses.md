---
title: Crawl responses
weight: 2
---

When a URL is successfully crawled, your callback or observer receives a `Page` object. It is delivered inside a `CrawlEvent::Page` and provides access to the response and information about where the URL was found:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?.build()?.crawl();
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Page { page: response, .. } = event {
            let status = response.status;
            let body = response.text();
            let header = response.headers.get("Name");
            let headers = &response.headers;
            let dom = response.dom();
            let successful = response.is_successful();
            let redirect = response.is_redirect();
            let found_on_url = &response.discovered.found_on;
            let link_text = &response.discovered.link_text;
            let depth = response.discovered.depth;
            let resource_type = response.discovered.resource_type;
            let stats = &response.statistics;
            let redirect_history = &response.redirects;
            let was_redirected = !response.redirects.is_empty();
        }
    }
    Ok(())
}
```

`page.body` holds the response bytes. `page.text()` decodes them as UTF-8, replacing invalid sequences. It does not detect other encodings. Cloning the body shares its allocation rather than copying it.

Headers use reqwest's `HeaderMap`. Use `get_all` for repeated values. When serialized to JSON, non-UTF-8 bodies use a `base64` object instead of a string; repeated and non-text headers are preserved too.

<a id="transfer-statistics"></a>

## Transfer statistics

Each response includes a `TransferStatistics` object with typed fields for timing data and other transfer details:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::Page { page: response, .. } = event {
                let stats = &response.statistics;
                println!("{:?} ms: {}", stats.total_ms, response.final_url);
            }
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

| Field | Meaning |
| --- | --- |
| `page.statistics.total_ms` | Total HTTP transfer time |
| `page.statistics.redirect_ms` | Time spent on redirects |
| `page.statistics.remote_addr` | Final remote socket address, when available |
| `page.statistics.downloaded_bytes` | Decompressed bytes read from the HTTP stream |
| `page.statistics.uploaded_bytes` | GET-body bytes sent; zero with the default transport |
| `page.timings.fetch_ms` | Time spent fetching across attempts, excluding pacing and retry waits |
| `page.timings.render_ms` | Rendering duration |
| `page.timings.extract_ms` | Extraction duration |

`download_bytes_per_second()` divides downloaded bytes by total transfer time. It returns `None` when elapsed milliseconds are zero. Bytes read can exceed the retained body length in [prefix mode](../configuring-the-crawler/handling-responses.md#maximum-response-size); they are not compressed wire bytes or the original full response size.

All timing fields return values in milliseconds. They return `None` when the stat is unavailable. The default reqwest transport does not expose exact DNS, TCP, TLS or first-byte phase timings: `dns_ms`, `connect_ms`, `tls_ms` and `ttfb_ms` are `None`, not zero-duration measurements. Exact request-wire size is also unavailable. A custom fetcher may supply phase timings. Fakes use default statistics rather than PHP's `null` statistics object.

Browser rendering preserves the original HTTP status and transfer statistics. Render time is measured separately.

## Redirect history

When the crawler follows redirects (which is the default), you can inspect the redirect chain for any response:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .on_event(|event| {
            if let CrawlEvent::Page { page: response, .. } = event {
                if !response.redirects.is_empty() {
                    let redirect_history: Vec<_> = response
                        .redirects
                        .iter()
                        .map(|url| url.as_str())
                        .collect();
                    println!(
                        "{} redirected through: {}",
                        response.url,
                        redirect_history.join(" → ")
                    );
                }
            }
        })
        .build()?
        .crawl();
    while crawl.next().await.is_some() {}
    Ok(())
}
```

The `redirects` field contains the destinations visited in order, including the final destination but not the original request URL. It is empty when the response went through no redirects.

The crawler follows up to 10 redirects per request by default, which protects against infinite redirect loops. To change this limit, see [configuring requests](../configuring-the-crawler/configuring-requests.md) and review redirect safety.

## Using the DOM crawler

The `dom()` method returns a `scraper::Html` instance, which makes it easy to extract structured data from pages. Add `scraper = "0.24"` to use this example:

```rust,no_run
use scraper::Selector;
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?.build()?.crawl();
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Page { page: response, .. } = event {
            let dom = response.dom();
            let title_selector = Selector::parse("title")?;
            let h1_selector = Selector::parse("h1")?;
            let title = dom
                .select(&title_selector)
                .next()
                .map(|node| node.text().collect::<String>())
                .unwrap_or_default();
            let h1 = dom
                .select(&h1_selector)
                .next()
                .map(|node| node.text().collect::<String>())
                .unwrap_or_default();

            println!("{}: {title}", response.url);
        }
    }
    Ok(())
}
```

Keep the returned DOM when making several queries, so you don't parse the body again. Common metadata and links are already available in `page.document`; see [extracting resources](../configuring-the-crawler/extracting-resources.md).

<a id="http-and-transport-failures"></a>

## HTTP and transport failures

HTTP 4xx/5xx responses produce `Failed` events after applicable retries. Their optional `response` retains status, headers, body, redirects and statistics. Transport failures have no response:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?.build()?.crawl();
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Failed {
            url,
            kind,
            error,
            response,
            ..
        } = event
        {
            eprintln!("{}: {kind:?}: {error}", url.url);
            if let Some(response) = response {
                eprintln!(
                    "HTTP {}, {} bytes",
                    response.status,
                    response.body.len()
                );
            }
        }
    }
    Ok(())
}
```

Use `FailureKind` rather than matching error text:

| Kind | Meaning |
| --- | --- |
| `Timeout` | A request or renderer timed out, including connection and body timeouts |
| `Connection` | Connection establishment failed, including DNS/TLS errors reported by reqwest |
| `Http` | HTTP error status; inspect `response.status` |
| `Policy` | URL, network or redirect rejection, including redirect-hop limits |
| `ResponseTooLarge` | Body rejected by a byte limit |
| `Extraction`, `Rendering` | Errors from those stages |
| `Configuration`, `Storage` | Extension or per-job storage errors |
| `Unknown` | Unclassified errors, including custom `Error::Request(String)` and older serialized failures |

A connection timeout is `Timeout`; a blocked destination is `Policy`. Custom fetchers can return typed `Error` variants too. `FakeResponse::error` produces `Unknown`.

Failure events retain `url.found_on`, `url.link_text` and `url.resource_type`. The application decides which failures to report. Crawl-wide time limits produce `Finished` with `TimeLimit`, not failures for cancelled requests. Inspect the final event's optional `error` for scheduler or storage problems.
