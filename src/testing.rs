//! Deterministic, network-free fetch fixtures. Routes are matched in registration
//! order; `*` matches any URL substring. A single response repeats, while a
//! sequence is consumed once and errors explicitly when exhausted.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use bytes::Bytes;
use reqwest::header::HeaderMap;
use url::Url;

use crate::{Error, FetchRequest, FetchResponse, Fetcher, Result};

#[derive(Clone, Debug)]
#[must_use]
pub struct FakeResponse {
    status: u16,
    body: Bytes,
    headers: HeaderMap,
    error: Option<String>,
}

impl FakeResponse {
    pub fn new(body: impl Into<Bytes>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            headers: HeaderMap::new(),
            error: None,
        }
    }

    pub fn html(body: impl Into<Bytes>) -> Self {
        let mut response = Self::new(body);
        response.headers.insert(
            "content-type",
            reqwest::header::HeaderValue::from_static("text/html; charset=utf-8"),
        );
        response
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            error: Some(message.into()),
            ..Self::new(Bytes::new())
        }
    }

    pub fn status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }

    pub fn header(mut self, name: impl AsRef<str>, value: impl AsRef<[u8]>) -> Result<Self> {
        let name = reqwest::header::HeaderName::from_bytes(name.as_ref().as_bytes())
            .map_err(|_| Error::Configuration("invalid response header name".into()))?;
        let value = reqwest::header::HeaderValue::from_bytes(value.as_ref())
            .map_err(|_| Error::Configuration("invalid response header value".into()))?;
        self.headers.append(name, value);
        Ok(self)
    }

    fn into_response(self, url: Url) -> Result<FetchResponse> {
        if let Some(message) = self.error {
            return Err(Error::Request(message));
        }
        let mut response = FetchResponse::new(url, self.status, self.body);
        response.headers = self.headers;
        Ok(response)
    }
}

#[derive(Clone, Debug)]
pub struct RecordedRequest {
    pub url: Url,
    pub headers: HeaderMap,
    pub max_bytes: usize,
    pub body_policy: crate::ResponseBodyPolicy,
    pub timeout: Duration,
}

enum Matcher {
    Exact(String),
    Glob(regex::Regex),
}

impl Matcher {
    fn new(pattern: String) -> Self {
        if !pattern.contains('*') {
            return Self::Exact(pattern);
        }
        let expression = pattern
            .split('*')
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join(".*");
        Self::Glob(
            regex::Regex::new(&format!("^{expression}$")).expect("escaped glob is valid regex"),
        )
    }

    fn matches(&self, url: &str) -> bool {
        match self {
            Self::Exact(expected) => expected == url,
            Self::Glob(pattern) => pattern.is_match(url),
        }
    }
}

enum Responses {
    Repeat(FakeResponse),
    Sequence(VecDeque<FakeResponse>),
}

struct Route {
    matcher: Matcher,
    responses: Responses,
}

#[derive(Default)]
struct State {
    routes: Vec<Route>,
    requests: Vec<RecordedRequest>,
}

/// Clones share route sequences and recorded requests. Never falls back to HTTP.
#[derive(Clone, Default)]
#[must_use]
pub struct FakeFetcher {
    state: Arc<Mutex<State>>,
}

impl FakeFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn route(self, pattern: impl Into<String>, response: FakeResponse) -> Self {
        self.state.lock().unwrap().routes.push(Route {
            matcher: Matcher::new(pattern.into()),
            responses: Responses::Repeat(response),
        });
        self
    }

    pub fn sequence(
        self,
        pattern: impl Into<String>,
        responses: impl IntoIterator<Item = FakeResponse>,
    ) -> Self {
        self.state.lock().unwrap().routes.push(Route {
            matcher: Matcher::new(pattern.into()),
            responses: Responses::Sequence(responses.into_iter().collect()),
        });
        self
    }

    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().unwrap().requests.clone()
    }
}

#[async_trait]
impl Fetcher for FakeFetcher {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse> {
        let mut state = self.state.lock().unwrap();
        state.requests.push(RecordedRequest {
            url: request.url.clone(),
            headers: request.headers,
            max_bytes: request.max_bytes,
            body_policy: request.body_policy,
            timeout: request.timeout,
        });
        let route = state
            .routes
            .iter_mut()
            .find(|route| route.matcher.matches(request.url.as_str()))
            .ok_or_else(|| Error::Request("no fake route matched the request URL".into()))?;
        let mut response = match &mut route.responses {
            Responses::Repeat(response) => response.clone(),
            Responses::Sequence(responses) => responses
                .pop_front()
                .ok_or_else(|| Error::Request("fake response sequence exhausted".into()))?,
        }
        .into_response(request.url)?;
        response.limit_body(request.max_bytes, request.body_policy)?;
        Ok(response)
    }
}
