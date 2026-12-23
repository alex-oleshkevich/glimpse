use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gettextrs::gettext;

use super::{Tokens, hashed_key, launch, remember, token};
use crate::host::{
    ActionSpec, ActivationId, Effect, Event, Filter, Kind, Manifest, Outcome, PageKind, PageSpec,
    Plugin, Query, RowSpec, Sink,
};

pub const HISTORY: usize = 50;
const HISTORY_KEY: &str = "history";

pub struct Shell {
    tokens: Tokens,
    history: Arc<Mutex<Vec<String>>>,
    lines: Mutex<HashMap<String, String>>,
}

impl Shell {
    pub fn new(tokens: Tokens) -> Self {
        Self {
            tokens,
            history: Arc::default(),
            lines: Mutex::default(),
        }
    }

    fn line(&self, key: &str) -> Option<String> {
        self.lines.lock().ok()?.get(key).cloned()
    }

    fn row(&self, line: &str) -> RowSpec {
        let key = hashed_key("line", &line);
        if let Ok(mut lines) = self.lines.lock() {
            lines.insert(key.clone(), line.to_owned());
        }
        RowSpec {
            icon: Some("utilities-terminal-symbolic".to_owned()),
            actions: vec![
                ActionSpec::new("run", gettext("Run"), Effect::Run),
                ActionSpec::new("terminal", gettext("Run in terminal"), Effect::Run),
                ActionSpec::new(
                    "copy",
                    gettext("Copy command"),
                    Effect::Copy(line.to_owned()),
                ),
            ],
            ..RowSpec::new(key, Kind::Menu, line)
        }
    }

    fn history_lines(&self) -> Vec<String> {
        self.history
            .lock()
            .map(|history| history.clone())
            .unwrap_or_default()
    }
}

impl Plugin for Shell {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "shell",
            title: gettext("Shell"),
            icon: "utilities-terminal-symbolic".to_owned(),
            prefix: Some(">"),
            priority: 60,
            global: false,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let line = query.text.strip_prefix('>').unwrap_or(&query.text).trim();
        let rows = if !line.is_empty() {
            vec![self.row(line)]
        } else if self.history_lines().is_empty() {
            Vec::new()
        } else {
            let title = gettext("Shell history");
            vec![RowSpec {
                icon: Some("document-open-recent-symbolic".to_owned()),
                actions: vec![ActionSpec::new(
                    "open",
                    gettext("Open"),
                    Effect::Push {
                        title: title.clone(),
                    },
                )],
                ..RowSpec::new(HISTORY_KEY, Kind::Menu, title)
            }]
        };
        sink.answer(&query, rows);
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        if key == HISTORY_KEY {
            let rows = self
                .history_lines()
                .iter()
                .map(|line| self.row(line))
                .collect();
            return sink.send(Event::Push {
                activation,
                page: PageSpec {
                    kind: PageKind::List,
                    title: gettext("Shell history"),
                    placeholder: gettext("Filter history"),
                    filter: Filter::Host,
                },
                rows,
            });
        }
        let terminal = match action.as_str() {
            "run" => false,
            "terminal" => true,
            _ => return sink.finish(activation, Outcome::Keep),
        };
        let Some(line) = self.line(&key) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let token = token(&self.tokens).await;
        let history = self.history.clone();
        let ran = tokio::spawn(async move {
            if launch::run(line.clone(), terminal, token).await.is_err() {
                let message = gettext("Could not run the command");
                return sink.finish(activation, Outcome::Failed(message));
            }
            if let Ok(mut history) = history.lock() {
                remember(&mut history, &line, HISTORY);
            }
            sink.finish(activation, Outcome::Hide);
        });
        let _ = ran.await;
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        if !shown && let Ok(mut lines) = self.lines.lock() {
            lines.clear();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/shell.rs"]
pub(crate) mod tests;
