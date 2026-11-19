use std::{collections::BTreeMap, time::Duration};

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
    #[error("response exceeds {0} bytes")]
    ResponseTooLarge(usize),
    #[error("storage failed: {0}")]
    Storage(String),
    #[error("extraction failed: {0}")]
    Extraction(String),
    #[error("rendering failed: {0}")]
    Rendering(String),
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub url: Url,
    pub final_url: Url,
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub redirects: Vec<Url>,
    pub discovered: CrawlUrl,
    pub body: String,
    pub document: Document,
    pub attempts: usize,
    pub timings: Timings,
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
    pub elapsed_ms: u64,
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
        attempts: usize,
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
    let mut url = url.clone();
    url.set_fragment(None);
    url.to_string()
}
