---
title: Configuring the crawler
weight: 4
---

Configure scheduling and crawl policy with `Crawler::builder()`. Configure the built-in HTTP transport with `HttpFetcher::builder()` and pass it to `.fetcher(...)`. Configure discovery and Markdown with `HtmlExtractor` and pass it to `.extractor(...)`.

- [Concurrency & throttling](crawl-behavior.md)
- [Limits](setting-crawl-limits.md)
- [Extracting resources](extracting-resources.md)
- [Configuring requests](configuring-requests.md)
- [Response filtering](handling-responses.md)
- [Respecting robots.txt](respecting-robots-txt.md)

The defaults restrict discovery to the seed's exact hostname, use 10 concurrent page jobs, a 30-second request timeout, 2 retries, and a 2 MiB response-body limit. Robots rules are enabled. There is no page, depth, or elapsed-time limit unless you set one.

Builder methods consume and return the builder. Call `.build()?` to validate it, then `.crawl()` on a Tokio runtime to start the scheduler. Drain the event stream, including its `Finished` event, to observe failures and wait for checkpoint cleanup. Examples on these pages use the `spatie-crawler` Cargo package, imported as `spatie_crawler`.
