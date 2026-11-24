use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use spatie_crawler::{
    Crawl, CrawlEvent, CrawlFailure, CrawlHandler, CrawlStore, Crawler, Error, FailureKind,
    FakeFetcher, FakeResponse, FetchRequest, FetchResponse, Fetcher, FinishReason, HtmlExtractor,
    Page, PageAction, Progress, ResourceType, ResponseBodyPolicy, SqliteStore,
};

async fn events(mut crawl: Crawl) -> Vec<CrawlEvent> {
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(5), crawl.next())
        .await
        .unwrap()
    {
        events.push(event);
    }
    assert!(
        matches!(
            events.last(),
            Some(CrawlEvent::Finished { error: None, .. })
        ),
        "{events:?}"
    );
    events
}

fn finished(events: &[CrawlEvent]) -> (FinishReason, &Progress) {
    match events.last().unwrap() {
        CrawlEvent::Finished {
            reason, progress, ..
        } => (*reason, progress),
        _ => panic!("no final event"),
    }
}

fn fixture() -> FakeFetcher {
    FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::html(
                "<a href='/a'>A</a><a href='/b'>B</a><a href='/c'>C</a><a href='/d'>D</a>",
            ),
        )
        .route("https://example.test/*", FakeResponse::html("done"))
}

#[tokio::test]
async fn robots_refusal_on_retry_does_not_refund_a_page_attempt() {
    let fetcher = FakeFetcher::new()
        .route(
            "https://example.test/robots.txt",
            FakeResponse::new("User-agent: *\nDisallow: /private"),
        )
        .route("https://example.test/", FakeResponse::new("").status(503))
        .route("https://example.test/other", FakeResponse::html("other"));
    let mut requests = 0;
    let calls = Arc::new(Mutex::new(0));
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .seed_urls(["/other"])
            .fetcher(fetcher.clone())
            .concurrency(1)
            .max_pages(1)
            .retry_delay(Duration::ZERO)
            .configure_request(move |request| {
                let mut calls = calls.lock().unwrap();
                if *calls == 1 {
                    request.url.set_path("/private");
                }
                *calls += 1;
                Ok(())
            })
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let (reason, progress) = finished(&result);
    assert_eq!(reason, FinishReason::PageLimit);
    assert_eq!(progress.attempted, 1);
    assert_eq!(progress.queued, 1);
    for request in fetcher.requests() {
        assert_ne!(request.url.path(), "/other");
        requests += usize::from(request.url.path() != "/robots.txt");
    }
    assert_eq!(requests, 1);
}

#[tokio::test]
async fn skipped_responses_retain_retry_counts() {
    for skipped_by_handler in [false, true] {
        let fetcher = FakeFetcher::new().sequence(
            "https://example.test/",
            [
                FakeResponse::new("").status(503),
                FakeResponse::new("").status(503),
                FakeResponse::html("done"),
            ],
        );
        struct Skip;
        #[async_trait]
        impl CrawlHandler for Skip {
            async fn page(&self, _: &mut Page) -> spatie_crawler::Result<PageAction> {
                Ok(PageAction::Skip("application policy".into()))
            }
        }
        let mut builder = Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fetcher)
            .retry_delay(Duration::ZERO);
        builder = if skipped_by_handler {
            builder.handler(Skip)
        } else {
            builder.allowed_mime_types(["image/png"])
        };
        let result = events(builder.build().unwrap().crawl()).await;
        let (_, progress) = finished(&result);
        assert_eq!(progress.skipped, 1);
        assert_eq!(progress.attempted, 1);
        assert_eq!(progress.retries, 2);
    }
}

#[tokio::test]
async fn total_and_execution_page_budgets_survive_reopen_without_concurrency_overshoot() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("crawl.sqlite");
    for (execution, expected, expected_requests) in [(0, 2, 2), (1, 3, 1), (2, 3, 0)] {
        let fetcher = fixture();
        let result = events(
            Crawler::builder("example.test")
                .unwrap()
                .respect_robots(false)
                .fetcher(fetcher.clone())
                .concurrency(8)
                .max_pages(2)
                .max_pages_total(3)
                .store(SqliteStore::open(&database).unwrap())
                .build()
                .unwrap()
                .crawl(),
        )
        .await;
        let (reason, progress) = finished(&result);
        assert_eq!(reason, FinishReason::PageLimit, "execution {execution}");
        assert_eq!(progress.attempted, expected);
        assert_eq!(progress.succeeded, expected);
        assert_eq!(fetcher.requests().len(), expected_requests);
        assert_eq!(progress.in_flight, 0);
    }
}

#[tokio::test]
async fn persisted_elapsed_budget_stops_before_fetch_and_can_be_increased_on_resume() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("crawl.sqlite");
    {
        let store = SqliteStore::open(&database).unwrap();
        store.initialize("https://example.test/").await.unwrap();
        store.add_elapsed(Duration::from_secs(10)).await.unwrap();
    }
    let fetcher = fixture();
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fetcher.clone())
            .time_limit_total(Duration::from_secs(9))
            .store(SqliteStore::open(&database).unwrap())
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let (reason, progress) = finished(&result);
    assert_eq!(reason, FinishReason::TimeLimit);
    assert!(progress.total_elapsed_ms >= 10_000);
    assert_eq!(progress.queued, 1);
    assert!(fetcher.requests().is_empty());
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fetcher.clone())
            .time_limit_total(Duration::from_secs(30))
            .store(SqliteStore::open(&database).unwrap())
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(finished(&result).0, FinishReason::Completed);
    assert_eq!(fetcher.requests().len(), 5);
}

#[tokio::test]
async fn stop_callback_and_lifecycle_hooks_leave_an_exact_resumable_frontier() {
    let lifecycle = Arc::new(Mutex::new(Vec::new()));
    let will = lifecycle.clone();
    let completed = lifecycle.clone();
    let fetcher = fixture();
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fetcher.clone())
            .concurrency(1)
            .on_will_crawl(move |url| {
                will.lock()
                    .unwrap()
                    .push(format!("will:{}", url.url.path()))
            })
            .on_event(move |event| {
                if let CrawlEvent::Page { page, .. } = event {
                    completed
                        .lock()
                        .unwrap()
                        .push(format!("page:{}", page.url.path()));
                }
            })
            .stop_when(|progress| progress.succeeded == 2)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let (reason, progress) = finished(&result);
    assert_eq!(reason, FinishReason::Stopped);
    assert_eq!(
        (progress.succeeded, progress.queued, progress.in_flight),
        (2, 3, 0)
    );
    assert_eq!(fetcher.requests().len(), 2);
    assert_eq!(
        *lifecycle.lock().unwrap(),
        ["will:/", "page:/", "will:/a", "page:/a"]
    );
}

#[tokio::test]
async fn batch_roots_and_composed_request_response_hooks_apply_without_following_links() {
    let fetcher = fixture();
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .seed_urls(["/a", "/b", "/a#duplicate"])
            .max_depth(0)
            .fetcher(fetcher.clone())
            .configure_request(|request| {
                request.headers.insert("x-first", "first".parse().unwrap());
                Ok(())
            })
            .configure_request(|request| {
                request
                    .headers
                    .insert("x-second", "second".parse().unwrap());
                Ok(())
            })
            .configure_response(|response| {
                response.body = "<h1>Changed</h1>".into();
                Ok(())
            })
            .configure_response(|response| {
                response
                    .headers
                    .insert("x-processed", "yes".parse().unwrap());
                Ok(())
            })
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let pages: Vec<_> = result
        .iter()
        .filter_map(|event| match event {
            CrawlEvent::Page { page, .. } => Some(page),
            _ => None,
        })
        .collect();
    assert_eq!(pages.len(), 3);
    for page in pages {
        assert_eq!(page.text(), "<h1>Changed</h1>");
        assert_eq!(page.headers["x-processed"], "yes");
        assert_eq!(
            page.dom()
                .select(&scraper::Selector::parse("h1").unwrap())
                .next()
                .unwrap()
                .text()
                .collect::<String>(),
            "Changed"
        );
    }
    for request in fetcher.requests() {
        assert_eq!(request.headers["x-first"], "first");
        assert_eq!(request.headers["x-second"], "second");
    }
}

struct Handler;

#[async_trait]
impl CrawlHandler for Handler {
    async fn page(&self, page: &mut Page) -> spatie_crawler::Result<PageAction> {
        if page.url.path() == "/a" {
            return Ok(PageAction::Skip("application filter".into()));
        }
        if page.url.path() == "/b" {
            return Ok(PageAction::Stop);
        }
        Ok(PageAction::Continue)
    }
    async fn failed(&self, failure: &mut CrawlFailure) -> spatie_crawler::Result<()> {
        failure.error = "handled failure".into();
        Ok(())
    }
}

#[tokio::test]
async fn custom_handlers_control_pages_failures_and_graceful_stop() {
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fixture())
            .concurrency(1)
            .handler(Handler)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(finished(&result).0, FinishReason::Stopped);
    assert!(result.iter().any(|event| matches!(event, CrawlEvent::Skipped { reason, .. } if reason == "application filter")));
    assert_eq!(finished(&result).1.queued, 2);
    let result = events(
        Crawler::builder("example.test/missing")
            .unwrap()
            .respect_robots(false)
            .fetcher(FakeFetcher::new().route("*", FakeResponse::new("explanation").status(404)))
            .handler(Handler)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert!(result.iter().any(|event| matches!(event, CrawlEvent::Failed { error, response: Some(response), .. } if error == "handled failure" && response.body == "explanation" && response.status == 404)));
}

#[tokio::test]
async fn raw_bytes_repeated_headers_and_http_error_responses_survive_events_and_json() {
    for status in [200, 404] {
        let binary = bytes::Bytes::from_static(b"\0\xff\x80raw");
        let response = FakeResponse::new(binary.clone())
            .status(status)
            .header("x-repeat", "one")
            .unwrap()
            .header("x-repeat", "two")
            .unwrap()
            .header("x-binary", [0x80])
            .unwrap();
        let result = events(
            Crawler::builder("example.test")
                .unwrap()
                .respect_robots(false)
                .fetcher(FakeFetcher::new().route("*", response))
                .build()
                .unwrap()
                .crawl(),
        )
        .await;
        let json = serde_json::to_vec(&result).unwrap();
        assert!(json.windows(8).any(|window| window == b"\"base64\""));
        let decoded: Vec<CrawlEvent> = serde_json::from_slice(&json).unwrap();
        match &decoded[1] {
            CrawlEvent::Page { page, .. } => {
                assert_eq!(page.body, binary);
                assert_eq!(page.headers.get_all("x-repeat").iter().count(), 2);
                assert_eq!(page.headers["x-binary"].as_bytes(), [0x80]);
            }
            CrawlEvent::Failed {
                response: Some(response),
                ..
            } => {
                assert_eq!(response.body, binary);
                assert_eq!(response.headers.get_all("x-repeat").iter().count(), 2);
                assert_eq!(response.headers["x-binary"].as_bytes(), [0x80]);
            }
            event => panic!("unexpected {event:?}"),
        }
    }
}

#[tokio::test]
async fn malformed_links_are_reported_without_suppressing_valid_pages() {
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(
                FakeFetcher::new()
                    .route(
                        "https://example.test/",
                        FakeResponse::html(
                            "<a href='https:///missing'>Bad</a><a href='/ok'>Good</a>",
                        ),
                    )
                    .route("https://example.test/ok", FakeResponse::html("good")),
            )
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert!(result.iter().any(|event| matches!(event, CrawlEvent::MalformedUrl { url, found_on, .. } if url == "https:///missing" && found_on.as_str() == "https://example.test/")));
    assert_eq!(finished(&result).1.succeeded, 2);
    assert_eq!(finished(&result).1.malformed, 1);
}

#[tokio::test]
async fn malformed_events_keep_first_text_and_each_resource_type() {
    let fetcher = FakeFetcher::new()
        .route("https://example.test/", FakeResponse::html(
            "<a href='https://'> Bad <b>link</b> </a><a href='https://'>Duplicate</a>\
             <img src='https://'><script src='https://'></script>\
             <link rel='stylesheet' href='https://'>\
             <meta property='og:image' content='https://'><meta property='twitter:image' content='https://'>\
             <a href='/ok'>Good</a>",
        ))
        .route("https://example.test/ok", FakeResponse::html("good"));
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .extractor(HtmlExtractor::default().extract_all())
            .fetcher(fetcher.clone())
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let mut types = Vec::new();
    for event in &result {
        if let CrawlEvent::MalformedUrl {
            url,
            found_on,
            resource_type,
            link_text,
            error,
            ..
        } = event
        {
            assert_eq!(url, "https://");
            assert_eq!(found_on.as_str(), "https://example.test/");
            assert!(!error.is_empty());
            assert_eq!(
                link_text.as_deref(),
                if *resource_type == ResourceType::Link {
                    Some("Bad link")
                } else {
                    None
                }
            );
            types.push(*resource_type);
            let decoded: CrawlEvent =
                serde_json::from_value(serde_json::to_value(event).unwrap()).unwrap();
            assert!(
                matches!(decoded, CrawlEvent::MalformedUrl { resource_type: kind, link_text: text, .. } if kind == *resource_type && text == *link_text)
            );
        }
    }
    assert_eq!(
        types,
        [
            ResourceType::Link,
            ResourceType::Image,
            ResourceType::Script,
            ResourceType::Stylesheet,
            ResourceType::OpenGraphImage
        ]
    );
    assert_eq!(finished(&result).1.malformed, 5);
    assert_eq!(finished(&result).1.succeeded, 2);
    assert_eq!(finished(&result).1.failed, 0);
    assert_eq!(fetcher.requests().len(), 2);
}

struct OversizedBody;

#[async_trait]
impl Fetcher for OversizedBody {
    async fn fetch(&self, request: FetchRequest) -> spatie_crawler::Result<FetchResponse> {
        Ok(FetchResponse::new(
            request.url,
            200,
            "<a href='/ok'>Good</a>trailing",
        ))
    }
}

#[tokio::test]
async fn body_policy_applies_to_custom_fetchers_and_after_response_hooks() {
    for policy in [ResponseBodyPolicy::Reject, ResponseBodyPolicy::Prefix] {
        for hook in [false, true] {
            let mut builder = Crawler::builder("example.test")
                .unwrap()
                .respect_robots(false)
                .fetcher(OversizedBody)
                .max_response_bytes("<a href='/ok'>Good</a>".len())
                .response_body_policy(policy)
                .max_pages(1);
            if hook {
                builder = builder.configure_response(|response| {
                    response.body = "<a href='/no'>Hook</a>trailing".into();
                    Ok(())
                });
            }
            let result = events(builder.build().unwrap().crawl()).await;
            match &result[1] {
                CrawlEvent::Failed { kind, attempts, .. } => {
                    assert_eq!(policy, ResponseBodyPolicy::Reject);
                    assert_eq!(*kind, FailureKind::ResponseTooLarge);
                    assert_eq!(*attempts, 1);
                }
                CrawlEvent::Page { page, .. } => {
                    assert_eq!(policy, ResponseBodyPolicy::Prefix);
                    assert_eq!(
                        page.body,
                        if hook {
                            "<a href='/no'>Hook</a>"
                        } else {
                            "<a href='/ok'>Good</a>"
                        }
                    );
                    assert_eq!(page.document.links.len(), 1);
                    assert_eq!(
                        page.document.links[0].url.path(),
                        if hook { "/no" } else { "/ok" }
                    );
                }
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn failure_kinds_do_not_guess_from_custom_error_messages() {
    let cases = [
        (
            Error::Request("connection refused: timeout".into()),
            FailureKind::Unknown,
        ),
        (Error::Timeout("deadline".into()), FailureKind::Timeout),
        (Error::Connection("offline".into()), FailureKind::Connection),
        (Error::Policy("denied".into()), FailureKind::Policy),
        (Error::HttpStatus(404), FailureKind::Http),
        (Error::ResponseTooLarge(1), FailureKind::ResponseTooLarge),
        (Error::Extraction("invalid".into()), FailureKind::Extraction),
        (Error::Rendering("invalid".into()), FailureKind::Rendering),
        (
            Error::Configuration("invalid".into()),
            FailureKind::Configuration,
        ),
        (Error::Storage("invalid".into()), FailureKind::Storage),
    ];
    for (error, kind) in cases {
        assert_eq!(error.kind(), kind);
        let failure = CrawlFailure {
            url: spatie_crawler::CrawlUrl::seed("https://example.test/".parse().unwrap()),
            error: error.to_string(),
            kind,
            attempts: 1,
            response: None,
            timings: Default::default(),
        };
        let mut json = serde_json::to_value(&failure).unwrap();
        let decoded: CrawlFailure = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(decoded.kind, kind);
        json.as_object_mut().unwrap().remove("kind");
        let old: CrawlFailure = serde_json::from_value(json).unwrap();
        assert_eq!(old.kind, FailureKind::Unknown);
    }
}

#[tokio::test]
async fn map_uses_robots_and_nested_sitemaps_without_fetching_discovered_pages() {
    let fetcher = FakeFetcher::new()
        .route("https://example.test/robots.txt", FakeResponse::new("User-agent: *\nDisallow: /private\nSitemap: https://example.test/custom-index\n"))
        .route("https://example.test/", FakeResponse::html("<a href='/from-home'>Home link</a><a href='/private'>Private</a>"))
        .route("https://example.test/batch", FakeResponse::html("<a href='/from-batch'>Batch link</a>"))
        .route("https://example.test/custom-index", FakeResponse::new("<sitemapindex><sitemap><loc>https://example.test/nested</loc></sitemap></sitemapindex>").header("content-type", "application/xml").unwrap())
        .route("https://example.test/nested", FakeResponse::new("<urlset><url><loc>https://example.test/from-map</loc></url><url><loc>https://example.test/from-home</loc></url></urlset>").header("content-type", "application/xml").unwrap())
        .route("https://example.test/sitemap.xml", FakeResponse::new("").status(404));
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .fetcher(fetcher.clone())
            .seed_urls(["/batch"])
            .discover_sitemaps(true)
            .map_only(true)
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let mut mapped: Vec<_> = result
        .iter()
        .filter_map(|event| match event {
            CrawlEvent::Discovered { url, .. } => Some(url.url.path()),
            _ => None,
        })
        .collect();
    mapped.sort();
    assert_eq!(mapped, ["/from-batch", "/from-home", "/from-map"]);
    assert_eq!(finished(&result).1.mapped, 3);
    assert_eq!(finished(&result).1.failed, 0);
    let requests: Vec<_> = fetcher
        .requests()
        .into_iter()
        .map(|request| request.url.path().to_owned())
        .collect();
    assert_eq!(requests.len(), 6);
    assert!(!requests.iter().any(|path| {
        ["/from-batch", "/from-home", "/from-map", "/private"].contains(&path.as_str())
    }));
}

#[tokio::test]
async fn glob_rules_and_regex_rules_compose_with_always_overrides() {
    let result = events(
        Crawler::builder_with_scheme("example.test", "http")
            .unwrap()
            .respect_robots(false)
            .fetcher(FakeFetcher::new().route(
                "*",
                FakeResponse::html("<a href='/a'>A</a><a href='/b'>B</a><a href='/c'>C</a>"),
            ))
            .include("example\\.test")
            .exclude_glob("*/[ab]")
            .always_crawl_glob("*/a")
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let mut paths: Vec<_> = result
        .iter()
        .filter_map(|event| match event {
            CrawlEvent::Page { page, .. } => Some(page.url.path()),
            _ => None,
        })
        .collect();
    paths.sort();
    assert_eq!(paths, ["/", "/a", "/c"]);
}

#[tokio::test]
async fn startup_observer_time_consumes_the_execution_budget() {
    let fetcher = fixture();
    let result = events(
        Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fetcher.clone())
            .time_limit(Duration::from_millis(5))
            .on_event(|event| {
                if matches!(event, CrawlEvent::Started { .. }) {
                    std::thread::sleep(Duration::from_millis(30));
                }
            })
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    assert_eq!(finished(&result).0, FinishReason::TimeLimit);
    assert!(fetcher.requests().is_empty());
    assert!(finished(&result).1.elapsed_ms >= 30);
}

#[tokio::test]
async fn rejected_seed_does_not_recover_or_charge_another_crawls_store() {
    let store = Arc::new(spatie_crawler::MemoryStore::default());
    store.initialize("https://original.test/").await.unwrap();
    store
        .enqueue(vec![spatie_crawler::CrawlUrl::seed(
            "https://original.test/".parse().unwrap(),
        )])
        .await
        .unwrap();
    store.claim().await.unwrap().unwrap();
    let mut crawl = Crawler::builder("other.test")
        .unwrap()
        .shared_store(store.clone())
        .build()
        .unwrap()
        .crawl();
    let event = crawl.next().await.unwrap();
    assert!(matches!(
        event,
        CrawlEvent::Finished {
            reason: FinishReason::Failed,
            error: Some(_),
            ..
        }
    ));
    assert!(crawl.next().await.is_none());
    assert_eq!(store.counts().await.unwrap().in_flight, 1);
    assert_eq!(store.budget().await.unwrap().elapsed_ms, 0);
}

#[tokio::test(start_paused = true)]
async fn zero_delay_does_not_add_timer_latency_to_ready_requests() {
    tokio::time::advance(Duration::from_micros(123)).await;
    let start = tokio::time::Instant::now();
    let mut crawl = Crawler::builder("example.test")
        .unwrap()
        .seed_urls(["/a", "/b", "/c"])
        .max_depth(0)
        .concurrency(1)
        .respect_robots(false)
        .fetcher(fixture())
        .build()
        .unwrap()
        .crawl();
    let mut succeeded = 0;
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Finished {
            reason,
            progress,
            error,
        } = event
        {
            assert_eq!(reason, FinishReason::Completed, "{error:?}");
            succeeded = progress.succeeded;
        }
    }
    assert_eq!(succeeded, 4);
    assert_eq!(start.elapsed(), Duration::ZERO);
}

struct MarkRendered;

#[tokio::test(start_paused = true)]
async fn custom_retry_backoff_preserves_server_minimum_and_linear_override() {
    for (server_delay, linear_override, expected_seconds) in
        [(0, false, 28), (7, false, 31), (0, true, 10)]
    {
        let fake = FakeFetcher::new().sequence(
            "https://example.test/",
            [
                FakeResponse::new("busy")
                    .status(503)
                    .header("retry-after", server_delay.to_string())
                    .unwrap(),
                FakeResponse::new("busy").status(503),
                FakeResponse::new("busy").status(503),
                FakeResponse::new("busy").status(503),
                FakeResponse::html("done"),
            ],
        );
        let mut builder = Crawler::builder("example.test")
            .unwrap()
            .respect_robots(false)
            .fetcher(fake.clone())
            .retries(4)
            .retry_backoff(|retry| Duration::from_secs(2 * (retry as u64 + 1)));
        if linear_override {
            builder = builder.retry_delay(Duration::from_secs(1));
        }
        let start = tokio::time::Instant::now();
        let mut crawl = builder.build().unwrap().crawl();
        let mut final_progress = None;
        while let Some(event) = crawl.next().await {
            match event {
                CrawlEvent::Page { page, .. } => assert_eq!(page.attempts, 5),
                CrawlEvent::Finished {
                    progress,
                    reason,
                    error,
                } => {
                    assert_eq!(reason, FinishReason::Completed);
                    assert!(error.is_none());
                    final_progress = Some(progress);
                }
                CrawlEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let progress = final_progress.unwrap();
        assert_eq!((progress.succeeded, progress.retries), (1, 4));
        assert_eq!(fake.requests().len(), 5);
        assert_eq!(start.elapsed(), Duration::from_secs(expected_seconds));
    }
}

#[async_trait]
impl spatie_crawler::Renderer for MarkRendered {
    async fn render(
        &self,
        _: spatie_crawler::FetchRequest,
        mut response: spatie_crawler::FetchResponse,
    ) -> spatie_crawler::Result<spatie_crawler::FetchResponse> {
        response.body = "<h1>Rendered</h1>".into();
        Ok(response)
    }
}

#[tokio::test]
async fn rendering_modes_distinguish_shells_static_html_and_non_html() {
    use spatie_crawler::RenderMode::{Always, Auto, Never};
    let shell = "<script src='/app.js'></script><div id=\"root\"></div>";
    for (mode, content_type, body, rendered) in [
        (Never, "text/html", shell, false),
        (Always, "text/html", "<p>Static</p>", true),
        (Auto, "text/html", shell, true),
        (Auto, "text/html", "<p>Static</p>", false),
        (Always, "application/json", shell, false),
    ] {
        let result = events(
            Crawler::builder("example.test")
                .unwrap()
                .respect_robots(false)
                .max_depth(0)
                .fetcher(
                    FakeFetcher::new().route(
                        "*",
                        FakeResponse::new(body)
                            .header("content-type", content_type)
                            .unwrap(),
                    ),
                )
                .renderer(MarkRendered)
                .render_mode(mode)
                .build()
                .unwrap()
                .crawl(),
        )
        .await;
        let CrawlEvent::Page { page, .. } = &result[1] else {
            panic!("{result:?}")
        };
        assert_eq!(
            page.text(),
            if rendered { "<h1>Rendered</h1>" } else { body },
            "{mode:?} {content_type}"
        );
    }
}

#[tokio::test]
async fn link_monitor_keeps_asset_results_and_malformed_provenance_from_a_plain_text_prefix() {
    let mut body = String::from(
        "<a href='/nested/page'>Valid page</a>\
         <link rel='stylesheet' href='/style.css'><script src='/missing.js'></script>\
         <img src='/image.png'><meta property='og:image' content='https://cdn.test/og.png'>\
         <meta property='twitter:image' content='https://cdn.test/twitter.png'>\
         <a href='https://:https//bad.test'>Double protocol</a>\
         <img src='https://'><img src='https:///image'>\
         <script src='https://'></script><script src='https:///script'></script>\
         <link rel='stylesheet' href='https://'><link rel='stylesheet' href='https:///style'>\
         <meta property='og:image' content='https://'>\
         <meta property='twitter:image' content='https://'>\
         <meta property='og:image' content='https:///social'>",
    );
    body.push_str(&" ".repeat(512 * 1024 - body.len()));
    body.push_str("<a href='/beyond-prefix'>Must not be discovered</a>");
    let fake = FakeFetcher::new()
        .route(
            "https://example.test/",
            FakeResponse::new(body)
                .header("content-type", "Text/Plain; charset=utf-8")
                .unwrap(),
        )
        .route(
            "https://example.test/nested/page",
            FakeResponse::html("<script src='relative-missing.js'></script>"),
        )
        .route(
            "https://example.test/style.css",
            FakeResponse::new("<a href='/not-html'>Not an HTML page</a>")
                .header("content-type", "text/css")
                .unwrap(),
        )
        .route(
            "https://example.test/image.png",
            FakeResponse::new("image")
                .header("content-type", "image/png")
                .unwrap(),
        )
        .route("https://cdn.test/*", FakeResponse::new("social image"))
        .route(
            "https://example.test/*",
            FakeResponse::new("not found").status(404),
        );
    let result = events(
        Crawler::builder("https://example.test/")
            .unwrap()
            .fetcher(fake.clone())
            .respect_robots(false)
            .allow_external_links(true)
            .concurrency(4)
            .retries(0)
            .max_response_bytes(512 * 1024)
            .response_body_policy(ResponseBodyPolicy::Prefix)
            .extractor(
                HtmlExtractor::default()
                    .also_parse_mime_type("text/plain")
                    .extract_all(),
            )
            .build()
            .unwrap()
            .crawl(),
    )
    .await;
    let mut requests: Vec<_> = fake
        .requests()
        .iter()
        .map(|request| request.url.to_string())
        .collect();
    requests.sort();
    assert_eq!(
        requests,
        [
            "https://cdn.test/og.png",
            "https://cdn.test/twitter.png",
            "https://example.test/",
            "https://example.test/image.png",
            "https://example.test/missing.js",
            "https://example.test/nested/page",
            "https://example.test/nested/relative-missing.js",
            "https://example.test/style.css",
        ]
    );
    let mut malformed_counts = std::collections::HashMap::new();
    let mut failures = Vec::new();
    for event in &result {
        match event {
            CrawlEvent::MalformedUrl {
                resource_type,
                found_on,
                link_text,
                ..
            } => {
                assert_eq!(found_on.as_str(), "https://example.test/");
                *malformed_counts.entry(*resource_type).or_insert(0) += 1;
                if *resource_type == ResourceType::Link {
                    assert_eq!(link_text.as_deref(), Some("Double protocol"));
                }
            }
            CrawlEvent::Failed {
                url,
                kind,
                response,
                ..
            } => {
                assert_eq!(*kind, FailureKind::Http);
                assert_eq!(url.resource_type, ResourceType::Script);
                assert_eq!(response.as_ref().unwrap().status, 404);
                failures.push((url.url.path(), url.found_on.as_ref().unwrap().path()));
            }
            CrawlEvent::Page { page, .. } if page.url.path() == "/" => {
                assert_eq!(page.body.len(), 512 * 1024);
            }
            _ => {}
        }
    }
    failures.sort();
    assert_eq!(
        failures,
        [
            ("/missing.js", "/"),
            ("/nested/relative-missing.js", "/nested/page")
        ]
    );
    assert_eq!(
        malformed_counts,
        std::collections::HashMap::from([
            (ResourceType::Link, 1),
            (ResourceType::Image, 2),
            (ResourceType::Script, 2),
            (ResourceType::Stylesheet, 2),
            (ResourceType::OpenGraphImage, 2),
        ])
    );
    let (reason, progress) = finished(&result);
    assert_eq!(reason, FinishReason::Completed);
    assert_eq!(
        (progress.succeeded, progress.failed, progress.malformed),
        (6, 2, 9)
    );
    assert_eq!(
        (progress.queued, progress.in_flight, progress.skipped),
        (0, 0, 0)
    );
}
