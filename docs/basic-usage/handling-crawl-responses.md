---
title: Crawl responses
weight: 2
---

When a URL is successfully crawled, its `Page` event contains a `Page` with the response and information about where the URL was found:

```rust,no_run
use spatie_crawler::Page;

fn inspect(page: &Page) {
    println!("{} -> {} ({})", page.url, page.final_url, page.status);
    println!("{} bytes, {} attempts", page.body.len(), page.attempts);
    println!("Title: {:?}", page.document.metadata.title);
    println!("Found on: {:?}", page.discovered.found_on);
    println!("Link text: {:?}", page.discovered.link_text);
    println!("Depth: {}, type: {:?}", page.discovered.depth, page.discovered.resource_type);
    if let Some(value) = page.headers.get("content-type") {
        println!("Content-Type: {value:?}");
    }
}
```

`page.body` holds the response bytes. `page.text()` decodes them as UTF-8, replacing invalid sequences. It does not detect other encodings. Cloning the body shares its allocation rather than copying it.

Headers use reqwest's `HeaderMap`. Use `get_all` for repeated values. When serialized to JSON, non-UTF-8 bodies use a `base64` object instead of a string; repeated and non-text headers are preserved too.

<a id="transfer-statistics"></a>

## Transfer statistics

Each page includes transfer statistics and timings in milliseconds:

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

The default reqwest transport does not expose exact DNS, TCP, TLS or first-byte phase timings. `dns_ms`, `connect_ms`, `tls_ms` and `ttfb_ms` are `None`, not zero-duration measurements. Exact request-wire size is also unavailable. A custom fetcher may supply phase timings. Fakes use default statistics.

Browser rendering preserves the original HTTP status and transfer statistics. Render time is measured separately.

## Redirect history

When the crawler follows redirects, `page.redirects` contains their destinations in order, including the final destination. It does not include the original request URL. An empty vector means no redirect.

The crawler follows up to 10 redirects by default. See [configuring requests](../configuring-the-crawler/configuring-requests.md) to change that limit and review redirect safety.

## Using the DOM crawler

The `dom()` method returns a `scraper::Html`, which makes it easy to extract structured data from pages. Add `scraper = "0.24"` to use this example:

```rust,no_run
use scraper::Selector;
use spatie_crawler::Page;

fn headings(page: &Page) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let dom = page.dom();
    let selector = Selector::parse("h1")?;
    Ok(dom.select(&selector).map(|node| node.text().collect()).collect())
}
```

Keep the returned DOM when making several queries, so you don't parse the body again. Common metadata and links are already available in `page.document`; see [extracting resources](../configuring-the-crawler/extracting-resources.md).

<a id="http-and-transport-failures"></a>

## HTTP and transport failures

HTTP 4xx/5xx responses produce `Failed` events after applicable retries. Their optional `response` retains status, headers, body, redirects and statistics. Transport failures have no response:

```rust,no_run
use spatie_crawler::CrawlEvent;

fn inspect_failure(event: &CrawlEvent) {
    if let CrawlEvent::Failed { url, kind, error, response, .. } = event {
        eprintln!("{}: {kind:?}: {error}", url.url);
        if let Some(response) = response {
            eprintln!("HTTP {}, {} bytes", response.status, response.body.len());
        }
    }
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
