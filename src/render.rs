//! Optional rendering transports. Native rendering is deliberately **trusted-network
//! only**: Chromium can reach the host network through scripts, frames, WebSockets,
//! and subresources. Run it inside a separately network-isolated sandbox for
//! untrusted sites. Navigation interception is not an SSRF firewall.

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::TcpStream,
    process::{Child, Command},
    sync::{Mutex, OwnedSemaphorePermit, Semaphore},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};
use url::Url;

use crate::{CrawlPolicy, Error, FetchRequest, FetchResponse, Renderer, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderMode {
    #[default]
    Never,
    Always,
    Auto,
}

/// Conditions applied after DOMContentLoaded, in selector, JavaScript, delay order.
/// Scripts run in the page and must themselves be trusted application code.
#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    pub wait_for_selector: Option<String>,
    /// A JavaScript expression repeatedly evaluated until it is truthy.
    pub wait_for_expression: Option<String>,
    pub wait_after_load: Duration,
    /// Run before the page's scripts, e.g. to install browser API overrides.
    pub initialization_script: Option<String>,
    /// A JavaScript expression evaluated after the wait conditions, before HTML capture.
    pub javascript: Option<String>,
}

/// One reusable Chromium process, with bounded, fresh incognito contexts per call.
/// There is intentionally no implicit/default network-security opt-in. `max_bytes`
/// limits captured HTML, not total browser memory or downloaded subresources.
/// Extra request headers are applied only to the original request's origin.
#[must_use]
pub struct NativeBrowserRenderer {
    executable: Option<PathBuf>,
    options: RenderOptions,
    sandbox: bool,
    slots: Arc<Semaphore>,
    process: Mutex<Option<Arc<BrowserProcess>>>,
}

impl NativeBrowserRenderer {
    /// Explicitly accept unrestricted browser networking. Crawl policy is enforced
    /// for main-page navigations, not for script/subresource/WebSocket destinations.
    /// This is not a security boundary for frames, workers, or other browser targets.
    pub fn trusted_network(concurrency: usize) -> Result<Self> {
        if concurrency == 0 {
            return Err(Error::Configuration(
                "browser concurrency must be positive".into(),
            ));
        }
        Ok(Self {
            executable: None,
            options: RenderOptions::default(),
            sandbox: true,
            slots: Arc::new(Semaphore::new(concurrency)),
            process: Mutex::new(None),
        })
    }

    pub fn executable(mut self, path: impl Into<PathBuf>) -> Self {
        self.executable = Some(path.into());
        self
    }

    pub fn options(mut self, options: RenderOptions) -> Self {
        self.options = options;
        self
    }

    /// Disabling Chromium's OS sandbox is unsafe; intended only for an already
    /// isolated container whose kernel cannot provide Chromium's sandbox.
    pub fn chromium_sandbox(mut self, enabled: bool) -> Self {
        self.sandbox = enabled;
        self
    }

    async fn browser(&self) -> Result<Arc<BrowserProcess>> {
        let mut process = self.process.lock().await;
        if let Some(browser) = process.as_ref() {
            tracing::debug!("Reusing Chromium process");
            return Ok(browser.clone());
        }
        let directory =
            tempfile::tempdir().map_err(|_| rendering("cannot create Chromium profile"))?;
        let executable = self
            .executable
            .clone()
            .or_else(discover_chromium)
            .ok_or_else(|| {
                rendering("Chromium not found; configure executable() or CHROME_PATH")
            })?;
        let mut command = Command::new(executable);
        command
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--remote-debugging-address=127.0.0.1",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--block-new-web-contents",
                "--disable-quic",
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
            ])
            .arg(format!("--user-data-dir={}", directory.path().display()))
            .arg("about:blank")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        if !self.sandbox {
            command.arg("--no-sandbox");
        }
        tracing::debug!("Launching Chromium process");
        let mut child = command
            .spawn()
            .map_err(|_| rendering("cannot launch Chromium"))?;
        let active_port = directory.path().join("DevToolsActivePort");
        let endpoint = loop {
            if child
                .try_wait()
                .map_err(|_| rendering("cannot inspect Chromium process"))?
                .is_some()
            {
                return Err(rendering(
                    "Chromium exited during startup (check executable and OS sandbox support)",
                ));
            }
            if let Ok(data) = tokio::fs::read_to_string(&active_port).await {
                let mut lines = data.lines();
                if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                    break format!("ws://127.0.0.1:{port}{path}");
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        tracing::debug!("Chromium debugging endpoint ready");
        let browser = Arc::new(BrowserProcess {
            endpoint,
            _child: child,
            _directory: directory,
        });
        *process = Some(browser.clone());
        Ok(browser)
    }

    async fn render_page(
        &self,
        request: FetchRequest,
        mut response: FetchResponse,
    ) -> Result<FetchResponse> {
        validate_navigation(&request.url, &*request.redirect_policy)?;
        for value in request.headers.values() {
            value
                .to_str()
                .map_err(|_| rendering("browser request headers must be UTF-8"))?;
        }
        tracing::debug!("Waiting for browser rendering slot");
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| rendering("browser closed"))?;
        tracing::debug!("Acquired browser rendering slot");
        let browser = self.browser().await?;
        let mut cdp = Cdp::connect(&browser.endpoint, request.redirect_policy.clone()).await?;
        // Context creation is completed in its own task: cancellation cannot lose
        // the context ID between the browser creating it and us installing cleanup.
        let context_browser = browser.clone();
        let policy = request.redirect_policy.clone();
        let context = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(5), async move {
                let mut control = Cdp::connect(&context_browser.endpoint, policy).await?;
                let result = control
                    .command(
                        "Target.createBrowserContext",
                        json!({"disposeOnDetach": true}),
                    )
                    .await?;
                let id = result["browserContextId"]
                    .as_str()
                    .ok_or_else(|| rendering("Chromium omitted context ID"))?
                    .to_owned();
                Ok::<_, Error>((
                    Context {
                        browser: context_browser,
                        id,
                        _permit: Some(permit),
                    },
                    control,
                ))
            })
            .await
            .map_err(|_| rendering("browser context creation deadline exceeded"))?
        })
        .await
        .map_err(|_| rendering("browser context task failed"))??;
        let (context, _control) = context;
        let target = cdp
            .command(
                "Target.createTarget",
                json!({"url":"about:blank", "browserContextId":context.id}),
            )
            .await?;
        let attached = cdp
            .command(
                "Target.attachToTarget",
                json!({"targetId":target["targetId"], "flatten":true}),
            )
            .await?;
        cdp.session = attached["sessionId"].as_str().map(str::to_owned);
        cdp.command("Page.enable", json!({})).await?;
        cdp.command("Page.setLifecycleEventsEnabled", json!({"enabled":true}))
            .await?;
        cdp.origin = Some(request.url.origin());
        cdp.headers = request.headers.clone();
        cdp.command(
            "Fetch.enable",
            json!({"patterns":[{"urlPattern":"*", "requestStage":"Request"}]}),
        )
        .await?;
        if let Some(script) = &self.options.initialization_script {
            cdp.command(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({"source":script}),
            )
            .await?;
        }
        let navigation = cdp
            .command("Page.navigate", json!({"url":request.url.as_str()}))
            .await?;
        if navigation.get("errorText").is_some() {
            return Err(rendering("Chromium navigation failed"));
        }
        let loader = navigation["loaderId"].as_str().unwrap_or("");
        tracing::debug!("Waiting for DOMContentLoaded");
        while !cdp.loaded.contains(loader) {
            cdp.receive().await?;
        }
        tracing::debug!("DOMContentLoaded received");
        if let Some(selector) = &self.options.wait_for_selector {
            tracing::debug!("Waiting for render selector");
            let expression = format!("document.querySelector({}) !== null", json!(selector));
            cdp.wait_for(&expression).await?;
        }
        if let Some(expression) = &self.options.wait_for_expression {
            tracing::debug!("Waiting for render expression");
            cdp.wait_for(expression).await?;
        }
        // Keep pumping CDP during the delay so navigation interception never stalls.
        tracing::debug!("Waiting for post-load delay");
        let delay = tokio::time::sleep(self.options.wait_after_load);
        tokio::pin!(delay);
        loop {
            tokio::select! { _ = &mut delay => break, event = cdp.receive() => { event?; } }
        }
        if let Some(script) = &self.options.javascript {
            cdp.evaluate(script).await?;
        }
        tracing::debug!("Capturing rendered HTML");
        let snapshot = cdp.evaluate(&format!("(() => {{ const html = document.documentElement.outerHTML; return {{url:location.href,html:new TextEncoder().encode(html).length <= {} ? html : null}}; }})()", request.max_bytes)).await?;
        let html = snapshot["html"]
            .as_str()
            .ok_or(Error::ResponseTooLarge(request.max_bytes))?;
        let url = Url::parse(snapshot["url"].as_str().unwrap_or(""))
            .map_err(|_| rendering("invalid rendered URL"))?;
        validate_navigation(&url, &*request.redirect_policy)?;
        response.final_url = url;
        response.body = html.to_owned().into();
        response.redirects.extend(cdp.redirects.into_iter().skip(1));
        response.headers.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("text/html; charset=utf-8"),
        );
        response.headers.remove(reqwest::header::CONTENT_LENGTH);
        response.headers.remove(reqwest::header::CONTENT_ENCODING);
        Ok(response)
    }
}

#[async_trait]
impl Renderer for NativeBrowserRenderer {
    async fn render(
        &self,
        request: FetchRequest,
        response: FetchResponse,
    ) -> Result<FetchResponse> {
        tokio::time::timeout(request.timeout, self.render_page(request, response))
            .await
            .map_err(|_| Error::Timeout("browser rendering deadline exceeded".into()))?
    }
}

struct BrowserProcess {
    endpoint: String,
    _child: Child,
    _directory: tempfile::TempDir,
}

struct Context {
    browser: Arc<BrowserProcess>,
    id: String,
    _permit: Option<OwnedSemaphorePermit>,
}

impl Drop for Context {
    fn drop(&mut self) {
        let browser = self.browser.clone();
        let id = self.id.clone();
        let permit = self._permit.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _permit = permit;
                let _ = tokio::time::timeout(Duration::from_secs(5), async {
                    let (mut socket, _) = connect_async(&browser.endpoint).await.map_err(|_| ())?;
                    socket.send(Message::Text(json!({"id":1,"method":"Target.disposeBrowserContext","params":{"browserContextId":id}}).to_string().into())).await.map_err(|_| ())?;
                    while let Some(Ok(message)) = socket.next().await {
                        if let Ok(text) = message.to_text()
                            && serde_json::from_str::<Value>(text).ok().is_some_and(|v|v["id"] == 1) { break; }
                    }
                    Ok::<_, ()>(())
                }).await;
            });
        }
    }
}

struct Cdp {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    session: Option<String>,
    policy: Arc<dyn CrawlPolicy>,
    redirects: Vec<Url>,
    loaded: HashSet<String>,
    origin: Option<url::Origin>,
    headers: reqwest::header::HeaderMap,
}

impl Cdp {
    async fn connect(endpoint: &str, policy: Arc<dyn CrawlPolicy>) -> Result<Self> {
        let (socket, _) = connect_async(endpoint)
            .await
            .map_err(|_| rendering("cannot connect to Chromium"))?;
        Ok(Self {
            socket,
            next_id: 0,
            session: None,
            policy,
            redirects: Vec::new(),
            loaded: HashSet::new(),
            origin: None,
            headers: reqwest::header::HeaderMap::new(),
        })
    }

    async fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next_id += 1;
        let mut message = json!({"id":self.next_id,"method":method,"params":params});
        if let Some(session) = &self.session {
            message["sessionId"] = json!(session);
        }
        self.socket
            .send(Message::Text(message.to_string().into()))
            .await
            .map_err(|_| rendering("Chromium connection closed"))?;
        Ok(self.next_id)
    }

    async fn command(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params).await?;
        tracing::debug!(method, id, "Chromium command sent");
        loop {
            let message = self.receive().await?;
            if message["id"] == id {
                tracing::debug!(method, id, "Chromium command received");
                if message.get("error").is_some() {
                    return Err(rendering("Chromium protocol command failed"));
                }
                return Ok(message["result"].clone());
            }
        }
    }

    async fn receive(&mut self) -> Result<Value> {
        loop {
            let message = self
                .socket
                .next()
                .await
                .ok_or_else(|| rendering("Chromium disconnected"))?
                .map_err(|_| rendering("Chromium connection failed"))?;
            let Message::Text(text) = message else {
                continue;
            };
            let message: Value =
                serde_json::from_str(&text).map_err(|_| rendering("invalid Chromium message"))?;
            if message["method"] == "Page.lifecycleEvent"
                && message["params"]["name"] == "DOMContentLoaded"
                && let Some(loader) = message["params"]["loaderId"].as_str()
            {
                self.loaded.insert(loader.to_owned());
            }
            if message["method"] == "Fetch.requestPaused" {
                let url = Url::parse(message["params"]["request"]["url"].as_str().unwrap_or(""))
                    .map_err(|_| rendering("invalid navigation URL"))?;
                let document = message["params"]["resourceType"] == "Document";
                let allowed = !document
                    || (validate_navigation(&url, &*self.policy).is_ok()
                        && self.redirects.len() < 32);
                let method = if allowed {
                    "Fetch.continueRequest"
                } else {
                    "Fetch.failRequest"
                };
                let mut params = json!({"requestId":message["params"]["requestId"]});
                if !allowed {
                    params["errorReason"] = json!("BlockedByClient");
                } else if self.origin.as_ref() == Some(&url.origin()) {
                    let mut headers = message["params"]["request"]["headers"]
                        .as_object()
                        .cloned()
                        .unwrap_or_default();
                    for (name, value) in &self.headers {
                        let value = value
                            .to_str()
                            .map_err(|_| rendering("browser request headers must be UTF-8"))?;
                        headers.retain(|key, _| !key.eq_ignore_ascii_case(name.as_str()));
                        headers.insert(name.to_string(), json!(value));
                    }
                    params["headers"] = Value::Array(
                        headers
                            .into_iter()
                            .map(|(name, value)| json!({"name":name,"value":value}))
                            .collect(),
                    );
                }
                self.send(method, params).await?;
                if !allowed {
                    return Err(rendering(
                        "navigation refused by crawl policy or redirect limit",
                    ));
                }
                if document && self.redirects.last() != Some(&url) {
                    self.redirects.push(url);
                }
            }
            return Ok(message);
        }
    }

    async fn evaluate(&mut self, expression: &str) -> Result<Value> {
        let result = self
            .command(
                "Runtime.evaluate",
                json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
            )
            .await?;
        if result.get("exceptionDetails").is_some() {
            return Err(rendering("page JavaScript evaluation failed"));
        }
        Ok(result["result"]["value"].clone())
    }

    async fn wait_for(&mut self, expression: &str) -> Result<()> {
        loop {
            if self.evaluate(&format!("Boolean({expression})")).await? == true {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

fn rendering(message: &str) -> Error {
    Error::Rendering(message.into())
}

fn validate_navigation(url: &Url, policy: &dyn CrawlPolicy) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || !policy.should_crawl(url)
    {
        return Err(rendering(
            "navigation refused by crawl policy or URL scheme",
        ));
    }
    Ok(())
}

fn discover_chromium() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CHROME_PATH") {
        return Some(path.into());
    }
    let names = [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
    ];
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            for name in names {
                let candidate = directory.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    for cache in [
        home.join(".agent-browser/browsers"),
        home.join(".cache/ms-playwright"),
        home.join(".cache/puppeteer/chrome"),
        home.join(".cache/agent-browser"),
    ] {
        if let Ok(entries) = std::fs::read_dir(cache) {
            for entry in entries.flatten() {
                for suffix in ["chrome", "chrome-linux/chrome", "chrome-linux64/chrome"] {
                    let candidate = entry.path().join(suffix);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

/// Cloudflare Browser Rendering `/content`, also accepting PHP-style `{content,url}`
/// gateways. The remote service owns all browser networking and SSRF protection.
/// Requests carry credentials only in Authorization; diagnostics never include
/// the token, endpoint, response body or request headers.
pub struct CloudflareRenderer {
    endpoint: Url,
    token: String,
    client: reqwest::Client,
}

impl CloudflareRenderer {
    pub fn new(endpoint: Url, token: impl Into<String>) -> Result<Self> {
        if !matches!(endpoint.scheme(), "http" | "https")
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return Err(Error::Configuration(
                "invalid browser rendering endpoint".into(),
            ));
        }
        let token = token.into();
        reqwest::header::HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| Error::Configuration("invalid browser rendering token".into()))?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| rendering("cannot configure browser rendering HTTP client"))?;
        Ok(Self {
            endpoint,
            token,
            client,
        })
    }
}

#[async_trait]
impl Renderer for CloudflareRenderer {
    async fn render(
        &self,
        request: FetchRequest,
        mut response: FetchResponse,
    ) -> Result<FetchResponse> {
        tokio::time::timeout(request.timeout, async {
            validate_navigation(&request.url, &*request.redirect_policy)?;
            let headers: serde_json::Map<String, Value> = request.headers.iter().map(|(key,value)| {
                let value = value.to_str().map_err(|_|rendering("browser request headers must be UTF-8"))?;
                Ok((key.to_string(),json!(value)))
            }).collect::<Result<_>>()?;
            let result = self.client.post(self.endpoint.clone()).bearer_auth(&self.token)
                .json(&json!({"url":request.url.as_str(),"setExtraHTTPHeaders":headers,"gotoOptions":{"timeout":request.timeout.as_millis().min(u32::MAX as u128) as u32}}))
                .send().await.map_err(|_|rendering("browser rendering service request failed"))?;
            if !result.status().is_success() { return Err(rendering("browser rendering service returned an unsuccessful status")); }
            let mut stream = result.bytes_stream();
            let mut body = Vec::new();
            // JSON escaping can require six bytes per HTML byte. Bound the wire
            // envelope as well as the decoded HTML, including untrusted metadata.
            let limit = request.max_bytes.saturating_mul(6).saturating_add(65536);
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|_|rendering("browser rendering service body failed"))?;
                if chunk.len() > limit.saturating_sub(body.len()) { return Err(Error::ResponseTooLarge(request.max_bytes)); }
                body.extend_from_slice(&chunk);
            }
            let data: Value = serde_json::from_slice(&body).map_err(|_|rendering("browser rendering service returned invalid JSON"))?;
            if data["success"] == false { return Err(rendering("browser rendering service reported failure")); }
            let html = data["content"].as_str().or_else(||data["result"].as_str()).or_else(||data["result"]["content"].as_str())
                .ok_or_else(||rendering("browser rendering service omitted HTML content"))?;
            if html.len() > request.max_bytes { return Err(Error::ResponseTooLarge(request.max_bytes)); }
            if let Some(url) = data["url"].as_str().or_else(||data["result"]["url"].as_str()) {
                let url = Url::parse(url).map_err(|_|rendering("browser rendering service returned invalid URL"))?;
                validate_navigation(&url, &*request.redirect_policy)?;
                if url != response.final_url { response.redirects.push(url.clone()); }
                response.final_url = url;
            }
            response.body = html.to_owned().into();
            response.headers.insert(reqwest::header::CONTENT_TYPE, reqwest::header::HeaderValue::from_static("text/html; charset=utf-8"));
            response.headers.remove(reqwest::header::CONTENT_LENGTH);
            response.headers.remove(reqwest::header::CONTENT_ENCODING);
            Ok(response)
        }).await.map_err(|_| Error::Timeout("browser rendering service deadline exceeded".into()))?
    }
}
