use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{HeaderMap, HeaderValue, Uri},
    response::{Redirect, Response},
    routing::get,
};
use reqwest::cookie::Jar;
use spatie_crawler::{
    CrawlEvent, Crawler, Error, FailureKind, FetchRequest, FetchResponse, Fetcher, FinishReason,
    HtmlExtractor, HttpFetcher, ResourceType, ResponseBodyPolicy,
    fetch::FetchMiddleware,
    testing::{FakeFetcher, FakeResponse},
};
use url::Url;

fn request(url: impl AsRef<str>) -> FetchRequest {
    FetchRequest {
        url: Url::parse(url.as_ref()).unwrap(),
        headers: HeaderMap::new(),
        max_bytes: 1024 * 1024,
        body_policy: Default::default(),
        timeout: Duration::from_secs(5),
        redirect_policy: Arc::new(|_: &Url| true),
        credential_policy: Arc::new(|_: &Url| true),
    }
}

struct Site {
    url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Site {
    async fn start(router: Router) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Self { url, task }
    }

    async fn fixture() -> Self {
        Self::start(Router::new()
            .route("/echo", get(|uri: Uri, headers: HeaderMap| async move {
                axum::Json(serde_json::json!({
                    "query": uri.query().unwrap_or(""),
                    "authorization": headers.get("authorization").and_then(|value| value.to_str().ok()),
                    "cookie": headers.get("cookie").and_then(|value| value.to_str().ok()),
                }))
            }))
            .route("/cookie", get(|| async {
                ([("set-cookie", "learned=server; Path=/")], "cookie set")
            }))
            .route("/redirect", get(|| async {
                tokio::time::sleep(Duration::from_millis(25)).await;
                Redirect::temporary("/echo?redirect=yes")
            }))
            .route("/binary", get(|| async {
                let mut headers = HeaderMap::new();
                headers.append("set-cookie", HeaderValue::from_static("first=one"));
                headers.append("set-cookie", HeaderValue::from_static("second=two"));
                headers.insert("x-binary", HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap());
                (headers, "hello")
            }))
            .route("/slow-body", get(|| async {
                Response::new(Body::from_stream(futures_util::stream::once(async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    Ok::<_, std::io::Error>("late body")
                })))
            })))
            .await
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn local_fetcher() -> spatie_crawler::fetch::HttpFetcherBuilder {
    HttpFetcher::builder().allow_private_networks(true)
}

fn json(response: &FetchResponse) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap()
}

#[test]
fn response_preserves_repeated_binary_headers_and_serializes_losslessly() {
    let response = FetchResponse::new(
        Url::parse("https://fixture.test/").unwrap(),
        201,
        "<h1>Hello</h1>",
    )
    .header("set-cookie", "one=1")
    .unwrap()
    .header("SET-COOKIE", "two=2")
    .unwrap()
    .header("x-binary", [0xff, 0xfe])
    .unwrap();
    assert_eq!(response.headers.get_all("set-cookie").iter().count(), 2);
    assert!(response.is_successful());
    assert!(!response.is_redirect());
    let encoded = serde_json::to_vec(&response).unwrap();
    let decoded: FetchResponse = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded.headers, response.headers);
    assert_eq!(decoded.body, response.body);
    let selector = scraper::Selector::parse("h1").unwrap();
    assert_eq!(
        response
            .dom()
            .select(&selector)
            .next()
            .unwrap()
            .inner_html(),
        "Hello"
    );
}

#[test]
fn response_validates_headers_and_classifies_status_boundaries() {
    let url = Url::parse("https://fixture.test/").unwrap();
    assert!(
        FetchResponse::new(url.clone(), 200, "")
            .header("bad name", "value")
            .is_err()
    );
    assert!(
        FetchResponse::new(url.clone(), 200, "")
            .header("x-test", "bad\r\nvalue")
            .is_err()
    );
    for status in [199, 200, 299, 300, 399, 400, 499, 500, 599, 600] {
        let response = FetchResponse::new(url.clone(), status, "");
        assert_eq!(response.is_successful(), (200..300).contains(&status));
        assert_eq!(response.is_redirect(), (300..400).contains(&status));
        assert_eq!(response.is_client_error(), (400..500).contains(&status));
        assert_eq!(response.is_server_error(), (500..600).contains(&status));
    }
}

#[tokio::test]
async fn basic_auth_and_explicit_authorization_precedence() {
    let site = Site::fixture().await;
    let fetcher = local_fetcher()
        .basic_auth("alice", "s:ecret")
        .build()
        .unwrap();
    let response = fetcher.fetch(request(site.at("/echo"))).await.unwrap();
    assert_eq!(
        json(&response)["authorization"],
        "Basic YWxpY2U6czplY3JldA=="
    );
    let mut explicit = request(site.at("/echo"));
    explicit
        .headers
        .insert("authorization", HeaderValue::from_static("Bearer explicit"));
    let response = fetcher.fetch(explicit).await.unwrap();
    assert_eq!(json(&response)["authorization"], "Bearer explicit");
}

#[tokio::test]
async fn query_defaults_preserve_explicit_duplicate_and_encoded_parameters() {
    let site = Site::fixture().await;
    let fetcher = local_fetcher()
        .query_parameters([("term", "default"), ("lang", "old")])
        .query_parameters([("lang", "en us")])
        .build()
        .unwrap();
    let response = fetcher
        .fetch(request(
            site.at("/echo?term=one&term=two&empty=&encoded=%2B"),
        ))
        .await
        .unwrap();
    assert_eq!(
        json(&response)["query"],
        "term=one&term=two&empty=&encoded=%2B&lang=en+us"
    );
    let response = fetcher.fetch(request(site.at("/redirect"))).await.unwrap();
    assert_eq!(json(&response)["query"], "redirect=yes");
}

#[tokio::test]
async fn cookies_can_be_preseeded_learned_shared_and_scoped() {
    let site = Site::fixture().await;
    let jar = Arc::new(Jar::default());
    let origin = Url::parse(&site.url).unwrap();
    let first = local_fetcher()
        .cookie_jar(jar.clone())
        .cookie(&origin, "seeded=client; Path=/")
        .cookie(&origin, "hidden=private; Path=/private")
        .build()
        .unwrap();
    first.fetch(request(site.at("/cookie"))).await.unwrap();
    let second = local_fetcher().cookie_jar(jar).build().unwrap();
    let response = second.fetch(request(site.at("/echo"))).await.unwrap();
    let value = json(&response);
    let cookies = value["cookie"].as_str().unwrap();
    assert!(cookies.contains("seeded=client"));
    assert!(cookies.contains("learned=server"));
    assert!(!cookies.contains("hidden"));
}

#[tokio::test]
async fn cross_origin_redirect_strips_auth_and_explicit_cookie_headers() {
    let destination = Site::fixture().await;
    let target = destination.at("/echo");
    let source = Site::start(Router::new().route(
        "/",
        get(move || {
            let target = target.clone();
            async move { Redirect::temporary(&target) }
        }),
    ))
    .await;
    let fetcher = local_fetcher()
        .basic_auth("alice", "secret")
        .build()
        .unwrap();
    let mut initial = request(source.at("/"));
    initial
        .headers
        .insert("cookie", HeaderValue::from_static("explicit=secret"));
    let response = fetcher.fetch(initial).await.unwrap();
    assert_eq!(json(&response)["authorization"], serde_json::Value::Null);
    assert_eq!(json(&response)["cookie"], serde_json::Value::Null);
    assert_eq!(
        response.redirects,
        vec![Url::parse(&destination.at("/echo")).unwrap()]
    );
    assert!(response.was_redirected());
}

#[tokio::test]
async fn same_origin_redirect_keeps_auth_but_still_obeys_policy_and_hop_limit() {
    let site = Site::fixture().await;
    let fetcher = local_fetcher()
        .basic_auth("alice", "secret")
        .build()
        .unwrap();
    let response = fetcher.fetch(request(site.at("/redirect"))).await.unwrap();
    assert_eq!(json(&response)["authorization"], "Basic YWxpY2U6c2VjcmV0");
    let mut denied = request(site.at("/redirect"));
    denied.redirect_policy = Arc::new(|_: &Url| false);
    assert!(
        fetcher
            .fetch(denied)
            .await
            .unwrap_err()
            .to_string()
            .contains("policy")
    );
    let fetcher = local_fetcher().max_redirects(0).build().unwrap();
    assert!(
        fetcher
            .fetch(request(site.at("/redirect")))
            .await
            .unwrap_err()
            .to_string()
            .contains("redirect limit")
    );
}

#[tokio::test]
async fn http_retains_repeated_and_non_utf8_headers_and_measures_supported_statistics() {
    let site = Site::fixture().await;
    let fetcher = local_fetcher()
        .connect_timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let response = fetcher.fetch(request(site.at("/binary"))).await.unwrap();
    assert_eq!(response.headers.get_all("set-cookie").iter().count(), 2);
    assert_eq!(response.headers["x-binary"].as_bytes(), &[0xff, 0xfe]);
    assert_eq!(response.statistics.downloaded_bytes, 5);
    assert_eq!(response.statistics.uploaded_bytes, 0);
    assert_eq!(
        response.statistics.remote_addr.unwrap().to_string(),
        site.url.trim_start_matches("http://")
    );
    assert_eq!(response.statistics.redirect_ms, 0);
    assert_eq!(response.statistics.dns_ms, None);
    assert_eq!(response.statistics.connect_ms, None);
    assert_eq!(response.statistics.tls_ms, None);
    assert_eq!(response.statistics.ttfb_ms, None);
    let response = fetcher.fetch(request(site.at("/redirect"))).await.unwrap();
    assert!(response.statistics.redirect_ms >= 20);
    assert!(response.statistics.total_ms >= response.statistics.redirect_ms);
    let response = fetcher.fetch(request(site.at("/slow-body"))).await.unwrap();
    assert!(response.statistics.total_ms >= 90);
}

#[tokio::test]
async fn deadlines_include_body_reading_and_size_limits_are_streamed() {
    let site = Site::fixture().await;
    let fetcher = local_fetcher().build().unwrap();
    let mut timed = request(site.at("/slow-body"));
    timed.timeout = Duration::from_millis(30);
    assert!(
        fetcher
            .fetch(timed)
            .await
            .unwrap_err()
            .to_string()
            .contains("deadline")
    );
    let mut limited = request(site.at("/binary"));
    limited.max_bytes = 4;
    assert!(matches!(
        fetcher.fetch(limited).await,
        Err(Error::ResponseTooLarge(4))
    ));
}

#[tokio::test]
async fn connect_timeout_bounds_a_stalled_tls_handshake_independently_of_request_deadline() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}/", listener.local_addr().unwrap());
    let fetcher = local_fetcher()
        .connect_timeout(Duration::from_millis(30))
        .build()
        .unwrap();
    let connection = async {
        let (_stream, _) = listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    };
    let result = tokio::time::timeout(Duration::from_secs(1), async {
        tokio::select! {
            result = fetcher.fetch(request(url)) => result,
            _ = connection => unreachable!(),
        }
    })
    .await
    .expect("connect timeout must fire before the five-second request deadline");
    assert!(matches!(result, Err(Error::Timeout(_))));
}

struct TraceMiddleware {
    name: &'static str,
    events: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl FetchMiddleware for TraceMiddleware {
    async fn handle(
        &self,
        mut request: FetchRequest,
        next: &dyn Fetcher,
    ) -> spatie_crawler::Result<FetchResponse> {
        self.events
            .lock()
            .unwrap()
            .push(format!("{} before", self.name));
        request
            .headers
            .append("x-trace", HeaderValue::from_static(self.name));
        tokio::task::yield_now().await;
        let response = next.fetch(request).await?;
        self.events
            .lock()
            .unwrap()
            .push(format!("{} after", self.name));
        response.header("x-trace", self.name)
    }
}

struct Cached;

#[async_trait]
impl FetchMiddleware for Cached {
    async fn handle(
        &self,
        request: FetchRequest,
        _next: &dyn Fetcher,
    ) -> spatie_crawler::Result<FetchResponse> {
        assert_eq!(request.headers.get_all("x-trace").iter().count(), 2);
        Ok(FetchResponse::new(request.url, 200, "cached"))
    }
}

#[tokio::test]
async fn async_middleware_composes_in_order_and_can_short_circuit_without_network() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let fetcher = HttpFetcher::builder()
        .middleware(TraceMiddleware {
            name: "first",
            events: events.clone(),
        })
        .middleware(TraceMiddleware {
            name: "second",
            events: events.clone(),
        })
        .middleware(Cached)
        .build()
        .unwrap();
    let response = fetcher
        .fetch(request("https://never-connect.invalid/"))
        .await
        .unwrap();
    assert_eq!(response.text(), "cached");
    assert_eq!(response.headers.get_all("x-trace").iter().count(), 2);
    assert_eq!(
        *events.lock().unwrap(),
        [
            "first before",
            "second before",
            "second after",
            "first after"
        ]
    );
}

#[test]
fn response_text_borrows_utf8_and_replaces_invalid_bytes() {
    use std::borrow::Cow;

    let response = FetchResponse::new(Url::parse("https://fixture.test/").unwrap(), 200, "café");
    assert!(matches!(response.text(), Cow::Borrowed("café")));

    let binary = FetchResponse::new(
        Url::parse("https://fixture.test/").unwrap(),
        200,
        vec![b'a', 0xff, b'b'],
    );
    assert_eq!(binary.text(), "a\u{fffd}b");
    assert_eq!(binary.body.as_ref(), &[b'a', 0xff, b'b']);
}

#[tokio::test]
async fn fake_exact_glob_repeat_sequence_and_unmatched_requests_are_explicit() {
    let fetcher = FakeFetcher::new()
        .route("https://fixture.test/exact", FakeResponse::html("exact"))
        .sequence(
            "https://fixture.test/retry",
            [
                FakeResponse::error("offline"),
                FakeResponse::new("busy").status(503),
                FakeResponse::new("ready"),
            ],
        )
        .route(
            "https://fixture.test/pages/*",
            FakeResponse::new("wildcard"),
        );
    let clone = fetcher.clone();
    for _ in 0..2 {
        assert_eq!(
            fetcher
                .fetch(request("https://fixture.test/exact"))
                .await
                .unwrap()
                .text(),
            "exact"
        );
    }
    assert!(
        fetcher
            .fetch(request("https://fixture.test/retry"))
            .await
            .unwrap_err()
            .to_string()
            .contains("offline")
    );
    assert_eq!(
        clone
            .fetch(request("https://fixture.test/retry"))
            .await
            .unwrap()
            .status,
        503
    );
    assert_eq!(
        fetcher
            .fetch(request("https://fixture.test/retry"))
            .await
            .unwrap()
            .text(),
        "ready"
    );
    assert!(
        fetcher
            .fetch(request("https://fixture.test/retry"))
            .await
            .unwrap_err()
            .to_string()
            .contains("exhausted")
    );
    assert_eq!(
        fetcher
            .fetch(request("https://fixture.test/pages/one?q=two"))
            .await
            .unwrap()
            .text(),
        "wildcard"
    );
    assert!(
        fetcher
            .fetch(request("https://elsewhere.invalid/"))
            .await
            .unwrap_err()
            .to_string()
            .contains("no fake route")
    );
    assert_eq!(clone.requests().len(), 8);
    assert_eq!(clone.requests()[0].url.path(), "/exact");
}

#[tokio::test]
async fn fake_fetcher_drives_crawler_retries_without_any_network() {
    let fetcher = FakeFetcher::new().sequence(
        "https://fixture.invalid/",
        [
            FakeResponse::new("unavailable").status(503),
            FakeResponse::html("<title>Ready</title>"),
        ],
    );
    let mut crawl = Crawler::builder("https://fixture.invalid/")
        .unwrap()
        .fetcher(fetcher.clone())
        .respect_robots(false)
        .retries(1)
        .retry_delay(Duration::ZERO)
        .build()
        .unwrap()
        .crawl();
    let mut pages = Vec::new();
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Page { page, .. } = event {
            pages.push(page);
        }
    }
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].attempts, 2);
    assert_eq!(fetcher.requests().len(), 2);
}

#[tokio::test]
async fn fake_limits_and_header_fixtures_match_response_contract() {
    let response = FakeResponse::new("12345")
        .header("set-cookie", "one=1")
        .unwrap()
        .header("set-cookie", "two=2")
        .unwrap();
    let fake = FakeFetcher::new().route("*", response);
    let result = fake.fetch(request("https://fixture.test/")).await.unwrap();
    assert_eq!(result.headers.get_all("set-cookie").iter().count(), 2);
    let mut limited = request("https://fixture.test/");
    limited.max_bytes = 4;
    assert!(matches!(
        fake.fetch(limited).await,
        Err(Error::ResponseTooLarge(4))
    ));
    let mut prefix = request("https://fixture.test/");
    prefix.max_bytes = 4;
    prefix.body_policy = ResponseBodyPolicy::Prefix;
    assert_eq!(fake.fetch(prefix).await.unwrap().body, "1234");
    assert_eq!(
        fake.requests().last().unwrap().body_policy,
        ResponseBodyPolicy::Prefix
    );
    assert!(FakeResponse::new("").header("x-header", "\n").is_err());
}

#[tokio::test]
async fn prefix_and_reject_policies_cover_fixed_and_chunked_body_boundaries() {
    let site = Site::start(
        Router::new()
            .route(
                "/fixed/{size}",
                get(
                    |axum::extract::Path(size): axum::extract::Path<usize>| async move {
                        "x".repeat(size)
                    },
                ),
            )
            .route(
                "/chunked/{size}",
                get(
                    |axum::extract::Path(size): axum::extract::Path<usize>| async move {
                        Response::new(Body::from_stream(futures_util::stream::iter(vec![
                            Ok::<_, std::io::Error>("x".repeat(size.min(2))),
                            Ok("x".repeat(size.saturating_sub(2))),
                        ])))
                    },
                ),
            ),
    )
    .await;
    let fetcher = local_fetcher().build().unwrap();
    for kind in ["fixed", "chunked"] {
        for size in [0, 3, 4, 5, 512 * 1024 + 1] {
            for policy in [ResponseBodyPolicy::Reject, ResponseBodyPolicy::Prefix] {
                let mut req = request(site.at(&format!("/{kind}/{size}")));
                req.max_bytes = 4;
                req.body_policy = policy;
                let result = fetcher.fetch(req).await;
                if policy == ResponseBodyPolicy::Reject && size > 4 {
                    assert!(
                        matches!(result, Err(Error::ResponseTooLarge(4))),
                        "{kind} {size}: {result:?}"
                    );
                } else {
                    let response = result.unwrap();
                    assert_eq!(response.body.as_ref(), "x".repeat(size.min(4)).as_bytes());
                    assert!(response.statistics.downloaded_bytes >= response.body.len());
                    if kind == "fixed" {
                        assert_eq!(response.headers["content-length"], size.to_string());
                    } else {
                        assert_eq!(response.headers["transfer-encoding"], "chunked");
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn prefix_stops_at_exact_limit_without_waiting_for_eof() {
    use futures_util::StreamExt;

    let site = Site::start(Router::new().route(
        "/",
        get(|| async {
            let body = futures_util::stream::iter([Ok::<_, std::io::Error>("1234")])
                .chain(futures_util::stream::pending());
            Response::new(Body::from_stream(body))
        }),
    ))
    .await;
    let fetcher = local_fetcher().build().unwrap();
    let mut req = request(site.at("/"));
    req.max_bytes = 4;
    req.timeout = Duration::from_millis(250);
    req.body_policy = ResponseBodyPolicy::Prefix;
    assert_eq!(fetcher.fetch(req.clone()).await.unwrap().body, "1234");
    req.body_policy = ResponseBodyPolicy::Reject;
    assert!(matches!(fetcher.fetch(req).await, Err(Error::Timeout(_))));
}

#[tokio::test]
async fn typed_failures_preserve_http_response_retries_and_resource_provenance() {
    // HTTPS against a plain HTTP server fails during connection establishment,
    // without relying on platform-specific refusal of a non-listening port.
    let plain_http = Site::start(Router::new()).await;
    let connection_error_url = plain_http
        .at("/script.js")
        .replacen("http://", "https://", 1);
    let html = format!(
        "<a href='/missing'>Missing page</a><img src='/timeout'><script src='{connection_error_url}'></script>"
    );
    let site = Site::start(
        Router::new()
            .route(
                "/",
                get(move || {
                    let html = html.clone();
                    async move { axum::response::Html(html) }
                }),
            )
            .route(
                "/timeout",
                get(|| async { std::future::pending::<&'static str>().await }),
            )
            .route(
                "/missing",
                get(|| async { (axum::http::StatusCode::NOT_FOUND, "missing body") }),
            ),
    )
    .await;
    let mut crawl = Crawler::builder(site.at("/"))
        .unwrap()
        .fetcher(local_fetcher().build().unwrap())
        .extractor(HtmlExtractor::default().extract_all())
        .respect_robots(false)
        .request_timeout(Duration::from_millis(250))
        .retries(1)
        .retry_delay(Duration::ZERO)
        .build()
        .unwrap()
        .crawl();
    let mut failures = Vec::new();
    while let Some(event) = crawl.next().await {
        if let CrawlEvent::Failed {
            url,
            kind,
            attempts,
            response,
            ..
        } = event
        {
            assert_eq!(url.found_on.unwrap().as_str(), site.at("/"));
            failures.push((url.resource_type, kind, attempts, response, url.link_text));
        }
    }
    assert_eq!(failures.len(), 3, "{failures:?}");
    for (resource, kind, attempts, response, text) in failures {
        match resource {
            ResourceType::Link => {
                assert_eq!(kind, FailureKind::Http);
                assert_eq!(attempts, 1);
                assert_eq!(text.as_deref(), Some("Missing page"));
                let response = response.unwrap();
                assert_eq!(response.status, 404);
                assert_eq!(response.body, "missing body");
            }
            ResourceType::Image => {
                assert_eq!(kind, FailureKind::Timeout);
                assert_eq!(attempts, 2);
                assert!(response.is_none());
            }
            ResourceType::Script => {
                assert_eq!(kind, FailureKind::Connection);
                assert_eq!(attempts, 2);
                assert!(response.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[tokio::test]
async fn crawl_deadline_finishes_without_fabricating_request_failures() {
    let site = Site::start(Router::new().route(
        "/",
        get(|| async { std::future::pending::<&'static str>().await }),
    ))
    .await;
    let mut crawl = Crawler::builder(site.at("/"))
        .unwrap()
        .fetcher(local_fetcher().build().unwrap())
        .respect_robots(false)
        .time_limit(Duration::from_millis(50))
        .request_timeout(Duration::from_secs(5))
        .build()
        .unwrap()
        .crawl();
    let mut finished = false;
    while let Some(event) = crawl.next().await {
        assert!(!matches!(event, CrawlEvent::Failed { .. }), "{event:?}");
        if let CrawlEvent::Finished {
            reason,
            progress,
            error,
        } = event
        {
            assert_eq!(reason, FinishReason::TimeLimit);
            assert_eq!(progress.failed, 0);
            assert!(error.is_none());
            finished = true;
        }
    }
    assert!(finished);
}

#[tokio::test]
async fn network_policy_failures_are_not_connection_failures_or_retried() {
    for host in ["127.0.0.1", "localhost"] {
        let mut crawl = Crawler::builder(format!("http://{host}/"))
            .unwrap()
            .respect_robots(false)
            .retries(2)
            .build()
            .unwrap()
            .crawl();
        let mut failed = false;
        while let Some(event) = crawl.next().await {
            if let CrawlEvent::Failed {
                kind,
                response,
                attempts,
                ..
            } = event
            {
                assert_eq!(kind, FailureKind::Policy, "{host}");
                assert!(response.is_none());
                assert_eq!(attempts, 1);
                failed = true;
            }
        }
        assert!(failed);
    }
}

#[tokio::test]
async fn credentials_and_query_defaults_follow_the_credential_policy_on_every_hop() {
    let site = Site::fixture().await;
    let fetcher = local_fetcher()
        .basic_auth("alice", "secret")
        .query_parameters([("api_key", "key")])
        .build()
        .unwrap();
    let mut refused = request(site.at("/echo"));
    refused
        .headers
        .insert("x-api-key", HeaderValue::from_static("key"));
    refused.credential_policy = Arc::new(|_: &Url| false);
    let response = fetcher.fetch(refused).await.unwrap();
    assert_eq!(json(&response)["authorization"], serde_json::Value::Null);
    assert_eq!(json(&response)["query"], "");

    // Same-origin redirect into a path the policy refuses: the hop gets nothing.
    let mut redirected = request(site.at("/redirect"));
    redirected.credential_policy = Arc::new(|url: &Url| url.path() == "/redirect");
    let response = fetcher.fetch(redirected).await.unwrap();
    assert_eq!(json(&response)["authorization"], serde_json::Value::Null);
}

#[tokio::test]
async fn configured_cookies_for_https_urls_are_secure() {
    use reqwest::cookie::CookieStore;
    let jar = Arc::new(Jar::default());
    let secure = Url::parse("https://example.test/").unwrap();
    let plain = Url::parse("http://example.test/").unwrap();
    let _ = HttpFetcher::builder()
        .cookie_jar(jar.clone())
        .cookie(&secure, "session=secret; Path=/")
        .cookie(&plain, "theme=dark; Path=/")
        .build()
        .unwrap();
    let https_cookies = jar.cookies(&secure).unwrap();
    assert!(https_cookies.to_str().unwrap().contains("session=secret"));
    let http_cookies = jar.cookies(&plain).unwrap();
    assert_eq!(http_cookies.to_str().unwrap(), "theme=dark");
}

#[tokio::test]
async fn responses_store_a_bounded_number_of_cookies() {
    use reqwest::cookie::CookieStore;
    let site = Site::start(
        Router::new()
            .route(
                "/many",
                get(|| async {
                    let mut headers = HeaderMap::new();
                    for index in 0..60 {
                        headers.append(
                            "set-cookie",
                            HeaderValue::from_str(&format!("many{index}=x; Path=/")).unwrap(),
                        );
                    }
                    headers.append(
                        "set-cookie",
                        HeaderValue::from_str(&format!("huge={}; Path=/", "x".repeat(5000)))
                            .unwrap(),
                    );
                    (headers, "cookies")
                }),
            )
            .route(
                "/more",
                get(|| async {
                    let mut headers = HeaderMap::new();
                    for index in 0..10 {
                        headers.append(
                            "set-cookie",
                            HeaderValue::from_str(&format!("more{index}=x; Path=/")).unwrap(),
                        );
                    }
                    headers.append(
                        "set-cookie",
                        HeaderValue::from_static("many0=updated; Path=/"),
                    );
                    (headers, "cookies")
                }),
            ),
    )
    .await;
    let jar = Arc::new(Jar::default());
    let fetcher = local_fetcher().cookie_jar(jar.clone()).build().unwrap();
    fetcher.fetch(request(site.at("/many"))).await.unwrap();
    fetcher.fetch(request(site.at("/more"))).await.unwrap();
    let url = Url::parse(&site.url).unwrap();
    let cookies = jar.cookies(&url).unwrap();
    let cookies = cookies.to_str().unwrap();
    assert_eq!(cookies.split("; ").count(), 50, "{cookies}");
    assert!(cookies.contains("many0=updated"));
    assert!(!cookies.contains("huge") && !cookies.contains("more"));
}
