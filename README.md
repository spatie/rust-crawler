# Crawl the web using Rust

[![Latest version on crates.io](https://img.shields.io/crates/v/spatie-crawler.svg?style=flat-square)](https://crates.io/crates/spatie-crawler)
[![Tests](https://img.shields.io/github/actions/workflow/status/spatie/rust-crawler/ci.yml?branch=main&style=flat-square)](https://github.com/spatie/rust-crawler/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square)](https://github.com/spatie/rust-crawler/blob/main/LICENSE.md)
[![Total downloads](https://img.shields.io/crates/d/spatie-crawler.svg?style=flat-square)](https://crates.io/crates/spatie-crawler)

A native Rust web crawler with a builder API, a bounded async event stream, and an optional SQLite checkpoint. Inspired by the customizability of [spatie/crawler](https://github.com/spatie/crawler).

The Cargo package is `spatie-crawler`, the Rust import is `spatie_crawler`, and the executable is `rust-crawler`. This is a standalone project, not a PHP binding. No PHP or Node runtime is required. Optional JavaScript rendering controls an installed Chromium through native Rust CDP; Chromium is not bundled. There is no HTTP API server.

## Support us

[<img src="https://spatie.be/github-ad-image/crawler.jpg" alt="Support Spatie's open source work" width="419px" />](https://spatie.be/github-ad-click/crawler)

We invest a lot of resources into creating [best in class open source packages](https://spatie.be/open-source). You can support us by [buying one of our paid products](https://spatie.be/open-source/support-us).

We highly appreciate you sending us a postcard from your hometown, mentioning which of our package(s) you are using. You'll find our address on [our contact page](https://spatie.be/about-us). We publish all received postcards on [our virtual postcard wall](https://spatie.be/open-source/postcards).

## Installation

Requires [Rust](https://rustup.rs/) 1.89 or newer and a C compiler for bundled SQLite. Install the published library with Cargo:

```sh
cargo add spatie-crawler@0.2.1
```

Add Tokio to run the async examples:

```toml
[dependencies]
spatie-crawler = "0.2.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Install the command-line tool with `cargo install spatie-crawler --version 0.2.1 --locked`. To work from this checkout instead, run `cargo build --locked` and `cargo run --locked -- crawl https://example.com --limit 20 --depth 2`.

## Usage

Read the [documentation](docs/_index.md), organized like the PHP crawler's guide:

- [Installation & setup](docs/installation-setup.md)
- [Basic usage](docs/basic-usage/starting-your-first-crawl.md)
- [Configuring the crawler](docs/configuring-the-crawler/crawl-behavior.md)
- [Advanced usage](docs/advanced-usage/rendering-javascript.md)

The guide includes Rust examples, testing, checkpoint recovery and the differences from PHP. See [PARITY.md](PARITY.md) for the API mapping and safety differences.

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

Events are `Started`, `Page`, `Failed`, `Skipped`, `Discovered`, `MalformedUrl`, and `Finished`. Each carries progress. A page contains the original and final URL, lossless headers and body bytes, redirect chain, discovery information, extracted document, attempt count, stage timings and transport statistics. HTTP failures retain their response, including status and body. Request failures are events, not errors returned by `next()`. Check the final event for scheduler or storage failures too.

`page.body` is cheaply cloneable `bytes::Bytes`; `page.text()` borrows valid UTF-8 and replaces invalid sequences only when needed. `page.dom()` parses a queryable `scraper::Html` on demand. Retain that DOM if you need multiple queries. JSON bodies are strings for valid UTF-8 and `{"base64":"..."}` otherwise. Header values are arrays, preserving repeated and non-text values.

### Customize a crawl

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

Closure argument types are inferred. Request hooks run for page fetch attempts, including retries, but not robots.txt fetches. Multiple request and response hooks compose in registration order. Hooks cannot change a request's origin; rewritten paths are checked against robots again. The renderer receives the request from the successful fetch attempt, including hook mutations. Keep observers short and nonblocking. Use the async event stream for output or slow I/O; observers execute before an event is sent to that stream.

`on_will_crawl` observes each URL job before its first fetch, not each retry. `stop_when` inspects progress between completed jobs and stops gracefully with `FinishReason::Stopped`. For asynchronous application handling, implement `CrawlHandler` with `page(&mut Page)` and `failed(&mut CrawlFailure)`, then use `.handler(...)`. A page handler returns `PageAction::Continue`, `Skip(reason)` or `Stop`; a stopped page is still committed and emitted, with remaining work recoverable. Concurrency means other requests may already have started when a stop condition fires.

Configure basic authentication, seeded/shared cookie jars, default query parameters, connection timeouts, proxies and TLS through `HttpFetcher::builder()`. Explicit request authorization and existing URL query keys take precedence over transport defaults. Implement `FetchMiddleware::handle(request, next)` to wrap requests asynchronously, including cache short-circuiting. Middleware enters in registration order and unwinds in reverse. `FakeFetcher` and `FakeResponse` provide exact/wildcard routes, response/error sequences and recorded requests without network access.

Run the complete [customized example](examples/customized.rs), which combines these hooks with Markdown and SQLite:

```sh
cargo run --locked --example customized -- https://example.com
```

### Scope and identity

The default scope is the seed's exact hostname, not its origin. Scheme and port may differ. Use `include_subdomains(true)`, `match_www(true)`, or `allow_external_links(true)` to widen it. None disables network safeguards.

`include` and `exclude` take regular expressions tested against the full URL string. `include_glob`, `exclude_glob` and `always_crawl_glob` accept glob patterns instead. Patterns are not implicitly anchored beyond the glob's own matching rules. Exclusions win over inclusions; a custom `should_crawl` policy must also agree. `always_crawl` overrides host scope, include/exclude patterns, the custom policy, and robots.txt checks for matching URLs. It does not override depth, network, timeout, or body-size limits.

A missing seed scheme defaults to HTTPS; use `Crawler::builder_with_scheme(seed, "http")` to choose HTTP. `seed_urls(["/one", "/two"])` adds independent roots under the same scope and checkpoint. Combine it with `max_depth(0)` for a batch without following links. To batch unrelated hosts, also opt into `allow_external_links(true)`.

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

`HtmlExtractor` extracts links and metadata, including title, description, language, canonical URL and repeated Open Graph values. Malformed URL references are reported separately without suppressing the page. Markdown is opt-in and appears in `page.document.markdown`. Main-content selection uses HTML elements and selectors, not an AI service. Include/exclude selectors affect Markdown only; they do not narrow link discovery. Repeated selectors form unions. Invalid selectors return configuration errors.

The default discovers page links, including supported next/previous and alternate links, and resolves relative URLs against the document's base URL. Images, scripts, stylesheets, and Open Graph images are opt-in through `also_extract` or `extract_all`. Those discoveries enter the crawl frontier under the same scope and limits; they are not a separate asset-download API. Supported XML sitemap URL sets expose page locations; sitemap indexes expose `ResourceType::Sitemap` children. Sitemap nesting does not consume HTML link depth.

Enable `discover_sitemaps(true)` to add robots.txt `Sitemap` declarations and the conventional `/sitemap.xml`. Missing sitemap probes are skips. Set `map_only(true)` too for lightweight mapping: fetch roots and sitemap documents, but emit `Discovered` for target URLs without downloading those pages. Mapping proves discovery, not reachability or indexability. Without sitemap coverage it cannot discover links buried inside unfetched pages. Use a regular crawl when exhaustive link traversal is required.

Link-level `rel=nofollow` is excluded by default; `follow_nofollow(true)` overrides that extraction choice. With robots enabled, document-level meta robots and `X-Robots-Tag` nofollow prevent discovery scheduling, and noindex produces a `Skipped` event instead of a `Page`. Noindex pages can still contribute links and count in stored skip totals. The body is decoded as lossy UTF-8, not with automatic charset detection. Non-HTML/XML responses have an empty extracted document unless you supply an extractor.

### Extension traits

All extension implementations must be `Send + Sync`. Builder methods take owned implementations with a `'static` lifetime. Use shared state inside an implementation when needed.

| Trait | Builder method | Contract |
| --- | --- | --- |
| `CrawlPolicy` | `crawl_policy(policy)` | Synchronous `should_crawl(&Url) -> bool`. Use `should_crawl(closure)` for inferred closure arguments. Evaluated before enqueueing and again for resumed work. |
| `Fetcher` | `fetcher(fetcher)` | Async `fetch(FetchRequest) -> Result<FetchResponse>`. Replace transport for caching, authentication, or fixture data. Honor request headers, timeout, maximum bytes, and redirect policy. |
| `Renderer` | `renderer(renderer)` | Async `render(FetchRequest, FetchResponse) -> Result<FetchResponse>`, after a successful fetch and before extraction. Bring and manage your own browser or service. |
| `CrawlHandler` | `handler(handler)` | Async mutable page/failure handling before completion. Return a `PageAction` to continue, suppress a page or stop gracefully. |
| `Extractor` | `extractor(extractor)` | Synchronous `extract(&str, &Url, &str) -> Result<Document>`. Runs on Tokio's blocking pool. Return links and document robots flags as well as content. |
| `Throttle` | `throttle(throttle)` | Async `wait(&Url)` plus optional synchronous `observe(&Url, Option<u16>, Duration)`. Runs in addition to built-in per-origin pacing. |
| `CrawlStore` | `store(store)` | Async initialization, enqueue, claim, completion, recovery, counts and cumulative budgets. Completing a URL and enqueueing its discoveries must be atomic. One scheduler per store. |

Async trait implementations use `#[async_trait::async_trait]`; add `async-trait = "0.1"` when implementing them in another crate. Transport types are re-exported at the crate root, while `store::Outcome` and `store::StoreCounts` describe the store protocol. Errors use `spatie_crawler::Error` and `spatie_crawler::Result`.

There is no bundled browser installation, screenshot endpoint, or hosted scraping service. A renderer owns its lifecycle and network safeguards, including subresource requests. The scheduler limits concurrent renderer calls, applies a renderer deadline, and checks the returned body's size. A custom fetcher owns its network enforcement and should bound allocation while streaming; the scheduler enforces an async fetch deadline and checks the returned body size too. A blocking custom implementation cannot be preempted by an async deadline.

### JavaScript rendering

```rust,no_run
use spatie_crawler::{Crawler, NativeBrowserRenderer, RenderMode, RenderOptions};

fn javascript_crawler() -> spatie_crawler::Result<Crawler> {
    let renderer = NativeBrowserRenderer::trusted_network(2)?
        .options(RenderOptions {
            wait_for_selector: Some("main a".into()),
            ..RenderOptions::default()
        });
    Crawler::builder("https://example.com")?
        .renderer(renderer)
        .render_mode(RenderMode::Always)
        .build()
}
```

The native renderer reuses one Chromium process with bounded, isolated incognito contexts. Cookies and local storage do not carry across pages. Set `CHROME_PATH` or call `.executable(...)` to select Chromium. The OS sandbox stays enabled by default. Options include selector/expression waits, a post-load delay, initialization scripts and post-wait JavaScript. `RenderMode::Always` renders HTML responses, `Never` bypasses rendering, and `Auto` uses a conservative script/empty-body heuristic or challenge status. Auto is not a guarantee of detecting every JavaScript-dependent page. Registering a renderer defaults to Always unless you explicitly set a mode. Adapters retain the HTTP fetch's status and transfer statistics; rendering does not turn a failed HTTP response into a successful one.

**Native rendering is trusted-network-only.** Chromium subresources, scripts, frames, workers and WebSockets can reach its host network. Main-navigation policy interception is not an SSRF firewall. Captured HTML limits do not bound browser RAM or subresource downloads. Isolate Chromium's network at the OS/container boundary before using untrusted targets. This deliberately does not claim Firecrawl's guarded browser-proxy behavior.

`CloudflareRenderer::new(endpoint, token)` supports Cloudflare's `/content` response and compatible `{content,url}` gateways. Its network safety belongs to that service. Endpoint redirects are refused; credentials are not included in diagnostics.

### Checkpoints, cancellation, and output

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

`max_pages` and `time_limit` apply to this execution. `max_pages_total` and `time_limit_total` apply cumulatively across checkpoint resumes; when both are set, the tighter remaining budget wins. Attempt slots are reserved before concurrent work, preventing page-budget overshoot. Stored discovery/success/failure/attempt counts and `total_elapsed_ms` are cumulative; retry count and `elapsed_ms` describe the current execution. Elapsed time includes initialization and backpressure and is saved on graceful completion. A hard crash can lose elapsed time since the last completion; it does not refund persisted attempts.

**A durable frontier is not durable output.** Stores commit completion and discoveries before emitting page events. A crash can therefore leave a completed URL without an output event, and an interrupted in-flight fetch may run again. Neither events nor observers provide exactly-once delivery, output acknowledgements, or a durable page archive. Persist outputs separately; applications requiring atomic output delivery need their own storage protocol rather than treating JSONL as an acknowledged queue.

### Defaults and limits

| Setting | Default | Meaning |
| --- | --- | --- |
| `concurrency` | 10 | Maximum concurrent page-processing jobs, including waits and rendering. |
| `max_pages` | Unlimited | URL jobs in this execution, including failures, MIME and noindex skips, but excluding scope/depth/robots.txt refusals. Retries stay within one URL job. |
| `max_pages_total` | Unlimited | Persisted URL-attempt budget across executions. |
| `max_depth` | Unlimited | Seed depth is 0. At the maximum depth, fetch the page but do not schedule its discoveries. |
| `time_limit` / `time_limit_total` | Unlimited | Execution / cumulative elapsed budget, not a hard process-exit deadline or output-flush guarantee. |
| `request_timeout` | 30 seconds | Async fetch deadline; built-in HTTP includes redirects and body reads. Rendering gets a separate deadline of this duration. |
| `max_response_bytes` | 2 MiB | Built-in transport caps decompressed streamed body bytes; rendered output is checked too. |
| `event_buffer` | 8 | Bounded event queue. Slow consumers apply backpressure to scheduling. |
| `respect_robots` | `true` | robots.txt and document-level indexing/following directives. |
| `delay` | 0 | Minimum spacing between page request starts per origin; robots Crawl-delay may increase it. |
| `retries` | 2 | Extra tries for request errors, HTTP 429, and HTTP 5xx. |
| `retry_delay` | 500 ms | Multiplied by retry number; Retry-After seconds or HTTP dates can increase it. |
| `max_origins` | 1024 | Maximum distinct scheduled origins tracked for robots/pacing; exceeding it fails the crawl. |
| `user_agent` | `SpatieCrawler/0.1` | HTTP user agent and robots matching identity. |
| `allowed_mime_types` | Any | Optional exact MIME allowlist, ignoring case and content-type parameters. Applied after fetching/rendering. |

Concurrency, event buffer, response bytes, origins, and request timeout must be positive. Zero pages or depth is allowed. A zero page limit fetches nothing; depth zero permits only the seed. There is no total-frontier-size limit, and no global memory ceiling. Concurrent response bodies, parsed documents, renderer state, and queued events consume memory beyond the body-size limit. Already-running blocking extraction may outlive cancellation. A blocked consumer or observer can delay completion, including final-event delivery.

The built-in HTTP transport has a 10-hop redirect limit, a 10-second connect timeout within the overall request deadline, cookie storage, and TLS certificate verification. Configure these transport options through `HttpFetcher::builder()`. robots.txt is fetched separately per scheduled origin; robots requests are not page attempts or page output. Authentication/authorization failures and server/network errors while loading robots deny access; other HTTP 4xx responses do not impose robots rules. Robots rules and pacing apply to scheduled URLs, not intermediate HTTP redirect hops.

`AdaptiveThrottle::default()` adds latency-aware per-origin pacing, clamped to 50 ms through 5 seconds, with doubling on HTTP 429/5xx. `AdaptiveThrottle::new(min, max)` changes those bounds. Tracked origins are bounded; overflow origins share a conservative pacing lane. It composes with fixed delay and robots Crawl-delay.

Transfer statistics report total and redirect elapsed time, final remote socket, decoded downloaded body bytes, and GET upload-body bytes. DNS/TCP/TLS/exact wire-first-byte fields are `None` with the default reqwest transport, not fabricated zeroes. Download speed is decoded bytes divided by total elapsed time, not curl's wire-speed statistic. Detailed curl phase timings and exact request-wire byte counts are a remaining measurement difference from PHP; a custom fetcher can populate phase fields.

### Network safety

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

### CLI

```sh
# Stream crawl events as JSONL.
rust-crawler crawl https://example.com --limit 100 --depth 3 --concurrency 4

# Save events and persist the frontier. Run the same command to resume.
rust-crawler crawl https://example.com --checkpoint crawl.sqlite --markdown --out pages.jsonl

# One page, or URL discovery without page bodies.
rust-crawler scrape https://example.com
rust-crawler map https://example.com
rust-crawler map https://example.com --full

# Independent roots without following links; cumulative checkpoint budget.
rust-crawler crawl https://example.com --seed /docs --seed /about --depth 0 \
  --checkpoint crawl.sqlite --limit-total 100 --time-limit-total-secs 600

# Chromium rendering requires explicit acceptance of its networking model.
rust-crawler scrape https://example.com --browser always --trust-browser-network \
  --wait-for-selector 'main a' --markdown

# Filter URLs, identify the crawler, and bound requests.
rust-crawler crawl https://example.com --include '/docs' --exclude '/archive' \
  --delay-ms 250 --timeout-secs 20 --max-bytes 1048576 \
  --header 'Accept-Language:en' --user-agent 'DocumentationCrawler/0.1'
```

Run `cargo install --locked --path .` to install the binary from the checkout, or replace `rust-crawler` with `cargo run --locked --` in these commands. `crawl` emits JSONL events on stdout by default; diagnostics go to stderr. Use `--help` on each subcommand for its options. `--allow-private` enables private-network access for trusted local targets; `--ignore-robots` disables robots enforcement. Neither should be a default for crawling user-supplied URLs. A checkpoint does not make `--out` durable or exactly-once; manage output files independently when resuming.

## Testing

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --doc
RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps
```

`cargo test --doc` also checks the Rust examples throughout the [user guide](docs/_index.md). Network examples compile without contacting websites; the guide's fake-fetcher crawl also runs its assertions.

Tests use local fixture servers rather than public websites. The default suite needs no external service, browser, or API key. Run `cargo test --locked --test rendering -- --ignored` for the actual Chromium integration test; set `CHROME_PATH` if discovery cannot find it. Only in an already isolated container without sandbox support, set `RUST_CRAWLER_CHROME_NO_SANDBOX=1` for that test. Linux CI runs the Chromium test too. Cloudflare behavior is checked against local mock endpoints, not a live account. Shared discovery fixtures also run against the PHP reference during parity validation. Dependency fetching still needs network access on a cold cache. The minimum supported Rust version is 1.89. CI runs stable Rust on Linux, macOS, and Windows, plus a separate minimum-toolchain job. The toolchain file installs stable Rust with rustfmt and clippy. `.agents/setup` prepares the same tools and fetches locked dependencies in an Amp orb.

### Publishing a release

Pushing a `v*` tag starts [the release workflow](.github/workflows/release.yml). The tag must match the package version in `Cargo.toml`, and the tagged commit must be on `main`. The workflow runs the full CI matrix and verifies the packaged crate before publishing to crates.io. A failed check prevents publication. A branch push does not publish a release.

An owner must configure [Trusted Publishing on crates.io](https://crates.io/crates/spatie-crawler/settings) once, with these values:

- Repository owner: `spatie`
- Repository name: `rust-crawler`
- Workflow filename: `release.yml`
- Environment: leave empty

The workflow uses GitHub OIDC to get a short-lived publishing token. No crates.io API token needs to be stored in GitHub Secrets. See the [Trusted Publishing documentation](https://crates.io/docs/trusted-publishing).

To release, update `package.version` in `Cargo.toml` and run `cargo check --locked`. If Cargo reports that the lockfile needs updating, run `cargo check` to update `Cargo.lock`. Commit both files, push to `main`, and wait for CI to pass. Then create and push the matching tag, for example `v0.2.0`. Pushing that tag authorizes publication of that version; published crate versions cannot be overwritten.

### Initial performance measurement

A local Linux fixture with 1,000 HTML pages of about 68 KB each, up to ten links per page and concurrency 10 produced these medians over three alternating measured runs after one warmup each:

| Engine | Wall time | Peak process RSS |
| --- | --- | --- |
| Rust release build, memory store | 0.181 s | 14,328 KiB |
| PHP 8.4.27, Guzzle 7, array queue | 0.955 s | 48,756 KiB |

Both streamed the same 1,000 distinct URL identities and completed without failures. Robots, retries, rendering, Markdown and persistence were disabled in both; the fixture used plain HTTP without compression. RSS includes each crawler's runtime, but excludes the shared fixture server. This is a single synthetic static-site workload, not a production guarantee or a Firecrawl comparison. Network latency, rendering, content extraction, persistence and a much larger frontier need separate measurements.

The benchmark exposed unnecessary timer waits in zero-delay pacing; a virtual-time regression test checks that ready requests add no pacing time. SQLite storage bounds the in-memory frontier, not the entire process; the default memory store still retains discovered URL identities, but drops completed payload/provenance. The implementation is Rust; the bundled SQLite dependency compiles SQLite's C implementation.

## Changelog

See [CHANGELOG.md](https://github.com/spatie/rust-crawler/blob/main/CHANGELOG.md).

## Contributing

See [CONTRIBUTING.md](https://github.com/spatie/rust-crawler/blob/main/CONTRIBUTING.md) and the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).

Using an AI coding agent? Load Apollo's [rust-best-practices skill](https://github.com/apollographql/skills/tree/main/skills/rust-best-practices) when writing or reviewing code in this package.

## Security Vulnerabilities

Report vulnerabilities privately using the instructions in [SECURITY.md](https://github.com/spatie/rust-crawler/blob/main/SECURITY.md). Read [network safety](#network-safety) before crawling untrusted targets.

## Credits

- [Freek Van der Herten](https://github.com/freekmurze)
- [All contributors](https://github.com/spatie/rust-crawler/graphs/contributors)
- [PHP crawler contributors](https://github.com/spatie/crawler/graphs/contributors)

## License

MIT. See [LICENSE.md](LICENSE.md). This project does not contain copied Firecrawl code.
