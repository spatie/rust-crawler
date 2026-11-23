use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{CrawlUrl, Error, Result, url_key};

#[derive(Clone, Copy, Debug)]
pub enum Outcome {
    Succeeded,
    Failed,
    Skipped,
    Mapped,
}

impl Outcome {
    fn state(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Mapped => "mapped",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StoreCounts {
    pub discovered: usize,
    pub queued: usize,
    pub in_flight: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub skipped: usize,
    pub mapped: usize,
}

#[derive(Clone, Debug, Default)]
pub struct StoreBudget {
    pub attempted: usize,
    pub elapsed_ms: u64,
}

/// One store represents one crawl. Only one scheduler may use it at a time.
/// Implementations must atomically complete a URL and enqueue its discoveries.
#[async_trait]
pub trait CrawlStore: Send + Sync {
    async fn initialize(&self, seed: &str) -> Result<()>;
    async fn enqueue(&self, urls: Vec<CrawlUrl>) -> Result<()>;
    async fn claim(&self) -> Result<Option<CrawlUrl>>;
    async fn complete(
        &self,
        url: &CrawlUrl,
        outcome: Outcome,
        discovered: Vec<CrawlUrl>,
    ) -> Result<()>;
    async fn recover(&self) -> Result<()>;
    async fn counts(&self) -> Result<StoreCounts>;
    async fn budget(&self) -> Result<StoreBudget>;
    /// Record one URL job before its first fetch, not once per retry.
    async fn record_attempt(&self) -> Result<()>;
    async fn add_elapsed(&self, elapsed: Duration) -> Result<()>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UrlState {
    Queued,
    InFlight,
    Completed,
}

#[derive(Default)]
struct MemoryState {
    seed: Option<String>,
    urls: HashMap<String, (Option<Box<CrawlUrl>>, UrlState)>,
    pending: VecDeque<String>,
    counts: StoreCounts,
    budget: StoreBudget,
}

/// Convenient for small crawls. Retains the visited set in memory.
#[derive(Default)]
pub struct MemoryStore(Mutex<MemoryState>);

impl MemoryState {
    fn enqueue(&mut self, urls: Vec<CrawlUrl>) {
        for url in urls {
            let key = url_key(&url.url);
            if let Entry::Vacant(entry) = self.urls.entry(key) {
                self.pending.push_back(entry.key().clone());
                entry.insert((Some(Box::new(url)), UrlState::Queued));
                self.counts.discovered += 1;
                self.counts.queued += 1;
            }
        }
    }
}

fn storage_error(error: impl std::fmt::Display) -> Error {
    Error::Storage(error.to_string())
}

#[async_trait]
impl CrawlStore for MemoryStore {
    async fn initialize(&self, seed: &str) -> Result<()> {
        let mut state = self.0.lock().map_err(storage_error)?;
        if state.seed.as_deref().is_some_and(|value| value != seed) {
            return Err(Error::Configuration(
                "store belongs to another seed URL".into(),
            ));
        }
        state.seed = Some(seed.to_owned());
        Ok(())
    }
    async fn enqueue(&self, urls: Vec<CrawlUrl>) -> Result<()> {
        self.0.lock().map_err(storage_error)?.enqueue(urls);
        Ok(())
    }
    async fn claim(&self) -> Result<Option<CrawlUrl>> {
        let mut state = self.0.lock().map_err(storage_error)?;
        let Some(key) = state.pending.pop_front() else {
            return Ok(None);
        };
        let (url, status) = state
            .urls
            .get_mut(&key)
            .ok_or_else(|| Error::Storage("pending URL is missing".into()))?;
        *status = UrlState::InFlight;
        let url = url
            .as_deref()
            .cloned()
            .ok_or_else(|| Error::Storage("queued URL payload is missing".into()))?;
        state.counts.queued -= 1;
        state.counts.in_flight += 1;
        Ok(Some(url))
    }
    async fn complete(
        &self,
        url: &CrawlUrl,
        outcome: Outcome,
        discovered: Vec<CrawlUrl>,
    ) -> Result<()> {
        let mut state = self.0.lock().map_err(storage_error)?;
        let entry = state
            .urls
            .get_mut(&url.url[..url::Position::AfterQuery])
            .ok_or_else(|| Error::Storage("completed URL is missing".into()))?;
        if entry.1 != UrlState::InFlight {
            return Err(Error::Storage("completed URL was not in flight".into()));
        }
        entry.1 = UrlState::Completed;
        entry.0 = None;
        state.counts.in_flight -= 1;
        add_count(&mut state.counts, outcome.state(), 1);
        state.enqueue(discovered);
        Ok(())
    }
    async fn recover(&self) -> Result<()> {
        let mut state = self.0.lock().map_err(storage_error)?;
        let mut recovered = Vec::new();
        for (key, (_, status)) in &mut state.urls {
            if *status == UrlState::InFlight {
                *status = UrlState::Queued;
                recovered.push(key.clone());
            }
        }
        state.counts.in_flight -= recovered.len();
        state.counts.queued += recovered.len();
        state.pending.extend(recovered);
        Ok(())
    }
    async fn counts(&self) -> Result<StoreCounts> {
        Ok(self.0.lock().map_err(storage_error)?.counts.clone())
    }
    async fn budget(&self) -> Result<StoreBudget> {
        Ok(self.0.lock().map_err(storage_error)?.budget.clone())
    }
    async fn record_attempt(&self) -> Result<()> {
        self.0.lock().map_err(storage_error)?.budget.attempted += 1;
        Ok(())
    }
    async fn add_elapsed(&self, elapsed: Duration) -> Result<()> {
        let mut state = self.0.lock().map_err(storage_error)?;
        state.budget.elapsed_ms = state.budget.elapsed_ms.saturating_add(duration_ms(elapsed));
        Ok(())
    }
}

/// Disk-backed frontier and exact deduplication. SQLite operations run on Tokio's
/// blocking pool. A database is exclusively leased while its store is open.
pub struct SqliteStore {
    connection: Arc<Mutex<Connection>>,
    _lease: std::fs::File,
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lease = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(Path::new(&lock_path))
            .map_err(storage_error)?;
        lease
            .try_lock()
            .map_err(|_| Error::Storage("checkpoint is already open by another crawler".into()))?;
        let connection = Connection::open(path).map_err(storage_error)?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(storage_error)?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA cache_size=-2048;
            CREATE TABLE IF NOT EXISTS metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS urls (id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, payload TEXT NOT NULL, state TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS urls_state ON urls(state, id);
            CREATE TABLE IF NOT EXISTS counts (state TEXT PRIMARY KEY, total INTEGER NOT NULL);
            CREATE TRIGGER IF NOT EXISTS urls_insert AFTER INSERT ON urls BEGIN
                INSERT INTO counts VALUES (NEW.state,1) ON CONFLICT(state) DO UPDATE SET total=total+1;
            END;
            CREATE TRIGGER IF NOT EXISTS urls_update AFTER UPDATE OF state ON urls WHEN OLD.state != NEW.state BEGIN
                UPDATE counts SET total=total-1 WHERE state=OLD.state;
                INSERT INTO counts VALUES (NEW.state,1) ON CONFLICT(state) DO UPDATE SET total=total+1;
            END;").map_err(storage_error)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            _lease: lease,
        })
    }

    async fn call<T: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let connection = self.connection.clone();
        tokio::task::spawn_blocking(move || {
            let mut connection = connection.lock().map_err(storage_error)?;
            action(&mut connection)
        })
        .await
        .map_err(storage_error)?
    }
}

fn insert_urls(connection: &Connection, urls: Vec<CrawlUrl>) -> Result<()> {
    let mut insert = connection
        .prepare_cached("INSERT OR IGNORE INTO urls (key,payload,state) VALUES (?1,?2,'queued')")
        .map_err(storage_error)?;
    for url in urls {
        insert
            .execute(params![
                url_key(&url.url),
                serde_json::to_string(&url).map_err(storage_error)?
            ])
            .map_err(storage_error)?;
    }
    Ok(())
}

#[async_trait]
impl CrawlStore for SqliteStore {
    async fn initialize(&self, seed: &str) -> Result<()> {
        let seed = seed.to_owned();
        self.call(move |connection| {
            let existing: Option<String> = connection
                .query_row("SELECT value FROM metadata WHERE key='seed'", [], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(storage_error)?;
            if existing.as_ref().is_some_and(|value| value != &seed) {
                return Err(Error::Configuration(
                    "checkpoint belongs to another seed URL".into(),
                ));
            }
            connection
                .execute("INSERT OR IGNORE INTO metadata VALUES ('seed',?1)", [&seed])
                .map_err(storage_error)?;
            Ok(())
        })
        .await
    }
    async fn enqueue(&self, urls: Vec<CrawlUrl>) -> Result<()> {
        self.call(move |connection| {
            let tx = connection.transaction().map_err(storage_error)?;
            insert_urls(&tx, urls)?;
            tx.commit().map_err(storage_error)
        })
        .await
    }
    async fn claim(&self) -> Result<Option<CrawlUrl>> {
        self.call(|connection| {
            let tx = connection.transaction().map_err(storage_error)?;
            let found: Option<(i64, String)> = tx
                .query_row(
                    "SELECT id,payload FROM urls WHERE state='queued' ORDER BY id LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(storage_error)?;
            let Some((id, payload)) = found else {
                return Ok(None);
            };
            tx.execute("UPDATE urls SET state='in_flight' WHERE id=?1", [id])
                .map_err(storage_error)?;
            let url = serde_json::from_str(&payload).map_err(storage_error)?;
            tx.commit().map_err(storage_error)?;
            Ok(Some(url))
        })
        .await
    }
    async fn complete(
        &self,
        url: &CrawlUrl,
        outcome: Outcome,
        discovered: Vec<CrawlUrl>,
    ) -> Result<()> {
        let key = url_key(&url.url);
        self.call(move |connection| {
            let tx = connection.transaction().map_err(storage_error)?;
            if tx
                .execute(
                    "UPDATE urls SET state=?1 WHERE key=?2 AND state='in_flight'",
                    params![outcome.state(), key],
                )
                .map_err(storage_error)?
                != 1
            {
                return Err(Error::Storage("completed URL was not in flight".into()));
            }
            insert_urls(&tx, discovered)?;
            tx.commit().map_err(storage_error)
        })
        .await
    }
    async fn recover(&self) -> Result<()> {
        self.call(|connection| {
            connection
                .execute("UPDATE urls SET state='queued' WHERE state='in_flight'", [])
                .map_err(storage_error)?;
            Ok(())
        })
        .await
    }
    async fn counts(&self) -> Result<StoreCounts> {
        self.call(|connection| {
            let mut counts = StoreCounts::default();
            let mut statement = connection
                .prepare("SELECT state,total FROM counts")
                .map_err(storage_error)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })
                .map_err(storage_error)?;
            for row in rows {
                let (state, n) = row.map_err(storage_error)?;
                let n = usize::try_from(n).map_err(storage_error)?;
                counts.discovered += n;
                add_count(&mut counts, &state, n);
            }
            Ok(counts)
        })
        .await
    }
    async fn budget(&self) -> Result<StoreBudget> {
        self.call(|connection| {
            let read = |key| -> Result<u64> {
                let value: Option<String> = connection
                    .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                        row.get(0)
                    })
                    .optional()
                    .map_err(storage_error)?;
                value
                    .map(|value| value.parse().map_err(storage_error))
                    .transpose()
                    .map(|value| value.unwrap_or(0))
            };
            Ok(StoreBudget {
                attempted: usize::try_from(read("attempted")?).map_err(storage_error)?,
                elapsed_ms: read("elapsed_ms")?,
            })
        })
        .await
    }
    async fn record_attempt(&self) -> Result<()> {
        self.call(|connection| {
            connection.execute(
                "INSERT INTO metadata (key,value) VALUES ('attempted','1') ON CONFLICT(key) DO UPDATE SET value=CAST(value AS INTEGER)+1", []
            ).map_err(storage_error)?;
            Ok(())
        }).await
    }
    async fn add_elapsed(&self, elapsed: Duration) -> Result<()> {
        let elapsed = i64::try_from(duration_ms(elapsed)).map_err(storage_error)?;
        self.call(move |connection| {
            connection.execute(
                "INSERT INTO metadata (key,value) VALUES ('elapsed_ms',?1) ON CONFLICT(key) DO UPDATE SET value=CAST(value AS INTEGER)+?1", [elapsed]
            ).map_err(storage_error)?;
            Ok(())
        }).await
    }
}

fn duration_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}

fn add_count(counts: &mut StoreCounts, state: &str, count: usize) {
    match state {
        "queued" => counts.queued += count,
        "in_flight" => counts.in_flight += count,
        "succeeded" => counts.succeeded += count,
        "failed" => counts.failed += count,
        "skipped" => counts.skipped += count,
        "mapped" => counts.mapped += count,
        _ => {}
    }
}
