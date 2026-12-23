use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use gettextrs::gettext;
use gio_unix::{DesktopAppInfo, prelude::*};
use tokio::sync::{Notify, watch};

use super::{Tokens, launch, remember, token};
use crate::host::row::valid_key;
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, Query, ROOT_ROWS_MAX,
    Ranker, RowSpec, Scope, Sink, rank,
};

pub const RECENT: usize = 20;

type Index = watch::Receiver<Option<Arc<Vec<RowSpec>>>>;
type Held = Arc<Mutex<Option<(Query, Sink)>>>;

type Names = Arc<Mutex<HashMap<String, String>>>;

pub struct Apps {
    index: Index,
    names: Names,
    recent: Arc<Mutex<Vec<String>>>,
    start: Held,
    tokens: Tokens,
}

impl Apps {
    pub fn new(tokens: Tokens, changed: Arc<Notify>) -> Self {
        let (publish, index) = watch::channel(None);
        let recent = Arc::new(Mutex::new(Vec::new()));
        let start = Held::default();
        let names = Names::default();
        tokio::spawn(follow(
            publish,
            names.clone(),
            recent.clone(),
            start.clone(),
            changed,
        ));
        Self {
            index,
            names,
            recent,
            start,
            tokens,
        }
    }

    fn recent(&self) -> Vec<String> {
        copied(&self.recent)
    }

    fn name(&self, id: &str) -> String {
        self.names
            .lock()
            .ok()
            .and_then(|names| names.get(id).cloned())
            .unwrap_or_else(|| id.to_owned())
    }
}

pub fn row(id: &str, info: &DesktopAppInfo) -> Option<RowSpec> {
    if !info.should_show() || info.is_hidden() {
        return None;
    }
    let executable = info
        .executable()
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned);
    let keywords = info
        .generic_name()
        .map(String::from)
        .into_iter()
        .chain(executable)
        .chain(info.keywords().into_iter().map(String::from))
        .filter(|keyword| !keyword.is_empty())
        .collect();
    Some(RowSpec {
        icon: info
            .icon()
            .and_then(|icon| IconExt::to_string(&icon))
            .map(String::from),
        keywords,
        actions: vec![ActionSpec::new("open", gettext("Open"), Effect::Run)],
        ..RowSpec::new(id, Kind::Menu, info.display_name())
    })
}

pub fn relevance(id: &str, recent: &[String]) -> f32 {
    recent
        .iter()
        .position(|held| held == id)
        .map_or(0.0, |index| RECENT.saturating_sub(index) as f32)
}

pub fn start_rows(index: &[RowSpec], recent: &[String]) -> Vec<RowSpec> {
    let mut rows: Vec<RowSpec> = recent
        .iter()
        .filter_map(|id| index.iter().find(|row| row.key == *id))
        .cloned()
        .collect();
    let mut rest: Vec<&RowSpec> = index
        .iter()
        .filter(|row| !recent.contains(&row.key))
        .collect();
    rest.sort_by_cached_key(|row| row.title.to_lowercase());
    rows.extend(rest.into_iter().take(RECENT).cloned());
    rows.truncate(RECENT);
    for row in &mut rows {
        row.relevance = relevance(&row.key, recent);
    }
    rows
}

pub fn top(index: &[RowSpec], recent: &[String], text: &str) -> Vec<RowSpec> {
    let mut found: Vec<(u32, f32, &RowSpec)> = Ranker::with(|ranker| {
        index
            .iter()
            .filter_map(|row| {
                let score = ranker.score(text, row)?;
                Some((score, relevance(&row.key, recent), row))
            })
            .collect()
    });
    found.sort_by(|left, right| rank::order((left.0, left.1), (right.0, right.1)));
    found.truncate(ROOT_ROWS_MAX);
    found
        .into_iter()
        .map(|(_, relevance, row)| RowSpec {
            relevance,
            ..row.clone()
        })
        .collect()
}

fn copied(recent: &Mutex<Vec<String>>) -> Vec<String> {
    recent.lock().map(|held| held.clone()).unwrap_or_default()
}

fn answer_start(start: &Held, index: &[RowSpec], recent: &[String]) {
    if let Ok(held) = start.lock()
        && let Some((query, sink)) = held.as_ref()
    {
        sink.answer(query, start_rows(index, recent));
    }
}

fn recent_path() -> Option<PathBuf> {
    glimpse_config::state_dir().map(|dir| dir.join("launcher").join("recent-apps"))
}

async fn load() -> Vec<String> {
    let Some(path) = recent_path() else {
        return Vec::new();
    };
    let Ok(text) = tokio::fs::read_to_string(&path).await else {
        return Vec::new();
    };
    text.lines()
        .filter(|id| valid_key(id) && id.ends_with(".desktop"))
        .take(RECENT)
        .map(str::to_owned)
        .collect()
}

async fn save(recent: &[String]) {
    let Some(path) = recent_path() else {
        return;
    };
    if let Some(dir) = path.parent()
        && let Err(error) = tokio::fs::create_dir_all(dir).await
    {
        tracing::warn!(%error, "cannot create the launcher state directory");
        return;
    }
    let text: String = recent.iter().map(|id| format!("{id}\n")).collect();
    if let Err(error) = tokio::fs::write(&path, text).await {
        tracing::warn!(%error, "cannot save the recent applications");
    }
}

fn index() -> Vec<RowSpec> {
    gio::AppInfo::all()
        .into_iter()
        .filter_map(|info| {
            let info = info.downcast::<DesktopAppInfo>().ok()?;
            row(&info.id()?, &info)
        })
        .collect()
}

async fn follow(
    publish: watch::Sender<Option<Arc<Vec<RowSpec>>>>,
    names: Names,
    recent: Arc<Mutex<Vec<String>>>,
    start: Held,
    changed: Arc<Notify>,
) {
    let loaded = load().await;
    if let Ok(mut held) = recent.lock() {
        *held = loaded;
    }
    loop {
        match tokio::task::spawn_blocking(index).await {
            Ok(rows) => {
                if let Ok(mut names) = names.lock() {
                    names.extend(rows.iter().map(|row| (row.key.clone(), row.title.clone())));
                }
                let rows = Arc::new(rows);
                if publish.send(Some(rows.clone())).is_err() {
                    return;
                }
                answer_start(&start, &rows, &copied(&recent));
            }
            Err(error) => tracing::warn!(%error, "cannot index the applications"),
        }
        changed.notified().await;
    }
}

impl Plugin for Apps {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "apps",
            title: gettext("Applications"),
            icon: "view-app-grid-symbolic".to_owned(),
            prefix: None,
            priority: 80,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.scope == Scope::Root && query.text.is_empty() {
            if let Ok(mut held) = self.start.lock() {
                if let Some(index) = self.index.borrow().as_ref() {
                    sink.answer(&query, start_rows(index, &self.recent()));
                }
                *held = Some((query, sink));
            }
            return;
        }
        if query.text.trim().is_empty() {
            return sink.answer(&query, Vec::new());
        }
        let mut index = self.index.clone();
        let ready = index
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|held| held.clone());
        let rows = ready
            .map(|index| {
                let recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
                top(&index, &recent, &query.text)
            })
            .unwrap_or_default();
        sink.answer(&query, rows);
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        if action != "open" {
            return sink.finish(activation, Outcome::Keep);
        }
        let name = self.name(&key);
        let token = token(&self.tokens).await;
        let (recent, index, start) = (self.recent.clone(), self.index.clone(), self.start.clone());
        let launched = tokio::spawn(async move {
            if launch::open(key.clone(), token).await.is_err() {
                let message = gettext("Could not open {app}").replace("{app}", &name);
                return sink.finish(activation, Outcome::Failed(message));
            }
            let recent = match recent.lock() {
                Ok(mut held) => {
                    remember(&mut held, &key, RECENT);
                    held.clone()
                }
                Err(_) => Vec::new(),
            };
            save(&recent).await;
            let index = index.borrow().clone();
            if let Some(index) = index {
                answer_start(&start, &index, &recent);
            }
            sink.finish(activation, Outcome::Hide);
        });
        let _ = launched.await;
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/apps.rs"]
pub(crate) mod tests;
