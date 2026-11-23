//! Response-latency adaptation with independent, asynchronous origin pacing.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::time::{Instant, sleep_until};
use url::Url;

use crate::{Error, Result, Throttle};

#[derive(Debug)]
struct OriginState {
    delay: Mutex<Duration>,
    last_start: tokio::sync::Mutex<Option<Instant>>,
}

impl OriginState {
    fn new(delay: Duration) -> Self {
        Self {
            delay: Mutex::new(delay),
            last_start: tokio::sync::Mutex::new(None),
        }
    }
}

#[derive(Debug)]
struct State {
    origins: HashMap<String, Arc<OriginState>>,
    overflow: Arc<OriginState>,
}

/// Averages the last delay and response latency, clamped to configured bounds.
/// HTTP 429 and 5xx responses instead double the delay (at least 1ms).
///
/// At most `origin_capacity` origins have dedicated state. Further origins share
/// a conservative overflow lane; active origins are never evicted. Starts are
/// serialized per lane, including an initial delay. Cancelling a wait releases
/// its slot. Observations affect the next wait, not a sleep already in progress.
#[derive(Debug)]
pub struct AdaptiveThrottle {
    min_delay: Duration,
    max_delay: Duration,
    origin_capacity: usize,
    state: Mutex<State>,
}

impl Default for AdaptiveThrottle {
    fn default() -> Self {
        Self::new(Duration::from_millis(50), Duration::from_secs(5))
            .expect("default throttle bounds are valid")
    }
}

impl AdaptiveThrottle {
    pub fn new(min_delay: Duration, max_delay: Duration) -> Result<Self> {
        if min_delay > max_delay {
            return Err(Error::Configuration(
                "minimum throttle delay exceeds maximum".into(),
            ));
        }
        // Reject values that cannot be represented by the timer before wait().
        if Instant::now().checked_add(max_delay).is_none() {
            return Err(Error::Configuration(
                "maximum throttle delay exceeds timer range".into(),
            ));
        }
        Ok(Self {
            min_delay,
            max_delay,
            origin_capacity: 1024,
            state: Mutex::new(State {
                origins: HashMap::new(),
                overflow: Arc::new(OriginState::new(min_delay)),
            }),
        })
    }

    /// Sets the dedicated-origin bound before this throttle is shared.
    pub fn with_origin_capacity(mut self, capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(Error::Configuration(
                "throttle origin capacity must be positive".into(),
            ));
        }
        let state = self.state.get_mut().expect("throttle mutex poisoned");
        if state.origins.len() > capacity {
            return Err(Error::Configuration(
                "throttle already tracks more origins than capacity".into(),
            ));
        }
        self.origin_capacity = capacity;
        Ok(self)
    }

    pub fn current_delay(&self, url: &Url) -> Duration {
        let state = self.state.lock().expect("throttle mutex poisoned");
        state
            .origins
            .get(&url.origin().ascii_serialization())
            .map(|origin| *origin.delay.lock().expect("throttle mutex poisoned"))
            .unwrap_or_else(|| {
                if state.origins.len() >= self.origin_capacity {
                    *state
                        .overflow
                        .delay
                        .lock()
                        .expect("throttle mutex poisoned")
                } else {
                    self.min_delay
                }
            })
    }

    pub fn tracked_origin_count(&self) -> usize {
        self.state
            .lock()
            .expect("throttle mutex poisoned")
            .origins
            .len()
    }

    fn origin(&self, state: &mut State, url: &Url) -> Arc<OriginState> {
        let key = url.origin().ascii_serialization();
        if !state.origins.contains_key(&key) && state.origins.len() >= self.origin_capacity {
            return state.overflow.clone();
        }
        state
            .origins
            .entry(key)
            .or_insert_with(|| Arc::new(OriginState::new(self.min_delay)))
            .clone()
    }
}

#[async_trait::async_trait]
impl Throttle for AdaptiveThrottle {
    async fn wait(&self, url: &Url) {
        let origin = {
            let mut state = self.state.lock().expect("throttle mutex poisoned");
            self.origin(&mut state, url)
        };
        let mut last_start = origin.last_start.lock().await;
        let delay = *origin.delay.lock().expect("throttle mutex poisoned");
        let deadline = last_start.unwrap_or_else(Instant::now) + delay;
        sleep_until(deadline).await;
        *last_start = Some(Instant::now());
    }

    fn observe(&self, url: &Url, status: Option<u16>, elapsed: Duration) {
        let origin = {
            let mut state = self.state.lock().expect("throttle mutex poisoned");
            self.origin(&mut state, url)
        };
        let mut current_delay = origin.delay.lock().expect("throttle mutex poisoned");
        let delay = if status.is_some_and(|status| status == 429 || (500..600).contains(&status)) {
            current_delay
                .saturating_mul(2)
                .max(Duration::from_millis(1))
        } else {
            current_delay.saturating_add(elapsed) / 2
        };
        *current_delay = delay.clamp(self.min_delay, self.max_delay);
    }
}
