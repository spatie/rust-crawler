---
title: Response filtering
weight: 5
---

<a id="maximum-response-size"></a>

## Maximum response size

Most HTML pages are quite small, but the crawler could accidentally pick up on large files such as PDFs and MP3s. To keep memory usage low, the default response-body limit is 2 MiB, or `2 * 1024 * 1024` bytes.

You can change the maximum response size using the `max_response_bytes` method. The value must be positive.

```rust,no_run
use spatie_crawler::Crawler;

fn bounded_bodies() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .max_response_bytes(3 * 1024 * 1024)
        .build()
}
```

With the default `ResponseBodyPolicy::Reject`, a body exceeding the decompressed-size cap produces `CrawlEvent::Failed` with `Error::ResponseTooLarge`. It is not retried or treated as a successful page with an empty body.

To extract from the beginning of large responses instead, opt into `ResponseBodyPolicy::Prefix`:

```rust,no_run
use spatie_crawler::{Crawler, ResponseBodyPolicy};

fn prefix_bodies() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .max_response_bytes(512 * 1024)
        .response_body_policy(ResponseBodyPolicy::Prefix)
        .build()
}
```

`Prefix` stops reading as soon as the decompressed-byte cap is reached, even for chunked responses. It does not wait for EOF or drain the rest. A body exactly at the cap is indistinguishable from a truncated body. Status, headers and redirects stay unchanged, so `Content-Length` can exceed the retained length. HTTP error statuses and read errors before the cap still produce failures.

Extraction and response hooks see the retained prefix, so links or metadata beyond it are unavailable. A cut can split UTF-8 or HTML; normal lossy decoding and HTML parsing still apply. Truncated XML can cause an extraction error. Downloaded bytes can exceed the retained prefix length; see [transfer statistics](../basic-usage/handling-crawl-responses.md#transfer-statistics).

The scheduler applies the policy to custom-fetcher bodies and again after rendering and response hooks. `FakeFetcher` honors it too. Custom transports receive `FetchRequest::body_policy` and `max_bytes`; see their [safety responsibilities](configuring-requests.md#network-safety). Built-in browser renderers still reject oversized captured HTML, even in prefix mode.

The cap limits individual responses, not total process memory. Concurrent bodies, extraction, events and the URL queue need additional memory. See [browser safety](../advanced-usage/rendering-javascript.md#browser-safety) for renderer limits.

<a id="allowed-mime-types"></a>

## Allowed MIME types

By default, every found page will be downloaded up to the maximum response size. You can limit which content types should be processed using the `allowed_mime_types` method.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .allowed_mime_types(["text/html", "application/xhtml+xml"])
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Skipped { url, reason, .. } => {
                println!("Skipped {}: {reason}", url.url);
            }
            CrawlEvent::Failed { url, error, .. } => {
                eprintln!("{}: {error}", url.url);
            }
            CrawlEvent::Finished { error: Some(error), .. } => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}
```

MIME filtering happens after fetching, optional rendering and response hooks. It does not avoid downloading disallowed bodies or save their bandwidth. Disallowed responses produce `Skipped` with reason `"MIME type"`, not `Page` with an empty body. They count toward page budgets but do not undergo extraction or contribute discoveries. HTTP error statuses are handled before MIME filtering and still produce failures.

The allowlist matches exact media types case-insensitively, ignoring the response's `Content-Type` parameters. It does not support wildcard patterns. An empty list disables filtering. A response without a Content-Type does not match a nonempty list of ordinary media types.

The response allowlist and extraction types are separate settings. `HtmlExtractor` parses HTML/XHTML, supported XML sitemaps, and responses with no media type. To find links in HTML served as `text/plain`, use `HtmlExtractor::default().also_parse_mime_type("text/plain")`. Additional media types match case-insensitively, ignoring response parameters; register the bare media type without parameters. Other types still have an empty extracted document. Include XML types in a response allowlist when you want to process sitemaps.

To record successful images, scripts and stylesheets too, leave the response allowlist empty. Their `Page` events retain status, body and discovery information without parsing those assets as HTML.

See [crawl responses](../basic-usage/handling-crawl-responses.md) for body access and transfer statistics.
