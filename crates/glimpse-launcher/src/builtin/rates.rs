use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate};
use serde::Deserialize;
use tokio::sync::watch;

const URL: &str = "https://api.frankfurter.dev/v1/latest";
const AGENT: &str = concat!("glimpse/", env!("CARGO_PKG_VERSION"));
const BODY_MAX: usize = 65_536;
const FETCH_LIMIT: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(300);

#[derive(Deserialize)]
pub struct Table {
    pub rates: HashMap<String, f64>,
}

#[derive(Default)]
struct State {
    table: Option<(NaiveDate, Table)>,
    failed: Option<Instant>,
    flight: Option<watch::Receiver<()>>,
}

impl State {
    fn fresh(&self) -> bool {
        let today = Local::now().date_naive();
        self.table.as_ref().is_some_and(|(day, _)| *day == today)
    }
}

#[derive(Clone)]
pub struct Rates {
    state: Arc<Mutex<State>>,
    path: Option<PathBuf>,
    url: String,
}

struct Handler {
    state: Arc<Mutex<State>>,
    missed: Arc<AtomicBool>,
}

impl fend_core::ExchangeRateFnV2 for Handler {
    fn relative_to_base_currency(
        &self,
        currency: &str,
        _options: &fend_core::ExchangeRateFnV2Options,
    ) -> Result<f64, Box<dyn std::error::Error + Send + Sync>> {
        let state = lock(&self.state);
        if !state.fresh() {
            self.missed.store(true, Ordering::Relaxed);
        }
        state
            .table
            .as_ref()
            .and_then(|(_, table)| table.rates.get(currency).copied())
            .ok_or_else(|| "no exchange rate".into())
    }
}

impl Default for Rates {
    fn default() -> Self {
        Self::new()
    }
}

impl Rates {
    pub fn new() -> Self {
        let path = glimpse_config::cache_dir().map(|dir| dir.join("launcher").join("rates.json"));
        Self::at(path, URL.to_owned())
    }

    fn at(path: Option<PathBuf>, url: String) -> Self {
        Self {
            state: Arc::default(),
            path,
            url,
        }
    }

    pub fn handler(
        &self,
        missed: Arc<AtomicBool>,
    ) -> impl fend_core::ExchangeRateFnV2 + Send + Sync + 'static {
        Handler {
            state: self.state.clone(),
            missed,
        }
    }

    pub async fn ensure(&self) -> bool {
        let mut flight = {
            let mut state = lock(&self.state);
            if state.fresh() {
                return true;
            }
            match &state.flight {
                Some(flight) if flight.has_changed().is_ok() => flight.clone(),
                _ if state.failed.is_some_and(|at| at.elapsed() < RETRY) => {
                    return false;
                }
                _ => {
                    let (landed, flight) = watch::channel(());
                    state.flight = Some(flight.clone());
                    let rates = self.clone();
                    tokio::spawn(async move {
                        rates.load().await;
                        drop(landed);
                    });
                    flight
                }
            }
        };
        let _ = flight.changed().await;
        lock(&self.state).table.is_some()
    }

    async fn load(&self) {
        if let Some(path) = &self.path
            && let Some(cached) = read(path).await
        {
            let mut state = lock(&self.state);
            state.table = Some(cached);
            if state.fresh() {
                return;
            }
        }
        let Some((body, table)) = self.fetch().await else {
            lock(&self.state).failed = Some(Instant::now());
            return;
        };
        if let Some(path) = &self.path
            && let Err(error) = store(path, &body).await
        {
            tracing::debug!(%error, "exchange rates were not cached");
        }
        let mut state = lock(&self.state);
        state.table = Some((Local::now().date_naive(), table));
        state.failed = None;
    }

    async fn fetch(&self) -> Option<(String, Table)> {
        let client = reqwest::Client::builder()
            .user_agent(AGENT)
            .timeout(FETCH_LIMIT)
            .build()
            .ok()?;
        let response = client.get(&self.url).send().await.ok()?;
        let mut response = response.error_for_status().ok()?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if body.len() + chunk.len() > BODY_MAX {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        let body = String::from_utf8(body).ok()?;
        let table = parse(&body)?;
        Some((body, table))
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn read(path: &Path) -> Option<(NaiveDate, Table)> {
    let metadata = tokio::fs::metadata(path).await.ok()?;
    if metadata.len() > BODY_MAX as u64 {
        return None;
    }
    let day = DateTime::<Local>::from(metadata.modified().ok()?).date_naive();
    let table = parse(&tokio::fs::read_to_string(path).await.ok()?)?;
    Some((day, table))
}

async fn store(path: &Path, body: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    tokio::fs::write(&temporary, body).await?;
    tokio::fs::rename(&temporary, path).await
}

pub fn parse(body: &str) -> Option<Table> {
    if body.len() > BODY_MAX {
        return None;
    }
    let mut table: Table = serde_json::from_str(body).ok()?;
    if !table
        .rates
        .values()
        .all(|rate| rate.is_finite() && *rate > 0.0)
    {
        return None;
    }
    table.rates.insert("EUR".to_owned(), 1.0);
    Some(table)
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/rates.rs"]
pub(crate) mod tests;
