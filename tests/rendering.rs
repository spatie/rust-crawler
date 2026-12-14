use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    extract::Request,
    response::{Html, Redirect},
    routing::{get, post},
};
use reqwest::header::HeaderMap;
use serde_json::{Value, json};
use spatie_crawler::{
    Error, FetchRequest, FetchResponse, Renderer,
    render::{CloudflareRenderer, NativeBrowserRenderer, RenderOptions},
};
use url::Url;

struct Server {
    url: Url,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(app: Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Server { url, task }
}

fn request(url: Url) -> FetchRequest {
    FetchRequest {
        url,
        headers: HeaderMap::new(),
        max_bytes: 1024 * 1024,
        body_policy: Default::default(),
        timeout: Duration::from_secs(15),
        redirect_policy: Arc::new(|_: &Url| true),
        credential_policy: Arc::new(|_: &Url| true),
    }
}

async fn render(
    renderer: &impl Renderer,
    request: FetchRequest,
) -> spatie_crawler::Result<FetchResponse> {
    let response = FetchResponse::new(request.url.clone(), 200, "initial unrendered HTML");
    renderer.render(request, response).await
}

#[cfg(target_os = "linux")]
fn chromium_processes() -> Vec<u32> {
    let parent = format!("PPid:\t{}", std::process::id());
    let mut processes = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let path = entry.path();
        let Ok(status) = std::fs::read_to_string(path.join("status")) else {
            continue;
        };
        if status.lines().any(|line| line == parent) {
            let command = std::fs::read(path.join("cmdline")).unwrap_or_default();
            if String::from_utf8_lossy(&command).contains("--remote-debugging-port=0") {
                processes.push(entry.file_name().to_string_lossy().parse().unwrap());
            }
        }
    }
    processes.sort();
    processes
}

#[tokio::test]
async fn cloudflare_content_protocol_and_gateway_compatibility() {
    let server = serve(
        Router::new()
            .route(
                "/content",
                post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                    assert_eq!(headers["authorization"], "Bearer test-token");
                    assert_eq!(body["url"], "https://example.com/");
                    assert_eq!(body["setExtraHTTPHeaders"]["x-test"], "custom-header");
                    assert_eq!(body["gotoOptions"]["timeout"], 15000);
                    Json(json!({"success":true,"result":"<a href='/rendered'>Rendered</a>"}))
                }),
            )
            .route(
                "/gateway",
                post(|| async {
                    Json(json!({"content":"<p>gateway</p>","url":"https://example.com/final"}))
                }),
            ),
    )
    .await;
    let renderer =
        CloudflareRenderer::new(server.url.join("content").unwrap(), "test-token").unwrap();
    let mut req = request(Url::parse("https://example.com/").unwrap());
    req.headers
        .insert("x-test", "custom-header".parse().unwrap());
    let response = render(&renderer, req).await.unwrap();
    assert!(response.text().contains("href='/rendered'"));
    assert_eq!(response.content_type(), "text/html; charset=utf-8");
    let renderer =
        CloudflareRenderer::new(server.url.join("gateway").unwrap(), "test-token").unwrap();
    let response = render(
        &renderer,
        request(Url::parse("https://example.com/").unwrap()),
    )
    .await
    .unwrap();
    assert_eq!(response.final_url.as_str(), "https://example.com/final");
    assert_eq!(response.redirects, vec![response.final_url.clone()]);
}

#[tokio::test]
async fn cloudflare_limits_errors_and_redirect_policy() {
    let server = serve(
        Router::new()
            .route(
                "/large",
                post(|| async { Json(json!({"content":"x".repeat(1000)})) }),
            )
            .route(
                "/huge-envelope",
                post(|| async { Json(json!({"content":"ok","metadata":"x".repeat(100000)})) }),
            )
            .route(
                "/slow",
                post(|| async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    Json(json!({"result":"late"}))
                }),
            )
            .route(
                "/error",
                post(|| async { (axum::http::StatusCode::BAD_REQUEST, "secret-token") }),
            )
            .route("/missing", post(|| async { Json(json!({"success":true})) }))
            .route(
                "/failed",
                post(|| async { Json(json!({"success":false,"result":"not HTML"})) }),
            )
            .route(
                "/redirect",
                post(|| async { Redirect::temporary("/large") }),
            )
            .route(
                "/final",
                post(|| async { Json(json!({"content":"ok","url":"https://blocked.example/"})) }),
            ),
    )
    .await;
    for path in ["large", "huge-envelope"] {
        let renderer =
            CloudflareRenderer::new(server.url.join(path).unwrap(), "secret-token").unwrap();
        let mut req = request(Url::parse("https://example.com/").unwrap());
        req.max_bytes = 10;
        assert!(matches!(
            render(&renderer, req).await,
            Err(Error::ResponseTooLarge(10))
        ));
    }
    for path in ["error", "missing", "failed", "redirect"] {
        let renderer =
            CloudflareRenderer::new(server.url.join(path).unwrap(), "secret-token").unwrap();
        let error = render(
            &renderer,
            request(Url::parse("https://example.com/").unwrap()),
        )
        .await
        .unwrap_err();
        assert!(!error.to_string().contains("secret-token"));
        assert!(!error.to_string().contains(server.url.as_str()));
    }
    let renderer =
        CloudflareRenderer::new(server.url.join("slow").unwrap(), "secret-token").unwrap();
    let mut req = request(Url::parse("https://example.com/").unwrap());
    req.timeout = Duration::from_millis(20);
    assert_eq!(
        render(&renderer, req).await.unwrap_err().kind(),
        spatie_crawler::FailureKind::Timeout
    );
    let renderer =
        CloudflareRenderer::new(server.url.join("final").unwrap(), "secret-token").unwrap();
    let mut req = request(Url::parse("https://example.com/").unwrap());
    req.redirect_policy = Arc::new(|url: &Url| url.host_str() == Some("example.com"));
    assert!(
        render(&renderer, req)
            .await
            .unwrap_err()
            .to_string()
            .contains("refused")
    );
}

// This opt-in test uses a real Chromium process and no Node/PHP runtime. An orb
// without user-namespace sandbox support needs RUST_CRAWLER_CHROME_NO_SANDBOX=1.
#[tokio::test]
#[ignore = "requires installed Chromium; run cargo test --test rendering -- --ignored"]
async fn native_javascript_wait_headers_isolation_redirects_limits_and_cleanup() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .init();
    let blocked_hits = Arc::new(AtomicUsize::new(0));
    let blocked_handler = blocked_hits.clone();
    let server = serve(Router::new()
        .route("/", get(|req: Request| async move {
            let header = req.headers().get("x-browser-test").and_then(|v|v.to_str().ok()).unwrap_or("missing");
            Html(format!(r#"<!doctype html><html><body><p>{header}</p><script>
                const previous = localStorage.getItem('seen') || 'fresh';
                document.body.dataset.previousCookie = document.cookie || 'clean';
                localStorage.setItem('seen', 'dirty'); document.cookie = 'seen=dirty';
                setTimeout(() => {{
                    document.body.insertAdjacentHTML('beforeend', '<a id="ready" href="/rendered">' + previous + '</a>');
                    setTimeout(() => {{
                        window.ready = true;
                        document.body.dataset.expression = 'ready';
                        setTimeout(() => {{document.body.dataset.delay = 'ready';}}, 15);
                    }}, 60);
                }}, 80);
                </script></body></html>"#))
        }))
        .route("/redirect", get(|| async { Redirect::temporary("/blocked") }))
        .route("/allowed-redirect", get(|| async { Redirect::temporary("/") }))
        .route("/script-redirect", get(|| async { Html("<html><body><script>setTimeout(() => location.href='/blocked', 30)</script></body></html>") }))
        .route("/blocked", get(move || { let hits = blocked_handler.clone(); async move { hits.fetch_add(1, Ordering::SeqCst); Html("blocked") } }))
        .route("/hang", get(|| async { Html("<html><body>no selector</body></html>") })))
        .await;
    let options = RenderOptions {
        wait_for_selector: Some("#ready".into()),
        wait_for_expression: Some("window.ready === true".into()),
        wait_after_load: Duration::from_millis(30),
        initialization_script: Some("window.initialized = 'before-page'".into()),
        javascript: Some(
            "document.body.insertAdjacentHTML('beforeend', '<b>' + window.initialized + '</b>')"
                .into(),
        ),
    };
    let renderer = Arc::new(
        NativeBrowserRenderer::trusted_network(1)
            .unwrap()
            .chromium_sandbox(std::env::var_os("RUST_CRAWLER_CHROME_NO_SANDBOX").is_none())
            .options(options),
    );
    let mut req = request(server.url.clone());
    req.headers
        .insert("x-browser-test", "header-arrived".parse().unwrap());
    #[cfg(target_os = "linux")]
    let mut browser_pids = Vec::new();
    for _ in 0..2 {
        let response = render(&*renderer, req.clone()).await.unwrap();
        assert!(
            response
                .text()
                .contains("<a id=\"ready\" href=\"/rendered\">fresh</a>")
        );
        assert!(response.text().contains("<b>before-page</b>"));
        assert!(response.text().contains("header-arrived"));
        let dom = scraper::Html::parse_document(&response.text());
        let anchor = dom
            .select(&scraper::Selector::parse("a#ready").unwrap())
            .next()
            .unwrap();
        assert_eq!(anchor.value().attr("href"), Some("/rendered"));
        assert_eq!(anchor.text().collect::<String>(), "fresh");
        let body = dom
            .select(&scraper::Selector::parse("body").unwrap())
            .next()
            .unwrap();
        assert_eq!(body.value().attr("data-previous-cookie"), Some("clean"));
        assert_eq!(body.value().attr("data-expression"), Some("ready"));
        assert_eq!(body.value().attr("data-delay"), Some("ready"));
        #[cfg(target_os = "linux")]
        {
            let pids = chromium_processes();
            assert_eq!(pids.len(), 1);
            if browser_pids.is_empty() {
                browser_pids = pids;
            } else {
                assert_eq!(browser_pids, pids);
            }
        }
    }
    let (one, two) = tokio::join!(
        render(&*renderer, req.clone()),
        render(&*renderer, req.clone())
    );
    assert!(one.unwrap().text().contains(">fresh</a>"));
    assert!(two.unwrap().text().contains(">fresh</a>"));

    let mut redirected = req.clone();
    redirected.url = server.url.join("allowed-redirect").unwrap();
    let response = render(&*renderer, redirected).await.unwrap();
    assert_eq!(response.final_url, server.url);
    assert_eq!(response.redirects, vec![server.url.clone()]);
    for path in ["redirect", "script-redirect"] {
        let mut blocked = request(server.url.join(path).unwrap());
        blocked.redirect_policy = Arc::new(|url: &Url| url.path() != "/blocked");
        assert!(
            render(&*renderer, blocked)
                .await
                .unwrap_err()
                .to_string()
                .contains("refused")
        );
    }
    assert_eq!(blocked_hits.load(Ordering::SeqCst), 0);

    let mut too_large = req.clone();
    too_large.max_bytes = 10;
    assert!(matches!(
        render(&*renderer, too_large).await,
        Err(Error::ResponseTooLarge(10))
    ));

    let mut hanging = request(server.url.join("hang").unwrap());
    hanging.timeout = Duration::from_millis(150);
    assert_eq!(
        render(&*renderer, hanging.clone())
            .await
            .unwrap_err()
            .kind(),
        spatie_crawler::FailureKind::Timeout
    );
    // A one-slot renderer must release the cancelled context before another page
    // can complete. Repeat with externally dropped futures, not only timeouts.
    for _ in 0..3 {
        hanging.timeout = Duration::from_secs(15);
        let instance = renderer.clone();
        let request = hanging.clone();
        let task = tokio::spawn(async move { render(&*instance, request).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        task.abort();
        let _ = task.await;
        assert!(
            render(&*renderer, req.clone())
                .await
                .unwrap()
                .text()
                .contains(">fresh</a>")
        );
    }
    #[cfg(target_os = "linux")]
    assert_eq!(chromium_processes(), browser_pids);
    drop(renderer);
    #[cfg(target_os = "linux")]
    tokio::time::timeout(Duration::from_secs(5), async {
        while !chromium_processes().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Chromium was not terminated when renderer was dropped");
}

#[test]
fn browser_configuration_is_explicit_and_validated() {
    assert!(NativeBrowserRenderer::trusted_network(0).is_err());
    assert!(CloudflareRenderer::new(Url::parse("file:///secret").unwrap(), "token").is_err());
    assert!(
        CloudflareRenderer::new(Url::parse("https://example.com/").unwrap(), "bad\ntoken").is_err()
    );
}
