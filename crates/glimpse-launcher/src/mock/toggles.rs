use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gettextrs::gettext;
use tokio::task::JoinHandle;

use crate::host::{
    ActivationId, Kind, Manifest, Outcome, Plugin, Query, Ranker, RowSpec, Scope, Sink,
};

const CONFIRM: Duration = Duration::from_millis(600);
const ELSEWHERE: Duration = Duration::from_secs(6);
const FLIPPED_ELSEWHERE: &[&str] = &["night-light", "dark-style", "dnd"];
const FAILS: &str = "dnd";

struct Spec {
    key: &'static str,
    icon: &'static str,
    keywords: &'static [&'static str],
    unavailable: bool,
}

const TOGGLES: &[Spec] = &[
    Spec {
        key: "night-light",
        icon: "night-light-symbolic",
        keywords: &["blue light", "warm", "redshift"],
        unavailable: false,
    },
    Spec {
        key: "dark-style",
        icon: "preferences-desktop-appearance-symbolic",
        keywords: &["theme", "dark mode", "appearance"],
        unavailable: false,
    },
    Spec {
        key: "dnd",
        icon: "notifications-disabled-symbolic",
        keywords: &["notifications", "quiet", "focus"],
        unavailable: false,
    },
    Spec {
        key: "bluetooth",
        icon: "bluetooth-symbolic",
        keywords: &["devices", "headphones"],
        unavailable: true,
    },
];

fn title(key: &str) -> String {
    match key {
        "night-light" => gettext("Night light"),
        "dark-style" => gettext("Dark style"),
        "dnd" => gettext("Do not disturb"),
        _ => gettext("Bluetooth"),
    }
}

fn subtitle(key: &str) -> String {
    match key {
        "night-light" => gettext("Warmer colors at night"),
        "dark-style" => gettext("Dark colors in apps"),
        "dnd" => gettext("Silence notifications"),
        _ => gettext("Wireless devices"),
    }
}

type Backend = Arc<Mutex<HashMap<&'static str, bool>>>;

pub struct Toggles {
    backend: Backend,
    elsewhere: Mutex<Option<JoinHandle<()>>>,
    sectionless: Arc<AtomicBool>,
}

impl Default for Toggles {
    fn default() -> Self {
        Self {
            backend: Arc::new(Mutex::new(HashMap::from([
                ("night-light", true),
                ("dark-style", true),
                ("dnd", false),
                ("bluetooth", false),
            ]))),
            elsewhere: Mutex::new(None),
            sectionless: Arc::default(),
        }
    }
}

fn row(backend: &Backend, spec: &Spec, section: Option<String>) -> RowSpec {
    let on = backend
        .lock()
        .ok()
        .and_then(|backend| backend.get(spec.key).copied())
        .unwrap_or_default();
    RowSpec {
        subtitle: Some(subtitle(spec.key)),
        icon: Some(spec.icon.to_owned()),
        keywords: spec.keywords.iter().map(|k| (*k).to_owned()).collect(),
        section,
        ..RowSpec::new(
            spec.key,
            Kind::Toggle {
                on,
                busy: false,
                reason: spec.unavailable.then(|| gettext("No adapter found")),
            },
            title(spec.key),
        )
    }
}

fn by_key(backend: &Backend, sectionless: &AtomicBool, key: &str) -> Vec<RowSpec> {
    let section = (!sectionless.load(Ordering::Relaxed)).then(|| gettext("Quick settings"));
    TOGGLES
        .iter()
        .filter(|spec| spec.key == key)
        .map(|spec| row(backend, spec, section.clone()))
        .collect()
}

fn write(backend: &Backend, key: &str, on: impl FnOnce(bool) -> bool) {
    if let Ok(mut backend) = backend.lock()
        && let Some(value) = backend.get_mut(key)
    {
        *value = on(*value);
    }
}

impl Plugin for Toggles {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "toggles",
            title: gettext("Quick settings"),
            icon: "emblem-system-symbolic".to_owned(),
            prefix: None,
            priority: 70,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let text = query.text.trim();
        let quick = || Some(gettext("Quick settings"));
        self.sectionless.store(text == "!rows", Ordering::Relaxed);
        let rows: Vec<RowSpec> = match text.strip_prefix('!') {
            Some("rows") => ["night-light", "bluetooth"]
                .iter()
                .filter_map(|key| TOGGLES.iter().find(|spec| spec.key == *key))
                .map(|spec| row(&self.backend, spec, None))
                .collect(),
            Some("late") => TOGGLES
                .iter()
                .map(|spec| row(&self.backend, spec, quick()))
                .collect(),
            Some(_) => Vec::new(),
            None if text.is_empty() => TOGGLES
                .iter()
                .map(|spec| row(&self.backend, spec, quick()))
                .collect(),
            None => {
                let mut ranker = Ranker::new();
                TOGGLES
                    .iter()
                    .map(|spec| row(&self.backend, spec, quick()))
                    .filter(|row| ranker.score(text, row).is_some())
                    .collect()
            }
        };
        sink.answer(&query, rows);
    }

    async fn toggle(&self, activation: ActivationId, key: String, on: bool, sink: Sink) {
        if key != FAILS {
            write(&self.backend, &key, |_| on);
        }
        tokio::time::sleep(CONFIRM).await;
        sink.update(Scope::Root, by_key(&self.backend, &self.sectionless, &key));
        let outcome = if key == FAILS {
            Outcome::Failed(gettext("Could not change Do not disturb"))
        } else {
            Outcome::Keep
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        let Ok(mut elsewhere) = self.elsewhere.lock() else {
            return;
        };
        if let Some(task) = elsewhere.take() {
            task.abort();
        }
        if !shown {
            return;
        }
        let backend = self.backend.clone();
        let sectionless = self.sectionless.clone();
        *elsewhere = Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(ELSEWHERE);
            interval.tick().await;
            for turn in 0.. {
                interval.tick().await;
                let key = FLIPPED_ELSEWHERE[turn % FLIPPED_ELSEWHERE.len()];
                write(&backend, key, |on| !on);
                sink.update(Scope::Root, by_key(&backend, &sectionless, key));
            }
        }));
    }
}
