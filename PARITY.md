# Rust crawler behavior reference

The [usage guide](https://spatie.be/docs/rust-crawler/v1/introduction) follows the PHP crawler's tasks. This reference records Rust-specific behavior and extension contracts that differ from PHP or need more detail than the examples.

## Installation and examples

Rust 1.89 or later and a C compiler for bundled SQLite are required. PHP, Node and a system OpenSSL installation are not required for HTTP crawling. Browser rendering needs an installed Chrome/Chromium or a remote service.

The Cargo package is `spatie-crawler`; Rust imports use `spatie_crawler`. Examples that use `async-trait`, `url`, `reqwest` or `scraper` directly mention the extra dependency you'll need. Tokio's `macros` and `rt-multi-thread` features run the async examples; signal handling also needs `signal`.

The examples use standard rustdoc hidden lines for a parameterless `main`, its `Ok(())` return and, for callbacks, draining the event stream. These lines are compiled by `cargo test --doc` but omitted from the website. Network examples use `no_run` to compile without contacting public sites; fake-fetcher examples also execute. No factory helper or extra application parameters are required.

`crawl()` starts the crawler on Tokio. Keep reading its events until `next()` returns `None`, even when using callbacks, so the crawl can finish. Results arrive in completion order. For asynchronous work such as saving pages to a database, handle events in the stream rather than a synchronous callback. Pages can be processed without retaining every response body.

The CLI's `crawl` and `scrape` commands emit JSONL events. `map` prints discovered URLs without fetching target pages by default. Add `--full` to traverse linked pages too. Diagnostics go to stderr. Run each subcommand with `--help` for its options.

For trusted local servers, private-network access requires `HttpFetcher::builder().allow_private_networks(true)` or `--allow-private` in the CLI. The networking restrictions below still apply.

## Crawling across requests

Use `SqliteStore` to save queued URLs and their processing state without PHP queue serialization. Each execution processes another batch of URLs. Reapply your configuration: the database stores crawl state, not headers, filters or renderer settings. A different seed is rejected. Execution and cumulative page/time limits can be combined.

Keep reading until the stream ends before reopening the checkpoint. If your request is about to time out, cancel early and let cleanup finish.

### Recovery and limits

On startup, unfinished claims return to the queue. Completed, failed, skipped and mapped URLs stay terminal and are not fetched again. New scope and depth settings apply to queued work; URLs refused on resume become terminal skips.

Attempt counts are saved before fetching, so interrupted attempts still consume the total page limit. Elapsed time includes initialization and output backpressure, but is saved during cleanup. A crash can lose elapsed time from the interrupted execution; it does not refund attempts.

### Exclusive access

Use only one scheduler per store, including stores passed through `shared_store`. `SqliteStore::open` takes an exclusive OS lease through a companion `.lock` file, but sharing an already open store does not prevent concurrent schedulers.

Release all store references before reopening or moving a checkpoint. Keep the database, WAL and related files together. Do not delete a lock file to bypass a live lease. Crashed processes release their OS leases automatically.

### Saving output

A checkpoint saves URL state, not page bodies or acknowledged output. Completion and new discoveries commit before the page, failure or mapping event is emitted. A crash between that commit and delivery can leave a completed URL with no saved result. Interrupted fetches can run again after recovery.

Neither the event stream, observers nor appending JSONL guarantees exactly-once output. Save results separately. If you need completion and result storage to commit atomically, you'll need a storage protocol that covers both; implementing a custom store alone does not provide it.

## Custom request handlers

`CrawlHandler::page` and `failed` run before the result is completed and emitted to the event stream. The `page` method receives a mutable page after extraction. You can change its discovered links; the crawler still applies scope and depth checks. Keep the page's URL identity unchanged.

Return one of these actions:

- `Continue`: complete the page and schedule its permitted discoveries, subject to robots directives.
- `Skip(reason)`: emit `Skipped` instead of the page and do not schedule its discoveries.
- `Stop`: complete and emit this page, save its discoveries, then stop with `FinishReason::Stopped`. Other unfinished requests are recovered for later.

An error returned by `page` becomes a page failure without invoking `failed` again. An error returned by `failed` stops the crawl with an error.

The `failed` method receives a mutable `CrawlFailure`. You can change error details before the `Failed` event is emitted, but cannot turn it into a successful page or request another retry. Use `failure.kind` to distinguish timeouts, connection errors and other failure types.

To wrap HTTP requests, use `FetchMiddleware`. For small synchronous request or response changes, use `configure_request` and `configure_response`. For logging without changing a result, use observers. For asynchronous output, consume the event stream. The checkpoint and delivery limitations above apply to handlers too.

## Extracting custom links

`Extractor::extract` receives response text, final URL and content type. Add invalid references to `Document::malformed_links` as `MalformedLink { url, error, resource_type, link_text }` rather than failing the whole page. The crawler adds parent URL and depth, then applies scope, limits, robots rules and deduplication before fetching discoveries.

The crawler runs extraction on Tokio's blocking pool. A replacement extractor should set `may_index`, `may_follow` and `is_sitemap` for its supported formats. `Document::default()` permits indexing and following. If you need the built-in metadata and HTML robots parsing too, delegate to `HtmlExtractor` before adding your links. The crawler applies `X-Robots-Tag` headers afterward.

### Sitemaps and mapping

`discover_sitemaps(true)` reads `Sitemap` declarations from the seed origin's robots.txt and probes `/sitemap.xml`. Neither is requested when the seed is outside the crawl scope. To start from a known sitemap, use its URL as the seed. The default extractor parses XML sitemap responses without extra setup; custom extractors need to preserve XML support.

Sitemap locations use `ResourceType::Sitemap`; page locations use `Link`. Nesting sitemaps does not increase HTML link depth. Normal scope and crawl limits apply. A 404 for a sitemap probe is a skip.

Combine sitemap discovery with `map_only(true)` to fetch roots and sitemap documents, then record their target URLs without fetching those targets. Enable both settings: `map_only(true)` alone does not discover sitemaps. The primary seed and additional `seed_urls` are still fetched. Mapped targets count in `progress.mapped`, not successes, and remain terminal in the store. Use a fresh store for a later content crawl.

Mapping finds URLs without establishing reachability or indexability. It cannot find links inside pages it does not fetch. Use a normal crawl for recursive link traversal.

## Graceful shutdown

The CLI handles Ctrl+C and SIGTERM on Unix and Ctrl+C on other platforms. The library does not install signal handlers. Enable Tokio's `signal` feature alongside `macros` and `rt-multi-thread` when handling signals in your application.

In a library application, call `crawl.cancel()` and keep reading until the stream ends. The crawler cancels pending async work, recovers unfinished claims and emits `Finished` with `FinishReason::Cancelled`, unless cleanup fails. It does not wait for every HTTP request to complete normally.

After cancellation, keep reading until `next()` returns `None`, not just until `Finished`. Slow output and observers can delay cleanup. Blocking extractors and backend operations can continue after cancellation; let cleanup finish before stopping the runtime or reopening the checkpoint.

To cancel from another task, clone `crawl.cancellation_token()` and call `token.cancel()` there. Dropping the stream requests cancellation too, but cannot wait for cleanup or return the final event.

Return `PageAction::Stop` from a custom handler to commit and emit the current page before stopping. You can also use `stop_when` to inspect progress between jobs. Both finish with `FinishReason::Stopped`; other unfinished claims are recovered for later.

After cleanup, reopen the checkpoint with the same seed and configuration to continue. SIGKILL and process crashes do not run cleanup. The checkpoint recovery and output-delivery limitations above apply.

## Rendering JavaScript

`NativeBrowserRenderer` requires Chrome or Chromium to be installed. No PHP or Node runtime is needed. Only use it in a trusted or network-isolated environment.

Set `CHROME_PATH` or call `.executable("/path/to/chromium")` to select an executable. Otherwise the renderer searches common Chromium names on `PATH`. The positive argument to `trusted_network` limits concurrent browser contexts, separately from crawler concurrency. One browser process is reused, with a fresh incognito context per render; cookies and local storage do not carry between pages.

You can also set `wait_for_selector` and `wait_for_expression` in `RenderOptions`. Rendering waits for `DOMContentLoaded`, then the selector, expression and post-load delay in that order. `initialization_script` runs before page scripts. `javascript` runs after the waits and before HTML capture. Only use trusted application code for these script options.

- `RenderMode::Always` invokes the renderer for responses with an empty content type or a `text/html` content type. This is the default mode when a renderer is registered. No mode renders a 3xx response.
- `RenderMode::Auto` uses a script/shell heuristic or HTTP challenge status to decide whether to render. It will miss some JavaScript-dependent pages.
- `RenderMode::Never` disables rendering. Without a registered renderer, no mode executes JavaScript.

Rendering gets a separate `request_timeout` deadline after fetching. The crawler checks the returned body size and URL policy before extraction. Rendering preserves the original HTTP status and transfer statistics; it does not turn an HTTP error into a success.

### Remote and custom renderers

`CloudflareRenderer` takes a full `/content` endpoint URL or compatible gateway and a token. The request contains `url`, `setExtraHTTPHeaders` and `gotoOptions.timeout`. The adapter accepts HTML in `content`, a string `result` or `result.content`, and checks a returned final URL when present. Endpoint redirects are refused. The rendering service must provide its own network isolation.

A custom renderer manages its browser or service lifecycle. Honor the request's timeout, size limit, headers and redirect policy, and update `final_url` and redirect history when navigation changes. Async deadlines cannot preempt blocking code.

### Browser safety

The HTTP fetcher's network safeguards do not protect browser requests. Scripts, frames, workers, WebSockets and subresources can reach the browser's host network. Main-page URL checks are not an SSRF firewall. Use OS/container network isolation before rendering untrusted sites, whether locally or through a remote service.

Keep Chromium's OS sandbox enabled. Use `.chromium_sandbox(false)` only inside an already isolated environment whose kernel cannot provide that sandbox, not as a general installation fix.

The HTML size limit bounds captured HTML, not browser RAM or subresource downloads. Custom renderers must bound their own allocations. The native renderer forwards request headers only to the original request's origin; a remote rendering service owns its credential and subresource policies.

## Using a custom crawl queue

Use the built-in `SqliteStore` for on-disk or resumable crawls. Use only one active scheduler per store; the checkpoint ownership and output-delivery contracts above apply.

Use `spatie_crawler::url_key` to apply the built-in normalization rules. The first discovery determines parent URL, link text, depth and resource type. With a depth limit, the scheduler starts deeper URLs only after every shallower job completes, so the built-in FIFO stores record the shortest path; a custom store should also claim URLs in insertion order. Keep terminal identities too, so rediscovery does not enqueue completed URLs again. Trailing slashes, query ordering and empty query strings remain significant, unlike the PHP queue.

### Required operations

The `CrawlStore` trait requires the following methods:

| Method | Contract |
| --- | --- |
| `initialize(seed)` | Bind the store to a normalized seed identity. Repeating that seed is allowed; a different seed must fail. |
| `enqueue(urls)` | Insert new identities as queued, preserving first-discovery payloads and ignoring duplicates in every state. |
| `claim()` | Atomically move the oldest queued URL to in-flight and return it, or return `None` when no queued URL exists. |
| `complete(url, outcome, discovered)` | Atomically make an in-flight URL terminal and enqueue its new discoveries. Reject completion of an unclaimed or already completed URL. |
| `recover()` | Return abandoned in-flight claims to queued state without losing payloads or terminal identities. Safe to repeat under exclusive scheduler ownership. |
| `counts()` | Report consistent discovered, queued, in-flight, succeeded, failed, skipped, and mapped totals. |
| `budget()` | Return cumulative `attempted` and `elapsed_ms` values. |
| `record_attempt()` | Persist one URL-job attempt before its first fetch, not once per retry. |
| `add_elapsed(duration)` | Add execution elapsed time to the persisted budget. |

`Outcome`, `StoreCounts` and `StoreBudget` live in `spatie_crawler::store`. Outcomes are `Succeeded`, `Failed`, `Skipped` or `Mapped`. Counts describe state: discovered URLs equal queued, in-flight and terminal URLs combined. The `counts()` method is used by the `Progress` object to report queue statistics.

### Durability and cancellation

Completion and discovery insertion must share one transaction, so a crash cannot save the parent without its children. Claims, deduplication, counts and budget updates also need atomic operations.

Cancellation can drop a store future while backend work is still running. Prevent late writes from racing with recovery: keep exclusive scheduler ownership and finish prior writes before recovery runs. The built-in SQLite store serializes blocking work through its connection.

Recovery runs at startup and during cleanup. Preserve recorded attempts and terminal URLs. `complete` receives discoveries and an outcome, not the page body.

Test duplicate URLs, invalid completions, all terminal outcomes, recovery, counts and cumulative limits. Reopen persistent storage after an interrupted claim and check that it can be claimed again. Reject different seeds and prevent concurrent schedulers. The repository's `tests/storage.rs` exercises these operations on both built-in stores.

## Configuring requests

Headers, request timeout and retries are configured on `Crawler::builder()`. Connection settings, cookies, query parameters and middleware are configured on `HttpFetcher::builder()`, passed to the crawler with `fetcher`.

### Headers, authentication and cookies

The configured user agent is used for robots.txt decisions too. `header("user-agent", ...)` updates both identities; changing it through a request hook does not update the configured robots identity. Repeated headers replace previous values with the same name. Invalid names or values make `build()` fail. Headers reach robots.txt requests too.

Basic authentication is configured on the transport; `bearer_token` sets an `Authorization: Bearer` header on the crawler. Explicit request authorization takes precedence over Basic authentication defaults. Like PHP, configured headers other than `User-Agent`, Basic authentication and default query parameters only go to the crawled site: the seed's host plus what `match_www` and `include_subdomains` admit, checked on every redirect hop and for robots.txt. `allow_external_links` does not widen this; `send_credentials_to_hosts` (PHP: `sendCredentialsToHosts`) names extra hosts. An `https` seed never sends them over `http`. `FetchRequest::credential_policy` carries this decision to transports.

`cookie(url, value)` takes the URL the cookie belongs to and a Set-Cookie string, including domain/path attributes. For shared cookies, pass an `Arc<reqwest::cookie::Jar>` to `cookie_jar`. Direct use of that type requires `reqwest = { version = "0.12", default-features = false, features = ["cookies"] }`. Jar entries follow reqwest's domain/path rules. `cookie` marks cookies for `https` URLs `Secure`, like PHP's `cookies()` on an https crawl. Like PHP's `LimitedCookieJar`, responses may store at most 50 cookies per domain, 3,000 in total, 50 per response and 4,096 bytes per cookie; the counts are kept per fetcher. Response cookies for single-label domains and common `co.uk`-style second levels are refused unless that is the request host, using PHP's heuristic rather than the full public suffix list. Keep credentials out of source control, output and logs.

### Query parameters

Default query parameters fill missing keys on each initial request. Existing keys, including duplicate and empty values, win. Repeated `query_parameters` calls replace defaults with the same key. Defaults only reach URLs the credential policy admits, including robots.txt, but are not reattached to redirects and do not rewrite the stored URL identity. Prefer headers over query-string secrets when supported.

### Timeouts and retries

`connect_timeout` bounds connection establishment. `request_timeout` covers the complete built-in fetch, including redirect hops and body reads. An optional renderer gets a separate deadline of the same duration.

The default retry policy allows two retries with a 500 ms base delay, increasing linearly to 1000 ms on the second retry. Set `retries(0)` to disable retries. Request errors, HTTP 429 and 5xx responses can be retried; body-size and extraction errors are not. A valid `Retry-After` in seconds or HTTP-date form can increase the wait. Per-origin pacing also applies to each attempt. Robots.txt fetches do not use this page retry loop.

`retry_backoff` receives the retry number starting at 1 in a synchronous `Send + Sync + 'static` closure. `Retry-After` remains a lower bound. Calling `retry_delay` after `retry_backoff` restores linear pacing; calling `retry_backoff` last selects the closure. A crawl-wide time limit can cancel the wait.

### Hooks, middleware and custom transports

Synchronous hooks compose in registration order. Request hooks run for page attempts, including retries, but not robots.txt. They may rewrite a URL within its original origin and crawl policy; rewritten paths are checked against robots again. The renderer receives the successful fetch attempt's request, including hook mutations.

`configure_response` runs after fetching/rendering and before extraction. Hooks may replace headers or body; the body-size limit is checked again afterward.

`FetchMiddleware` wraps a complete transport fetch, including redirects and body download. It may await work or return a cached response without calling `next`. Middleware enters in registration order and unwinds in reverse. It wraps robots.txt too, but does not run separately for each redirect hop. Unlike Guzzle, middleware has no name argument. Register logging before caching if logging should wrap cached responses too.

Implement `Fetcher` to replace the transport. There is no raw reqwest client injection or untyped client-option map. Custom fetchers and cached middleware own their response validity and network safeguards; see network safety below.

### Redirects and streaming

The default redirect cap is 10. Setting `max_redirects(0)` refuses the first redirect instead of returning its 3xx response as an unfollowed page.

The built-in transport reads bodies in chunks with a decompressed-size cap, then retains the accepted body as bytes. There is no separate streaming toggle or streaming-body event API.

### Network safety

The built-in HTTP transport refuses private and loopback destinations by default. For trusted internal sites, opt in with `HttpFetcher::builder().allow_private_networks(true)`. Even then, link-local, unspecified, multicast and selected metadata/reserved destinations remain blocked. DNS and IP checks apply to each redirect target unless delegated to an explicit proxy. These controls are not an isolation boundary for arbitrary hostile workloads.

Environment proxy settings are disabled. An explicit proxy requires `allow_private_networks(true)` and delegates destination and DNS enforcement to the proxy owner. Only use a proxy that enforces your workload's restrictions. TLS certificate verification is enabled by default; keep it enabled outside trusted test environments.

Redirect targets must pass crawl policy. Robots access decisions and per-origin pacing apply to scheduled URLs, not intermediate redirect hops. Redirects do not first fetch the target origin's robots.txt or wait for its pacing lane. Robots.txt redirects must stay within their original origin.

Authentication defaults and configured headers only go to the crawled site, checked on every fetch and redirect hop, including robots.txt. Standard `Authorization`, `Cookie` and `Proxy-Authorization` headers are also stripped on cross-origin redirects. Cookie-jar entries follow their own domain/path rules. Embedded URL credentials are rejected; use the authentication APIs instead.

Custom fetchers and middleware returning cached responses must honor `FetchRequest` headers, timeout, redirect policy, credential policy, `body_policy` and maximum bytes. Bound allocation while streaming. The scheduler adds an asynchronous deadline and checks returned body size, but cannot preempt blocking code or undo allocations already made. Browser traffic needs separate isolation; see [browser safety](#browser-safety).

## Crawl behavior

Concurrency must be positive. It bounds page-processing jobs, including pacing waits, retries, rendering and extraction. Results arrive in completion order, not discovery order.

`event_buffer(8)` is the default bounded event-channel capacity. Slow consumers apply backpressure to scheduling. Synchronous `on_event` observers run before events enter that channel, so keep them short and nonblocking.

These bounds are not a global memory ceiling. Concurrent bodies, parsed documents, browser state and queued events consume memory. `MemoryStore` also retains discovered URL identities. Use `SqliteStore` for an on-disk frontier, plus response and crawl limits.

### Pacing

An origin includes scheme, hostname and port. Origins have independent pacing. The first request does not wait for the fixed `delay`. With robots enabled, `Crawl-delay` can increase the interval; a shorter explicit delay cannot override it. Pacing runs before retries too. Robots requests are separate, and intermediate redirect hops do not use the target origin's pacing lane.

A `Throttle` runs in addition to `delay` and robots `Crawl-delay`, not instead of them. There is no separate `FixedDelayThrottle` type; use `delay` for a fixed interval. A custom throttle must coordinate concurrent jobs itself if it needs to space their start times. Do not use blocking thread sleeps in its async `wait` method.

`AdaptiveThrottle` uses an exponential moving average, `(current delay + latency) / 2`, clamped to its bounds. HTTP 429 and 5xx double the delay instead, with a minimum of 1 ms before clamping. Default bounds are 50 ms and 5 seconds. Observations include failed fetches and retries, but not rendering or extraction time.

Adaptive starts are coordinated per origin, including an initial delay. New observations affect the next wait. By default, 1024 origins have dedicated state; extra origins share a lane. `with_origin_capacity` changes this positive capacity. Invalid delay bounds are rejected. Separately, `max_origins(1024)` limits scheduled origins; exceeding it fails the crawl.

### Host scope

Default scope is the seed's exact hostname, not its origin. Other schemes and ports on that hostname can be in scope. Subdomains and the `www` variant are not included automatically. `include_subdomains`, `match_www` and `allow_external_links` widen scope without disabling network safeguards. Review credential exposure before widening it.

## Extracting resources

Configure optional resource extraction on `HtmlExtractor` and pass it to the crawler with `extractor`. `ResourceType::Link` is always enabled. It covers `<a href>`, `<area href>`, next/previous links, hreflang links and alternate HTML links. `OpenGraphImage` covers supported `og:image`, `og:image:url`, `og:image:secure_url`, `twitter:image` and `twitter:image:src` properties/names. `Sitemap` covers child sitemap locations in supported XML sitemap indexes.

`all_resource_types` enables all optional HTML asset types, not every possible browser subresource. CSS imports and image `srcset` candidates are not discovered. Assets share the frontier's host scope, deduplication, robots checks and crawl limits. CDN assets may be outside the default scope. Enabling extraction does not bypass MIME filtering.

The first discovery determines `CrawlUrl::resource_type`. Successful pages expose `page.discovered.resource_type`; failures expose `url.resource_type`. `page.document.links` describes resources extracted from that response. Deduplication is by URL identity, not resource type. Broken-image 404s produce `Failed`, whose response retains status and body; transport failures have no response. Rust has no `foundUrls()` method; collect events instead.

Links and resources respect a valid `<base href>`; otherwise they resolve against the final response URL. Because every relative reference repeats the base URL, at most 8 MiB of resolved URLs are extracted from one document; later links and resources are ignored.

### Malformed URLs

Malformed references produce separate `MalformedUrl` events and do not suppress the containing page. They also appear in `document.malformed_links`. Within one document they deduplicate by raw URL and resource type, preserving the first link text. An anchor and an image with the same invalid URL produce two records. Only enabled types are reported. Anchor text is whitespace-normalized and capped at 512 characters, and excludes the text of nested links, like PHP; resources have no link text.

Malformed references increment `Progress::malformed`, not network attempts or failed fetches, and are never enqueued. With robots enabled, document-level nofollow suppresses these events. Non-HTTP references are not crawl targets.

### Formats, metadata and Markdown

The default extractor parses supported XML sitemap URL sets/indexes as well as HTML. Other types produce an empty `Document` unless registered as additional parsing MIME types or handled by a custom extractor. Text uses UTF-8 with replacement for invalid sequences, without charset detection.

`page.document.metadata` includes optional title, description, language and canonical URL, plus an `open_graph` map of value vectors. Repeated Open Graph values are preserved. `document.title` and `document.description` expose those values directly. Metadata extraction is independent of Markdown selection.

Markdown appears in `page.document.markdown` only when enabled. `only_main_content(true)` removes common navigation/surrounding elements, prefers main/article containers and falls back to the body. Include selectors choose Markdown roots; exclude selectors remove elements. Repeated selectors form unions; invalid selectors return configuration errors. They affect Markdown only, not discovery or metadata. Links outside the selection can still be crawled.

## Handling responses

### Response size and prefix mode

The default 2 MiB limit counts decompressed bytes. `ResponseBodyPolicy::Reject` produces `Failed` with `Error::ResponseTooLarge`, without retrying or emitting a successful empty body.

`Prefix` stops reading at the cap, including chunked responses, without waiting for EOF or draining the rest. A body exactly at the cap is indistinguishable from a truncated body. Status, headers and redirects are unchanged; `Content-Length` can exceed retained length. HTTP errors and read errors before the cap still fail.

Extraction and response hooks see only the retained prefix. A cut may split UTF-8 or HTML; normal lossy decoding/parsing applies. Truncated XML can fail extraction. Downloaded bytes can exceed retained bytes.

The scheduler applies body policy to custom-fetcher bodies and again after rendering/hooks. `FakeFetcher` honors it too. Custom transports receive `body_policy` and `max_bytes`. Built-in browser renderers still reject oversized captured HTML in prefix mode. The cap is per response, not total process or browser memory.

### MIME filtering

MIME filtering happens after fetching, optional rendering and response hooks. Unlike PHP, it does not avoid body downloads or save bandwidth. A disallowed MIME type produces `Skipped` with reason `"MIME type"`, not an empty `Page`; extraction is skipped, but the job counts toward page budgets. HTTP errors fail before filtering.

The allowlist matches exact media types case-insensitively, ignoring response parameters. Wildcards are unsupported. An empty list disables filtering; a missing Content-Type does not match a nonempty list of ordinary types.

The allowlist is separate from extraction types. `HtmlExtractor` parses HTML/XHTML, supported XML sitemaps and responses with no media type. A response with no media type that starts with an XML declaration is parsed as XML, like PHP, so CDATA text never becomes links. For HTML served as `text/plain`, use `also_parse_mime_type("text/plain")`. Register bare types without parameters; matching ignores case and response parameters. Other types have empty extracted documents. Include XML types in a response allowlist to process sitemaps.

To retain successful images, scripts and stylesheets, leave the allowlist empty. Their `Page` events retain status, body and discovery data without parsing those assets as HTML.

<a id="respecting-robots-txt"></a>

## Respecting robots.txt

The `texting_robots` crate parses robots rules using the configured user agent. `respect_robots(false)` disables robots.txt access decisions and document-level noindex/nofollow enforcement, not link-level `rel="nofollow"` rejection. That has its own `follow_nofollow` option. Sitemap discovery can still fetch robots.txt when enforcement is disabled.

`follow_nofollow(true)` enables link-level extraction only. With robots enabled, meta robots or `X-Robots-Tag` nofollow still prevents scheduling the page's discoveries.

### Fetching and overrides

Robots.txt is cached per scheduled origin for each execution. It uses the configured transport, headers, timeout and body cap, not crawler request hooks or page retries. Transport middleware wraps it. Robots fetches emit no page events and consume no page attempts. Path include/exclude filters do not prevent fetching robots.txt.

HTTP 401, 403, 5xx and network/body-size/deadline errors deny access. Other 4xx responses impose no rules. A matching `Crawl-delay` can increase pacing up to one day. Intermediate page redirects are not covered by robots checks.

`always_crawl` and `always_crawl_glob` bypass robots.txt, host scope and include/exclude policy, but not document robots directives, depth, timeouts, body-size or network safeguards. Use these overrides deliberately.

### Indexing and following

`page.document.may_index` and `may_follow` show document flags before enforcement. Meta robots and repeated `X-Robots-Tag` headers can set noindex/nofollow; `none` sets both.

With robots enabled, noindex produces `Skipped` with reason `"noindex"` after fetching and consumes a page attempt. Unless following is also forbidden, the page can contribute links. Document-level nofollow prevents discovery scheduling without failing the request. A robots.txt refusal produces `Skipped` with reason `"robots.txt"` before fetching and consumes no page attempt.

## Setting crawl limits

Pages at the maximum depth are fetched, but their discoveries are not scheduled. Sitemap discoveries preserve depth rather than adding an HTML-link level; discovery scheduling still stops at maximum depth. First discovery wins deduplication. With a depth limit, deeper jobs wait for every shallower job to complete, like PHP, so the recorded depth is the shortest path even with concurrency. URLs longer than 8192 bytes are refused by crawl policy, as discoveries, seeds and redirect targets.

Execution and cumulative page/time limits default to unlimited. When combined, the tighter remaining budget wins. Zero pages is valid and fetches nothing. Reaching a limit with work remaining emits `PageLimit` or `TimeLimit` in `Finished`; also inspect its `error` for scheduler/storage failures.

Page budgets count URL jobs, including HTTP/transport failures, MIME skips and noindex skips. Retries stay within one job. Scope, depth and robots refusals before fetching consume no attempt; neither do robots requests. Attempt slots are reserved before concurrent work to prevent overshoot. Once attempted plus queued URLs reach `max_pages_total`, further discoveries are not queued, and an exhausted total budget finishes with `PageLimit` even with an empty queue.

The total limit requires reusing the same store. Reopen a checkpoint only after the previous stream ends, using the same seed and desired configuration. Never run crawls concurrently against the same shared store. Examples combining limits assume a fresh checkpoint and enough discoverable URLs.

`Progress::elapsed_ms` covers the current execution; `total_elapsed_ms` includes prior executions. Time includes initialization and output backpressure. Checkpoint cleanup saves elapsed time, so a crash can lose time from the interrupted execution but not already recorded attempts.

Time limits stop scheduling and recover claims, not necessarily the process or output at that instant. Blocked observers/consumers can delay completion. Running blocking extraction can outlive cancellation. Keep draining the stream. Request timeouts bound individual async fetch/renderer calls; body limits bound individual responses. Neither these nor the event buffer are a global memory bound, and there is no total frontier-size limit.

## Starting your first crawl

The default concurrency is 10; scope is the same hostname and robots rules are respected. Page and depth limits default to unlimited. Results arrive in completion order. `crawl()` starts the scheduler on Tokio; consume events until `next()` returns `None`, including after cancellation, so cleanup can finish.

| Event | Meaning |
| --- | --- |
| `Started` | The store has initialized and scheduling is starting. |
| `Page` | A fetched, extracted page is available. |
| `Failed` | A URL job failed after applicable retries; HTTP failures retain a response. |
| `Skipped` | A URL was refused or page output was suppressed; inspect `reason`. |
| `Discovered` | A mapping crawl found a target URL without downloading it. |
| `MalformedUrl` | A page contained an invalid URL reference. |
| `Finished` | Scheduling has stopped; inspect the finish reason and optional error. |

Each event includes a `Progress` snapshot. For async output, handle events in the stream instead of a synchronous callback. The checkpoint/output-delivery limitations apply to both.

## Collecting URLs

The URL-collection example collects successful `CrawlUrl` values, unlike PHP's `foundUrls()` result. Each value has `url`, `found_on`, `link_text`, `depth` and `resource_type`. Collect `page.status` and `page.final_url` separately if needed. Handle `Failed` to include broken URLs. Registered observers still run during collection. Store URL-normalization rules determine deduplication.

Mapping fetches roots and sitemap documents and emits unfetched targets as `Discovered` events. It proves discovery, not reachability or indexability, and cannot find links buried in unfetched pages. The CLI's `map --full` uses full traversal instead.

Use `.seed_urls(["/about", "/contact"]).max_depth(0)` to fetch the primary seed and extra roots without following links. Relative roots resolve against the seed and obey its scope. Explicitly allow external links for unrelated hosts.

## Filtering URLs

Same-host scope does not restrict schemes or ports and does not disable network checks. Review credential handling before widening scope. A filter closure runs alongside built-in scope checks, must be `Send + Sync + 'static`, and can use `move` with owned configuration.

Policies are synchronous; do not block on network/database calls. Scope and policy are checked before enqueueing and again on resumed work. The built-in transport checks redirect destinations too.

`include`, `exclude` and `always_crawl` accept regular expressions; their `_glob` variants accept globs. Patterns match the full URL string, and invalid patterns make `build()` fail. Patterns, robots rules and policies see the normalized URL, with percent-encoded unreserved characters decoded. When includes exist, at least one must match. Exclusions win over includes, and custom policy must agree, unless an always-crawl rule matches. Always-crawl overrides do not bypass depth, body-size, timeout or network limits, or document robots directives.

## Handling crawl responses

`CrawlEvent::Page` contains the `Page`. Its `body` holds bytes; cloning shares that allocation. `text()` decodes UTF-8 with replacement for invalid sequences and does not detect other encodings. Headers use reqwest's `HeaderMap`; use `get_all` for repeated values. JSON serialization preserves non-UTF-8 bodies in a `base64` object, and retains repeated/non-text headers.

### Transfer statistics

| Field | Meaning |
| --- | --- |
| `page.statistics.total_ms` | Total HTTP transfer time |
| `page.statistics.redirect_ms` | Time spent on redirects |
| `page.statistics.remote_addr` | Final remote socket address, when available |
| `page.statistics.downloaded_bytes` | Decompressed bytes read from the HTTP stream |
| `page.statistics.uploaded_bytes` | GET-body bytes sent; zero with the default transport |
| `page.timings.fetch_ms` | Fetch time across attempts, excluding pacing/retry waits |
| `page.timings.render_ms` | Rendering duration |
| `page.timings.extract_ms` | Extraction duration |

`download_bytes_per_second()` divides downloaded bytes by total transfer time, returning `None` when elapsed milliseconds are zero. Read bytes may exceed retained body length in prefix mode; they are not compressed wire bytes or the full original response size.

Timing fields use milliseconds, with unavailable statistics represented by `None`. The default reqwest transport does not expose exact DNS, TCP, TLS or first-byte phases: `dns_ms`, `connect_ms`, `tls_ms` and `ttfb_ms` are `None`, not zero-duration measurements. Exact request-wire size is unavailable too. A custom fetcher may supply phase timings. Fakes use default statistics, not PHP's `null` statistics object. Rendering preserves original HTTP status/statistics and records render time separately.

### Redirects and DOM queries

`redirects` lists visited destinations in order, including the final URL but not the original. It is empty without redirects. The default cap is 10; network and policy checks still apply.

`dom()` returns `scraper::Html`. Direct use needs `scraper = "0.24"`. Keep the parsed DOM for multiple queries instead of reparsing. Common metadata and links already exist in `page.document`.

### Failure kinds

HTTP 4xx/5xx responses produce `Failed` after applicable retries. Their optional `response` retains status, headers, body, redirects and statistics. Transport failures have no response. Match `FailureKind`, not error text:

| Kind | Meaning |
| --- | --- |
| `Timeout` | Request/renderer timeout, including connection and body timeouts |
| `Connection` | Connection establishment failed, including reqwest DNS/TLS errors |
| `Http` | HTTP error status; inspect `response.status` |
| `Policy` | URL, network or redirect rejection, including redirect-hop limits |
| `ResponseTooLarge` | Body rejected by a byte limit |
| `Extraction`, `Rendering` | Errors from those stages |
| `Configuration`, `Storage` | Extension or per-job storage errors |
| `Unknown` | Unclassified errors, including custom `Error::Request(String)` and older serialized failures |

A connection timeout is `Timeout`; a blocked destination is `Policy`. Custom fetchers may return typed errors too. `FakeResponse::error` produces `Unknown`.

Failures retain `url.found_on`, `link_text` and `resource_type`; the application decides which to report. Crawl-wide time limits emit `Finished` with `TimeLimit`, not failures for cancelled requests. Inspect the final event's optional `error` for scheduler/storage failures.

## Testing

`FakeFetcher` replaces the transport with registered responses. Requests use parsed URLs: `https://example.com` becomes `https://example.com/`. Literal routes therefore need the trailing slash. Query ordering matters. `*` matches wildcards; the first registered route wins. Unmatched/exhausted routes return errors, never real HTTP requests.

Disable robots checks in a fake crawl or register its `/robots.txt`. A 404 there means no restrictions. `FakeResponse::html()` supplies status 200 and HTML content type; `new()` supplies no content type. `header()` appends. A `route` repeats its response; `sequence` consumes an entry per fetch. Disable retries or supply enough entries for failure tests. Clones share routes/request records; `fake.requests()` exposes them.

Fakes do not simulate cookies, redirects or DNS enforcement; use local HTTP fixture servers. In application tests, use `#[tokio::test] async fn ...` instead of the examples' hidden standalone `main`. The executable examples assert URL collection, statuses, depth limits and finish reasons.

## Tracking progress

Every event contains a `Progress` snapshot:

| Field | Meaning |
| --- | --- |
| `discovered` | URLs accepted into the store |
| `queued` | URLs waiting for work |
| `in_flight` | Claimed URL jobs |
| `succeeded` / `failed` / `skipped` | Stored terminal outcomes |
| `attempted` | URL jobs started, excluding retries |
| `retries` | Extra fetch attempts in this execution |
| `mapped` | Stored mapping discoveries not fetched as pages |
| `malformed` | Invalid references reported in this execution, not fetch failures |
| `elapsed_ms` | Elapsed time in this execution |
| `total_elapsed_ms` | Persisted elapsed time plus the current execution |

Stored counts survive resumes. `retries`, `malformed` and `elapsed_ms` cover the current execution. Scope refusals may emit `Skipped` without a stored outcome. A fetched noindex page is a stored skip but may still contribute links.

| Finish reason | Meaning |
| --- | --- |
| `Completed` | No work remains |
| `PageLimit` | An execution or cumulative page budget was reached |
| `TimeLimit` | An execution or cumulative time budget was reached |
| `Stopped` | A handler or `stop_when` requested a stop |
| `Cancelled` | The cancellation token was cancelled |
| `Failed` | The scheduler/store failed; inspect `error` |

`Completed` does not mean every URL succeeded; check `progress.failed`. Limits/stops may leave work for later checkpoint executions.

### Metrics and logs

`Progress::prometheus()` returns a text snapshot with fixed `crawler_*` gauge names and no URL labels. `crawler_elapsed_seconds` covers the current execution. Serve the latest snapshot from your own metrics endpoint; the library starts no server.

The CLI can write a final snapshot file at completion, not a live endpoint. `RUST_LOG` filters structured stderr diagnostics. Protect logs/output; URLs and content may contain secrets.

## Using observers

Observers are closures registered with `on_event`, not PHP subclasses. They run in registration order before the event enters the stream. Callbacks must be `Send + Sync + 'static`; use `move` and `Arc` for shared application state. Slow/blocking callbacks delay crawling and cancellation.

Successful events include progress and response/discovery data. Failed events include parent, link text and resource type, plus response statistics for HTTP failures. `on_will_crawl` runs once before a URL's first fetch, not each retry.

Use the async event stream for database/file output. To modify pages before completion, use a custom handler. Neither observers nor the stream acknowledge durable output; see the checkpoint contract above.
