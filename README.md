# Rust crawler

A native Rust web crawler with a builder API, a bounded async event stream, and an optional SQLite checkpoint. Inspired by the customizability of [spatie/crawler](https://github.com/spatie/crawler).

The Cargo package is `spatie-crawler`, the Rust import is `spatie_crawler`, and the executable is `rust-crawler`. This is a standalone project, not a PHP binding. It does not include an HTTP API server or a browser runtime.

## Get started

From this project's root, with [Rust](https://rustup.rs/) installed:

```sh
cargo build --locked
cargo run --locked -- crawl https://example.com --limit 20 --depth 2
```

To use the local checkout from another Rust project:

```toml
[dependencies]
spatie-crawler = { path = "../rust-crawler" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

No crates.io publication is assumed by these instructions.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .concurrency(4)
        .max_pages(100)
        .max_depth(3)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => {
                println!("{} -> {} ({})", page.url, page.final_url, page.status);
            }
            CrawlEvent::Failed { url, error, .. } => {
                eprintln!("{}: {error}", url.url);
            }
            CrawlEvent::Finished { reason, error, .. } => {
                eprintln!("Finished: {reason:?}");
                if let Some(error) = error {
                    return Err(error.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}
```

`crawl()` consumes the configured crawler and starts a scheduler on the current Tokio runtime. `Crawl` has its own async `next()` method and also implements the `Stream` trait re-exported by `futures-util`. No stream extension import is needed for the example above.

Events are `Started`, `Page`, `Failed`, `Skipped`, and `Finished`. Each carries progress. A page contains the original and final URL, status, headers, redirect chain, discovery information, body text, extracted document, attempt count, and stage timings. Request failures are events, not errors returned by `next()`. Check the final event for scheduler or storage failures too.

## Customize a crawl

Use closures for URL policy, request mutation, and event observation. This function builds a crawler that you can start with `.crawl()`:

```rust,no_run
use spatie_crawler::{Crawler, CrawlEvent, fetch::header_value};

fn configured_crawler() -> spatie_crawler::Result<Crawler> {
    Crawler::builder("https://example.com")?
        .should_crawl(|url| !url.path().starts_with("/admin"))
        .header("accept", "text/html")
        .configure_request(|request| {
            request.headers.insert("accept-language", header_value("en")?);
            Ok(())
        })
        .on_event(|event| {
            if let CrawlEvent::Failed { url, error, .. } = event {
                eprintln!("{}: {error}", url.url);
            }
        })
        .build()
}
```

Closure argument types are inferred. Request hooks run for page fetch attempts, including retries, but not robots.txt fetches. The renderer receives the request from the successful fetch attempt, including hook mutations. Keep observers short and nonblocking. Use the async event stream for output or slow I/O; observers execute before an event is sent to that stream.

Run the complete [customized example](examples/customized.rs), which combines these hooks with Markdown and SQLite:

```sh
cargo run --locked --example customized -- https://example.com
```

### Scope and identity

The default scope is the seed's exact hostname, not its origin. Scheme and port may differ. Use `include_subdomains(true)`, `match_www(true)`, or `allow_external_links(true)` to widen it. None disables network safeguards.

`include` and `exclude` take regular expressions tested against the full URL string, not globs or CSS selectors. Patterns are not implicitly anchored. Exclusions win over inclusions; a custom `should_crawl` policy must also agree. `always_crawl` overrides host scope, include/exclude patterns, the custom policy, and robots.txt checks for matching URLs. It does not override depth, network, timeout, or body-size limits.

Deduplication removes fragments. Query order and trailing slashes remain significant. The first discovery retains its URL, parent URL, link text, depth, and resource type. Completion order depends on concurrent requests; do not rely on output order or shortest-path depth.

### Extraction and Markdown

```rust,no_run
use spatie_crawler::{Crawler, HtmlExtractor, ResourceType};

fn markdown_crawler() -> spatie_crawler::Result<Crawler> {
    let extractor = HtmlExtractor::default()
        .markdown(true)
        .only_main_content(true)
        .include_selector("main, article")?
        .exclude_selector(".advertisement")?
        .also_extract(ResourceType::Image);

    Crawler::builder("https://example.com")?
        .extractor(extractor)
        .build()
}
```

`HtmlExtractor` extracts HTML title, description, and links. Markdown is opt-in and appears in `page.document.markdown`. Main-content selection uses HTML elements and selectors, not an AI service. Include/exclude selectors affect Markdown only; they do not narrow link discovery. Repeated selectors form unions. Invalid selectors return configuration errors.

The default discovers page links, including supported next/previous and alternate links, and resolves relative URLs against the document's base URL. Images, scripts, stylesheets, and Open Graph images are opt-in through `also_extract`. Those discoveries enter the crawl frontier under the same scope and limits; they are not a separate asset-download API. Supported XML sitemap URL sets and sitemap indexes expose their locations as links. Start at a sitemap URL to traverse it; robots.txt `Sitemap` declarations are not automatic seeds.

Link-level `rel=nofollow` is excluded by default; `follow_nofollow(true)` overrides that extraction choice. With robots enabled, document-level meta robots and `X-Robots-Tag` nofollow prevent discovery scheduling, and noindex produces a `Skipped` event instead of a `Page`. Noindex pages can still contribute links and count in stored skip totals. The body is decoded as lossy UTF-8, not with automatic charset detection. Non-HTML/XML responses have an empty extracted document unless you supply an extractor.

### Extension traits

All extension implementations must be `Send + Sync`. Builder methods take owned implementations with a `'static` lifetime. Use shared state inside an implementation when needed.

| Trait | Builder method | Contract |
| --- | --- | --- |
| `CrawlPolicy` | `crawl_policy(policy)` | Synchronous `should_crawl(&Url) -> bool`. Use `should_crawl(closure)` for inferred closure arguments. Evaluated before enqueueing and again for resumed work. |
| `Fetcher` | `fetcher(fetcher)` | Async `fetch(FetchRequest) -> Result<FetchResponse>`. Replace transport for caching, authentication, or fixture data. Honor request headers, timeout, maximum bytes, and redirect policy. |
| `Renderer` | `renderer(renderer)` | Async `render(FetchRequest, FetchResponse) -> Result<FetchResponse>`, after a successful fetch and before extraction. Bring and manage your own browser or service. |
| `Extractor` | `extractor(extractor)` | Synchronous `extract(&str, &Url, &str) -> Result<Document>`. Runs on Tokio's blocking pool. Return links and document robots flags as well as content. |
| `Throttle` | `throttle(throttle)` | Async `wait(&Url)` plus optional synchronous `observe(&Url, Option<u16>, Duration)`. Runs in addition to built-in per-origin pacing. |
| `CrawlStore` | `store(store)` | Async initialization, enqueue, claim, completion, recovery, and counts. Completing a URL and enqueueing its discoveries must be atomic. One scheduler per store. |

Async trait implementations use `#[async_trait::async_trait]`; add `async-trait = "0.1"` when implementing them in another crate. Transport types are re-exported at the crate root, while `store::Outcome` and `store::StoreCounts` describe the store protocol. Errors use `spatie_crawler::Error` and `spatie_crawler::Result`.

There is no bundled JavaScript engine, browser installation, screenshot endpoint, or hosted scraping service. A renderer owns its lifecycle and network safeguards, including subresource requests. The scheduler limits concurrent renderer calls, applies a renderer deadline, and checks the returned body's size. A custom fetcher owns its network enforcement and should bound allocation while streaming; the scheduler enforces an async fetch deadline and checks the returned body size too. A blocking custom implementation cannot be preempted by an async deadline.

## Checkpoints, cancellation, and output

`MemoryStore` is the default. It keeps both queued and visited URLs in memory, so memory usage grows with discoveries even though the event channel is bounded. `SqliteStore` keeps the frontier and deduplication set on disk:

```rust,no_run
use spatie_crawler::{Crawler, SqliteStore};

async fn checkpointed_crawl() -> spatie_crawler::Result<()> {
    let mut crawl = Crawler::builder("https://example.com")?
        .max_pages(100)
        .store(SqliteStore::open("crawl.sqlite")?)
        .build()?
        .crawl();

    // Another task can cancel through a clone of this token.
    let token = crawl.cancellation_token();
    token.cancel();
    while let Some(event) = crawl.next().await {
        println!("{event:?}");
    }
    Ok(())
}
```

Call `crawl.cancel()` or cancel its token, then **keep draining** the stream to receive `Finished` after recovery. Dropping the stream requests cancellation but cannot wait for checkpoint cleanup. Before reopening a checkpoint, wait for the old scheduler to finish and release it. SQLite uses a companion `.lock` file and an exclusive lease; keep the database, WAL, and related files together and use one scheduler per checkpoint.

To resume, reopen the same checkpoint with the same seed and start a new crawler. In-flight claims return to the queue. Completed, failed, and skipped URLs remain terminal and are not automatically fetched again. Scope and depth policy are reapplied to queued work; URLs rejected on resume become terminal skips. Configuration is not saved in the checkpoint, so pass the desired options again. A different seed is rejected. Use a new checkpoint for a fresh crawl.

The page limit is per execution; stored discovery/success/failure counts are cumulative across resumes. Retry count and elapsed time describe the current execution.

**A durable frontier is not durable output.** Stores commit completion and discoveries before emitting page events. A crash can therefore leave a completed URL without an output event, and an interrupted in-flight fetch may run again. Neither events nor observers provide exactly-once delivery, output acknowledgements, or a durable page archive. Persist outputs separately; applications requiring atomic output delivery need their own storage protocol rather than treating JSONL as an acknowledged queue.

## Defaults and limits

| Setting | Default | Meaning |
| --- | --- | --- |
| `concurrency` | 10 | Maximum concurrent page-processing jobs, including waits and rendering. |
| `max_pages` | Unlimited | URL jobs in this execution, including failures, MIME and noindex skips, but excluding scope/depth/robots.txt refusals. Retries stay within one URL job. |
| `max_depth` | Unlimited | Seed depth is 0. At the maximum depth, fetch the page but do not schedule its discoveries. |
| `time_limit` | Unlimited | Deadline for running the queue, not a hard process-exit deadline or output-flush guarantee. |
| `request_timeout` | 30 seconds | Async fetch deadline; built-in HTTP includes redirects and body reads. Rendering gets a separate deadline of this duration. |
| `max_response_bytes` | 2 MiB | Built-in transport caps decompressed streamed body bytes; rendered output is checked too. |
| `event_buffer` | 8 | Bounded event queue. Slow consumers apply backpressure to scheduling. |
| `respect_robots` | `true` | robots.txt and document-level indexing/following directives. |
| `delay` | 0 | Minimum spacing between page request starts per origin; robots Crawl-delay may increase it. |
| `retries` | 2 | Extra tries for request errors, HTTP 429, and HTTP 5xx. |
| `retry_delay` | 500 ms | Multiplied by retry number; numeric Retry-After seconds can increase it. |
| `max_origins` | 1024 | Maximum distinct scheduled origins tracked for robots/pacing; exceeding it fails the crawl. |
| `user_agent` | `SpatieCrawler/0.1` | HTTP user agent and robots matching identity. |
| `allowed_mime_types` | Any | Optional exact MIME allowlist, ignoring case and content-type parameters. Applied after fetching/rendering. |

Concurrency, event buffer, response bytes, origins, and request timeout must be positive. Zero pages or depth is allowed. A zero page limit fetches nothing; depth zero permits only the seed. There is no total-frontier-size limit, and no global memory ceiling. Concurrent response bodies, parsed documents, renderer state, and queued events consume memory beyond the body-size limit. Already-running blocking extraction may outlive cancellation. A blocked consumer or observer can delay completion, including final-event delivery.

The built-in HTTP transport has a 10-hop redirect limit, a 10-second connect timeout within the overall request deadline, cookie storage, and TLS certificate verification. Configure these transport options through `HttpFetcher::builder()` where exposed. robots.txt is fetched separately per scheduled origin; robots requests are not page attempts or page output. Authentication/authorization failures and server/network errors while loading robots deny access; other HTTP 4xx responses do not impose robots rules. Robots rules and pacing apply to scheduled URLs, not intermediate HTTP redirect hops. Request hooks that rewrite URLs must enforce robots and pacing for the rewritten target themselves.

## Network safety

The built-in `HttpFetcher` accepts only HTTP(S) URLs without embedded credentials. It rejects private, loopback, link-local, and other non-public destinations by default, checking IP literals and every resolved address. Redirects must pass crawl policy and destination checks. If any resolved address is forbidden, resolution fails. Environment proxy settings are disabled.

For a trusted local fixture server, opt in explicitly:

```rust,no_run
use spatie_crawler::{Crawler, HttpFetcher};

fn local_crawler() -> spatie_crawler::Result<Crawler> {
    let fetcher = HttpFetcher::builder()
        .allow_private_networks(true)
        .build()?;
    Crawler::builder("http://127.0.0.1:8080")?
        .fetcher(fetcher)
        .build()
}
```

This opt-in is not an unrestricted-network switch. Link-local, unspecified, multicast, and selected metadata/reserved destinations remain blocked. An explicit proxy requires `allow_private_networks(true)` and delegates destination/DNS enforcement to the proxy owner. Disabling certificate verification is available but unsafe for untrusted traffic.

`header`, `bearer_token`, and request hooks can attach credentials. Standard Authorization, Cookie, and Proxy-Authorization headers are stripped on cross-origin redirects; arbitrary custom secret headers are not. Widen scope cautiously. URLs, response bodies, headers, and checkpoint metadata can contain sensitive data; protect output and checkpoint files and redact logs in your application.

These controls are not an isolation boundary for arbitrary hostile workloads. Custom fetchers/renderers, proxies, and browser subresources need their own SSRF and size controls. Use OS/network isolation when crawling untrusted targets. Respect site terms, robots directives, and rate limits.

## CLI

```sh
# Stream crawl events as JSONL.
rust-crawler crawl https://example.com --limit 100 --depth 3 --concurrency 4

# Save events and persist the frontier. Run the same command to resume.
rust-crawler crawl https://example.com --checkpoint crawl.sqlite --markdown --out pages.jsonl

# One page, or URL discovery without page bodies.
rust-crawler scrape https://example.com
rust-crawler map https://example.com

# Filter URLs, identify the crawler, and bound requests.
rust-crawler crawl https://example.com --include '/docs' --exclude '/archive' \
  --delay-ms 250 --timeout-secs 20 --max-bytes 1048576 \
  --header 'Accept-Language:en' --user-agent 'DocumentationCrawler/0.1'
```

Run `cargo install --locked --path .` to install the binary from the checkout, or replace `rust-crawler` with `cargo run --locked --` in these commands. `crawl` emits JSONL events on stdout by default; diagnostics go to stderr. Use `--help` on each subcommand for its options. `--allow-private` enables private-network access for trusted local targets; `--ignore-robots` disables robots enforcement. Neither should be a default for crawling user-supplied URLs. A checkpoint does not make `--out` durable or exactly-once; manage output files independently when resuming.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --doc
RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps
```

Tests use local fixture servers rather than public websites. No external service, browser, or API key is needed to run them. Dependency fetching still needs network access on a cold cache. The minimum supported Rust version is 1.89. CI runs stable Rust on Linux, macOS, and Windows, plus a separate minimum-toolchain job. The toolchain file installs stable Rust with rustfmt and clippy. `.agents/setup` prepares the same tools and fetches locked dependencies in an Amp orb.

No throughput or peak-memory improvement over the PHP crawler is claimed yet. Compare release builds on the same representative sites and concurrency before choosing production defaults. SQLite storage bounds the in-memory frontier, not the entire process; the default memory store retains all discovered URLs. The implementation is Rust; the bundled SQLite dependency compiles SQLite's C implementation.

## License

MIT. See [LICENSE.md](LICENSE.md). This project does not contain copied Firecrawl code.
