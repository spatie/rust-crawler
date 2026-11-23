use std::{collections::BTreeSet, process::Output, time::Duration};

use axum::{Router, http::StatusCode, routing::get};
use serde_json::Value;

struct Site {
    url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Site {
    async fn start() -> Self {
        let app = Router::new()
            .route(
                "/",
                get(|| async {
                    axum::response::Html(
                        "<h1>Home</h1><a href='/child'>Child</a><a href='/blocked'>Blocked</a>",
                    )
                }),
            )
            .route(
                "/robots.txt",
                get(|| async { "User-agent: *\nDisallow: /blocked\n" }),
            )
            .route(
                "/child",
                get(|| async { axum::response::Html("<h1>Child</h1>") }),
            )
            .route(
                "/sitemap.xml",
                get(|| async {
                    ([ ("content-type", "application/xml") ],
                     "<urlset xmlns='http://www.sitemaps.org/schemas/sitemap/0.9'><url><loc>/missing</loc></url></urlset>")
                }),
            )
            .route("/missing", get(|| async { StatusCode::NOT_FOUND }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { url, task }
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn run(args: Vec<String>) -> Output {
    tokio::time::timeout(
        Duration::from_secs(15),
        tokio::task::spawn_blocking(move || {
            std::process::Command::new(env!("CARGO_BIN_EXE_rust-crawler"))
                .args(args)
                .env_remove("RUST_LOG")
                .output()
                .unwrap()
        }),
    )
    .await
    .expect("CLI deadline")
    .unwrap()
}

fn events(bytes: &[u8]) -> Vec<Value> {
    std::str::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn checkpoint_resumes_and_appends_jsonl_with_metrics() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let checkpoint = dir.path().join("crawl.sqlite");
    let output = dir.path().join("pages.jsonl");
    let metrics = dir.path().join("crawl.prom");
    let args = vec![
        "crawl".into(),
        site.url.clone(),
        "--allow-private".into(),
        "--concurrency=1".into(),
        "--markdown".into(),
        "--checkpoint".into(),
        checkpoint.to_str().unwrap().into(),
        "--out".into(),
        output.to_str().unwrap().into(),
        "--metrics".into(),
        metrics.to_str().unwrap().into(),
    ];
    let mut first_args = args.clone();
    first_args.push("--limit=1".into());
    let first = run(first_args).await;
    assert!(first.status.success(), "{:?}", first);
    assert!(first.stdout.is_empty());
    let first = events(&std::fs::read(&output).unwrap());
    assert_eq!(first.last().unwrap()["reason"], "page_limit");
    let markdown = first[1]["page"]["document"]["markdown"].as_str().unwrap();
    assert!(markdown.contains("# Home"), "{markdown}");
    assert!(markdown.contains("[Child](/child)"), "{markdown}");

    let resumed = run(args).await;
    assert!(resumed.status.success(), "{:?}", resumed);
    assert!(resumed.stdout.is_empty());
    let all = events(&std::fs::read(&output).unwrap());
    let pages: Vec<_> = all
        .iter()
        .filter(|event| event["event"] == "page")
        .collect();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0]["page"]["url"], site.url);
    assert_eq!(pages[1]["page"]["url"], format!("{}child", site.url));
    assert_eq!(all.last().unwrap()["reason"], "completed");
    assert_eq!(all.last().unwrap()["progress"]["skipped"], 1);
    let metrics = std::fs::read_to_string(metrics).unwrap();
    assert!(metrics.contains("crawler_succeeded 2\n"), "{metrics}");
    assert!(metrics.contains("crawler_queued 0\n"), "{metrics}");
}

#[tokio::test]
async fn scrape_is_single_page_and_map_discovers_without_fetching_targets() {
    let site = Site::start().await;
    let output = run(vec![
        "scrape".into(),
        site.url.clone(),
        "--allow-private".into(),
    ])
    .await;
    assert!(output.status.success(), "{output:?}");
    let events = events(&output.stdout);
    assert_eq!(events.len(), 3);
    assert_eq!(events[1]["event"], "page");
    assert_eq!(events.last().unwrap()["progress"]["succeeded"], 1);
    assert_eq!(events.last().unwrap()["reason"], "completed");

    let output = run(vec![
        "map".into(),
        site.url.clone(),
        "--allow-private".into(),
    ])
    .await;
    assert!(output.status.success(), "{output:?}");
    let lines: BTreeSet<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines,
        [
            site.url.clone(),
            format!("{}child", site.url),
            format!("{}missing", site.url)
        ]
        .into()
    );
}

#[tokio::test]
async fn batch_roots_and_globs_work_and_browser_requires_explicit_trust() {
    let site = Site::start().await;
    let output = run(vec![
        "crawl".into(),
        site.url.clone(),
        "--seed=/child".into(),
        "--seed=/missing".into(),
        "--depth=0".into(),
        "--allow-private".into(),
        "--exclude-glob=**/missing".into(),
        "--limit-total=2".into(),
    ])
    .await;
    assert!(output.status.success(), "{output:?}");
    let all = events(&output.stdout);
    let urls: BTreeSet<_> = all
        .iter()
        .filter(|event| event["event"] == "page")
        .map(|event| event["page"]["url"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        urls,
        [site.url.clone(), format!("{}child", site.url)].into()
    );

    let output = run(vec![
        "scrape".into(),
        site.url.clone(),
        "--browser=always".into(),
    ])
    .await;
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("--trust-browser-network")
    );
}

#[tokio::test]
async fn failures_have_nonzero_exit_status_without_contaminating_jsonl() {
    let site = Site::start().await;
    let output = run(vec![
        "scrape".into(),
        format!("{}missing", site.url),
        "--allow-private".into(),
    ])
    .await;
    assert!(!output.status.success());
    let events = events(&output.stdout);
    assert_eq!(events[1]["event"], "failed");
    assert_eq!(events[1]["error"], "HTTP 404");
    assert_eq!(events.last().unwrap()["progress"]["failed"], 1);

    let output = run(vec![
        "crawl".into(),
        site.url.clone(),
        "--concurrency=0".into(),
    ])
    .await;
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("invalid configuration")
    );
}
