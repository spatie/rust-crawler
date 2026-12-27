use std::{borrow::Cow, net::SocketAddr, time::Duration};

use bytes::Bytes;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Document, ResourceType};

/// Errors from configuration, storage, fetching, rendering or extraction.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid configuration: {0}")]
    Configuration(String),
    #[error("request failed: {0}")]
    Request(String),
    #[error("request timed out: {0}")]
    Timeout(String),
    #[error("connection failed: {0}")]
    Connection(String),
    #[error("request refused: {0}")]
    Policy(String),
    #[error("HTTP {0}")]
    HttpStatus(u16),
    #[error("response exceeds {0} bytes")]
    ResponseTooLarge(usize),
    #[error("storage failed: {0}")]
    Storage(String),
    #[error("extraction failed: {0}")]
    Extraction(String),
    #[error("rendering failed: {0}")]
    Rendering(String),
}

impl Error {
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::Configuration(_) => FailureKind::Configuration,
            Self::Request(_) => FailureKind::Unknown,
            Self::Timeout(_) => FailureKind::Timeout,
            Self::Connection(_) => FailureKind::Connection,
            Self::Policy(_) => FailureKind::Policy,
            Self::HttpStatus(_) => FailureKind::Http,
            Self::ResponseTooLarge(_) => FailureKind::ResponseTooLarge,
            Self::Storage(_) => FailureKind::Storage,
            Self::Extraction(_) => FailureKind::Extraction,
            Self::Rendering(_) => FailureKind::Rendering,
        }
    }
}

/// Machine-readable failure cause, independent of diagnostic wording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// Unclassified transport errors, including custom `Error::Request` errors
    /// and records written before classification was available.
    #[default]
    Unknown,
    Timeout,
    /// Connection establishment failed. This includes DNS and TLS failures
    /// reported by reqwest's `is_connect`, not just refused TCP connections.
    Connection,
    Http,
    Policy,
    ResponseTooLarge,
    Extraction,
    Rendering,
    Configuration,
    Storage,
}

pub type Result<T> = std::result::Result<T, Error>;

/// A URL's first discovery. Deduplication does not discard its original spelling.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrawlUrl {
    pub url: Url,
    pub found_on: Option<Url>,
    pub link_text: Option<String>,
    pub depth: usize,
    pub resource_type: ResourceType,
}

impl CrawlUrl {
    pub fn seed(url: Url) -> Self {
        Self {
            url,
            found_on: None,
            link_text: None,
            depth: 0,
            resource_type: ResourceType::Link,
        }
    }
}

/// Timing of completed stages. Durations are serialized as milliseconds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Timings {
    pub fetch_ms: u64,
    pub render_ms: u64,
    pub extract_ms: u64,
}

/// Transport measurements, not estimates. Unavailable connection phases are
/// `None`, including phases not exposed by the selected transport.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TransferStatistics {
    pub dns_ms: Option<u64>,
    pub connect_ms: Option<u64>,
    pub tls_ms: Option<u64>,
    pub ttfb_ms: Option<u64>,
    pub total_ms: u64,
    pub redirect_ms: u64,
    pub remote_addr: Option<SocketAddr>,
    pub downloaded_bytes: usize,
    pub uploaded_bytes: usize,
}

impl TransferStatistics {
    pub fn download_bytes_per_second(&self) -> Option<f64> {
        (self.total_ms > 0).then_some(self.downloaded_bytes as f64 * 1000.0 / self.total_ms as f64)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub url: Url,
    pub final_url: Url,
    pub status: u16,
    #[serde(with = "crate::fetch::header_map")]
    pub headers: HeaderMap,
    pub redirects: Vec<Url>,
    pub discovered: CrawlUrl,
    #[serde(with = "body_bytes")]
    pub body: Bytes,
    pub document: Document,
    pub attempts: usize,
    pub timings: Timings,
    pub statistics: TransferStatistics,
}

impl Page {
    /// Decode only when needed; the original response bytes remain available.
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.body)
    }

    /// Parse on demand. Keep the returned DOM to query it repeatedly without
    /// reparsing; the streamed page does not retain another DOM in memory.
    pub fn dom(&self) -> scraper::Html {
        scraper::Html::parse_document(&self.text())
    }

    pub fn is_successful(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn is_redirect(&self) -> bool {
        (300..400).contains(&self.status)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrawlFailure {
    pub url: CrawlUrl,
    pub error: String,
    #[serde(default)]
    pub kind: FailureKind,
    pub attempts: usize,
    /// Present for HTTP failures; transport failures have no HTTP response.
    pub response: Option<Box<crate::FetchResponse>>,
    pub timings: Timings,
}

/// Control emission and discovery after extraction without replacing the
/// scheduler or its network and persistence safeguards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PageAction {
    #[default]
    Continue,
    Skip(String),
    Stop,
}

#[async_trait::async_trait]
pub trait CrawlHandler: Send + Sync {
    async fn page(&self, _page: &mut Page) -> Result<PageAction> {
        Ok(PageAction::Continue)
    }

    async fn failed(&self, _failure: &mut CrawlFailure) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Progress {
    pub discovered: usize,
    pub queued: usize,
    pub in_flight: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub skipped: usize,
    pub retries: usize,
    /// Page fetch jobs started across all executions, excluding retries.
    pub attempted: usize,
    pub mapped: usize,
    /// Malformed references reported in this execution, not fetched URLs.
    pub malformed: usize,
    pub elapsed_ms: u64,
    pub total_elapsed_ms: u64,
}

impl Progress {
    /// A snapshot with fixed metric names and no high-cardinality URL labels.
    /// Export this from `on_event` or an application's existing metrics server.
    pub fn prometheus(&self) -> String {
        let values = [
            ("discovered", self.discovered),
            ("queued", self.queued),
            ("in_flight", self.in_flight),
            ("succeeded", self.succeeded),
            ("failed", self.failed),
            ("skipped", self.skipped),
            ("retries", self.retries),
            ("attempted", self.attempted),
            ("mapped", self.mapped),
            ("malformed", self.malformed),
        ];
        let mut text = String::new();
        for (name, value) in values {
            text.push_str(&format!(
                "# TYPE crawler_{name} gauge\ncrawler_{name} {value}\n"
            ));
        }
        text.push_str(&format!(
            "# TYPE crawler_elapsed_seconds gauge\ncrawler_elapsed_seconds {}\n",
            self.elapsed_ms as f64 / 1000.0
        ));
        text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Completed,
    PageLimit,
    TimeLimit,
    Stopped,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum CrawlEvent {
    Started {
        progress: Progress,
    },
    Page {
        page: Box<Page>,
        progress: Progress,
    },
    Failed {
        url: CrawlUrl,
        error: String,
        #[serde(default)]
        kind: FailureKind,
        attempts: usize,
        response: Option<Box<crate::FetchResponse>>,
        timings: Timings,
        progress: Progress,
    },
    MalformedUrl {
        url: String,
        found_on: Url,
        error: String,
        #[serde(default)]
        resource_type: ResourceType,
        #[serde(default)]
        link_text: Option<String>,
        progress: Progress,
    },
    /// Mapping records a URL without claiming to have fetched its content.
    Discovered {
        url: CrawlUrl,
        progress: Progress,
    },
    Skipped {
        url: CrawlUrl,
        reason: String,
        progress: Progress,
    },
    Finished {
        reason: FinishReason,
        progress: Progress,
        error: Option<String>,
    },
}

/// URL policy is evaluated before enqueueing and again when resuming a crawl.
pub trait CrawlPolicy: Send + Sync {
    fn should_crawl(&self, url: &Url) -> bool;
}

impl<F: Fn(&Url) -> bool + Send + Sync> CrawlPolicy for F {
    fn should_crawl(&self, url: &Url) -> bool {
        self(url)
    }
}

/// Scheduling is asynchronous; a throttle never blocks an executor thread.
#[async_trait::async_trait]
pub trait Throttle: Send + Sync {
    async fn wait(&self, url: &Url);
    fn observe(&self, _url: &Url, _status: Option<u16>, _elapsed: Duration) {}
}

/// The normalized identity used by the built-in stores. Query order and trailing
/// slashes are preserved because servers may give them different meanings.
pub fn url_key(url: &Url) -> String {
    url[..url::Position::AfterQuery].to_owned()
}

pub(crate) mod body_bytes {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use bytes::Bytes;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    #[derive(Serialize, Deserialize)]
    struct Binary {
        base64: String,
    }

    pub fn serialize<S: Serializer>(
        body: &Bytes,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        match std::str::from_utf8(body) {
            Ok(text) => serializer.serialize_str(text),
            Err(_) => Binary {
                base64: STANDARD.encode(body),
            }
            .serialize(serializer),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Bytes, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Body {
            Text(String),
            Binary(Binary),
        }
        match Body::deserialize(deserializer)? {
            Body::Text(text) => Ok(text.into()),
            Body::Binary(binary) => STANDARD
                .decode(binary.base64)
                .map(Bytes::from)
                .map_err(D::Error::custom),
        }
    }
}
