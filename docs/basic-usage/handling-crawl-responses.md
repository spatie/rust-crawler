---
title: Crawl responses
weight: 2
---

When a URL is successfully crawled, your callback or observer receives a `Page` object. Read it from `CrawlEvent::Page`:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# Ok(())
# }
```

Use `page.body` bytes for non-UTF-8 content.

<a id="transfer-statistics"></a>

## Transfer statistics

Each response includes a `TransferStatistics` object with typed fields for timing data and other transfer details:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut crawl = Crawler::builder("https://example.com")?
    .on_event(|event| {
        if let CrawlEvent::Page { page: response, .. } = event {
            let stats = &response.statistics;
            println!("{:?} ms: {}", stats.total_ms, response.final_url);
        }
    })
    .build()?
    .crawl();
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

All timing fields return values in milliseconds. They return `None` when the stat is unavailable (for example, TLS handshake time will be `None` for plain HTTP requests). Phase timings default to `None`; fakes use default statistics.

## Redirect history

When the crawler follows redirects (which is the default), you can inspect the redirect chain for any response:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# while crawl.next().await.is_some() {}
# Ok(())
# }
```

The `redirects` field lists destinations in order, including the final URL but not the original.

The crawler follows up to 10 redirects per request by default, which protects against infinite redirect loops.

## Using the DOM crawler

The `dom()` method returns a `scraper::Html` instance, which makes it easy to extract structured data from pages. Add `scraper = "0.24"`:

```rust,no_run
use scraper::Selector;
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# Ok(())
# }
```

<a id="http-and-transport-failures"></a>

## HTTP and transport failures

HTTP 4xx/5xx responses produce `Failed` events after applicable retries. Inspect their optional `response`; transport failures have no response:

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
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
# Ok(())
# }
```

Match `FailureKind`, not error text. See [Rust response contracts](https://github.com/spatie/rust-crawler/blob/main/PARITY.md#handling-crawl-responses).
