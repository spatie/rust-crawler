---
title: Response filtering
weight: 5
---

<a id="maximum-response-size"></a>

## Maximum response size

Most HTML pages are quite small, but the crawler could accidentally pick up on large files such as PDFs and MP3s. To keep memory usage low, the crawler will only use responses up to 2 MiB by default. If a response becomes larger than 2 MiB while streaming, the crawler will stop streaming it and report a failure, not an empty body.

You can change the maximum response size using the `max_response_bytes` method. The value must be positive.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
// Use a 3 MB maximum
let mut crawl = Crawler::builder("https://example.com")?
    .max_response_bytes(1024 * 1024 * 3)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

Use `ResponseBodyPolicy::Prefix` to extract only the beginning:

```rust,no_run
use spatie_crawler::{Crawler, ResponseBodyPolicy};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .max_response_bytes(512 * 1024)
    .response_body_policy(ResponseBodyPolicy::Prefix)
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The cap counts decompressed bytes. `Prefix` can lose links and metadata or leave unparseable XML. Browser renderers still reject oversized HTML. This is not a global memory limit.

<a id="allowed-mime-types"></a>

## Allowed MIME types

By default, every found page will be downloaded (up to the maximum response size). You can limit which content types should be parsed for additional links using the `allowed_mime_types` method.

```rust,no_run
use spatie_crawler::Crawler;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .allowed_mime_types(["text/html", "text/plain"])
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

This will prevent parsing pages that have different MIME types, like binary files or audio/video that are unlikely to have links embedded in them. This does not prevent downloading their bodies or save their bandwidth.

When a response has a non-allowed MIME type, the crawler will still notify your observers via `Skipped`. This lets you track all URLs the crawler visits, regardless of content type. Skips count toward page limits; HTTP errors still fail.

Allowing `text/plain` does not parse it as HTML; also configure `HtmlExtractor::default().also_parse_mime_type("text/plain")`. An empty allowlist disables filtering.

See [Rust response contracts](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#handling-responses).
