mod remote;
mod toggles;

use std::sync::Mutex;

use gettextrs::gettext;
use tokio::sync::mpsc;

use crate::host::{
    ActionSpec, ActivationId, Effect, Envelope, Event, Filter, Kind, Manifest, Outcome, PageKind,
    PageSpec, Plugin, PluginHandle, Query, Ranker, RowSpec, Sink,
};

const APP_LIMIT: usize = 8;
const PINNED: &[&str] = &["files", "text-editor", "network"];

pub fn plugins(events: &mpsc::UnboundedSender<Envelope>) -> Vec<PluginHandle> {
    let mut plugins = vec![
        PluginHandle::spawn(Calculator, events.clone()),
        PluginHandle::spawn(Apps, events.clone()),
        PluginHandle::spawn(Emoji, events.clone()),
        PluginHandle::spawn(toggles::Toggles::default(), events.clone()),
        PluginHandle::spawn(Shell::default(), events.clone()),
    ];
    plugins.extend(remote::plugins(events));
    plugins
}

fn manifest(id: &'static str, title: String, icon: &str, priority: u8) -> Manifest {
    Manifest {
        id,
        title,
        icon: icon.to_owned(),
        prefix: None,
        priority,
        global: true,
    }
}

fn demo(text: &str) -> Option<&str> {
    text.strip_prefix('!')
}

struct Calculator;

impl Plugin for Calculator {
    fn manifest(&self) -> Manifest {
        Manifest {
            prefix: Some("="),
            ..manifest(
                "calculator",
                gettext("Calculator"),
                "accessories-calculator-symbolic",
                90,
            )
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let answer = match (query.text.trim(), demo(&query.text)) {
            ("=2+2", _) => Some(("2+2", "4", "4")),
            (_, Some("rows")) => Some(("2^10 * 3", "3,072", "3072")),
            _ => None,
        };
        let rows = answer.map(|(expression, value, copy)| RowSpec {
            actions: vec![ActionSpec::new(
                "copy",
                gettext("Copy"),
                Effect::Copy(copy.to_owned()),
            )],
            relevance: 1.0,
            ..RowSpec::new(
                "result",
                Kind::Answer {
                    value: value.to_owned(),
                    copy: copy.to_owned(),
                },
                expression,
            )
        });
        sink.answer(&query, rows.into_iter().collect());
    }
}

struct App {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    icon: &'static str,
    keywords: &'static [&'static str],
}

const APPS: &[App] = &[
    App {
        id: "files",
        name: "Files",
        description: "Access and organize files",
        icon: "system-file-manager-symbolic",
        keywords: &["folder", "nautilus"],
    },
    App {
        id: "firefox",
        name: "Firefox",
        description: "Browse the web",
        icon: "web-browser-symbolic",
        keywords: &["browser", "internet"],
    },
    App {
        id: "fish",
        name: "fish",
        description: "The friendly interactive shell",
        icon: "utilities-terminal-symbolic",
        keywords: &["shell", "command line"],
    },
    App {
        id: "terminal",
        name: "Terminal",
        description: "Use the command line",
        icon: "utilities-terminal-symbolic",
        keywords: &["console", "shell"],
    },
    App {
        id: "text-editor",
        name: "Text Editor",
        description: "View and edit text files",
        icon: "accessories-text-editor-symbolic",
        keywords: &["notepad", "write"],
    },
    App {
        id: "settings",
        name: "Settings",
        description: "Change system settings",
        icon: "preferences-system-symbolic",
        keywords: &["preferences", "control"],
    },
    App {
        id: "network",
        name: "Advanced Network Configuration",
        description: "Manage and change your network connection settings",
        icon: "network-wired-symbolic",
        keywords: &["wifi", "ethernet", "vpn"],
    },
    App {
        id: "calendar",
        name: "Calendar",
        description: "Manage your schedule",
        icon: "x-office-calendar-symbolic",
        keywords: &["events", "agenda"],
    },
];

struct Apps;

impl Apps {
    fn row(app: &App, section: Option<String>) -> RowSpec {
        let action = |id: &str, title: String| ActionSpec::new(id, title, Effect::Run);
        RowSpec {
            subtitle: Some(app.description.to_owned()),
            icon: Some(app.icon.to_owned()),
            keywords: app.keywords.iter().map(|k| (*k).to_owned()).collect(),
            section,
            actions: vec![
                action("open", gettext("Open")),
                action("new-window", gettext("New Window")),
                ActionSpec::new(
                    "copy-path",
                    gettext("Copy desktop file path"),
                    Effect::Copy(format!("/usr/share/applications/{}.desktop", app.id)),
                ),
                action("details", gettext("Show in app details")),
                action("hide", gettext("Hide from results")),
                action("pin", gettext("Pin to favorites")),
            ],
            ..RowSpec::new(app.id, Kind::Menu, app.name)
        }
    }
}

impl Plugin for Apps {
    fn manifest(&self) -> Manifest {
        manifest(
            "apps",
            gettext("Applications"),
            "view-app-grid-symbolic",
            80,
        )
    }

    async fn query(&self, query: Query, sink: Sink) {
        let rows = match (query.text.trim(), demo(&query.text)) {
            ("", _) => APPS
                .iter()
                .filter(|app| PINNED.contains(&app.id))
                .map(|app| Self::row(app, Some(gettext("Pinned"))))
                .collect(),
            (_, Some("rows")) => APPS
                .iter()
                .take(1)
                .map(|app| Self::row(app, None))
                .collect(),
            (_, Some(_)) => Vec::new(),
            (text, None) => {
                let mut ranker = Ranker::new();
                let mut found: Vec<(u32, RowSpec)> = APPS
                    .iter()
                    .map(|app| Self::row(app, Some(gettext("Applications"))))
                    .filter_map(|row| Some((ranker.score(text, &row)?, row)))
                    .collect();
                found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
                found
                    .into_iter()
                    .take(APP_LIMIT)
                    .map(|(_, row)| row)
                    .collect()
            }
        };
        sink.answer(&query, rows);
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        let name = APPS
            .iter()
            .find(|app| app.id == key)
            .map_or(key.as_str(), |app| app.name);
        let message = match action.as_str() {
            "open" => gettext("Would launch {app}"),
            "new-window" => gettext("Would open a new {app} window"),
            "pin" => gettext("Would pin {app} to favorites"),
            "hide" => gettext("Would hide {app}"),
            _ => gettext("Would show {app} details"),
        };
        sink.finish(activation, Outcome::Status(message.replace("{app}", name)));
    }
}

const EMOJI: &[(&str, &str)] = &[
    ("😀", "grinning face"),
    ("😂", "face with tears of joy"),
    ("🙂", "slightly smiling face"),
    ("😉", "winking face"),
    ("😍", "smiling face with heart-eyes"),
    ("😎", "smiling face with sunglasses"),
    ("🤔", "thinking face"),
    ("😴", "sleeping face"),
    ("😭", "loudly crying face"),
    ("😡", "enraged face"),
    ("🥳", "partying face"),
    ("🤯", "exploding head"),
    ("🙃", "upside-down face"),
    ("😅", "grinning face with sweat"),
    ("🫠", "melting face"),
    ("😇", "smiling face with halo"),
    ("👍", "thumbs up"),
    ("👎", "thumbs down"),
    ("👏", "clapping hands"),
    ("🙌", "raising hands"),
    ("🙏", "folded hands"),
    ("👋", "waving hand"),
    ("🤝", "handshake"),
    ("💪", "flexed biceps"),
    ("👀", "eyes"),
    ("🧠", "brain"),
    ("❤️", "red heart"),
    ("💔", "broken heart"),
    ("💯", "hundred points"),
    ("🔥", "fire"),
    ("✨", "sparkles"),
    ("⭐", "star"),
    ("🎉", "party popper"),
    ("🎂", "birthday cake"),
    ("🎁", "wrapped gift"),
    ("🚀", "rocket"),
    ("💡", "light bulb"),
    ("📌", "pushpin"),
    ("📎", "paperclip"),
    ("📅", "calendar"),
    ("📝", "memo"),
    ("📚", "books"),
    ("💻", "laptop"),
    ("⌨️", "keyboard"),
    ("🖱️", "computer mouse"),
    ("📷", "camera"),
    ("🎧", "headphone"),
    ("🎮", "video game"),
];

struct Emoji;

impl Emoji {
    fn picker() -> RowSpec {
        let title = gettext("Emoji picker");
        RowSpec {
            subtitle: Some(gettext("Find and copy an emoji")),
            icon: Some("face-smile-symbolic".to_owned()),
            keywords: vec!["emoji".to_owned(), "smiley".to_owned()],
            actions: vec![ActionSpec::new(
                "open",
                gettext("Open"),
                Effect::Push {
                    title: title.clone(),
                },
            )],
            ..RowSpec::new("picker", Kind::Menu, title)
        }
    }

    fn cells() -> Vec<RowSpec> {
        EMOJI
            .iter()
            .map(|(glyph, name)| RowSpec {
                subtitle: Some((*name).to_owned()),
                keywords: vec![(*name).to_owned()],
                actions: vec![ActionSpec::new(
                    "copy",
                    gettext("Copy emoji"),
                    Effect::Copy((*glyph).to_owned()),
                )],
                ..RowSpec::new(name.replace(' ', "-"), Kind::Menu, *glyph)
            })
            .collect()
    }
}

impl Plugin for Emoji {
    fn manifest(&self) -> Manifest {
        Manifest {
            prefix: Some(":"),
            ..manifest("emoji", gettext("Emoji"), "face-smile-symbolic", 75)
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let picker = Self::picker();
        let text = query.text.trim();
        if text.starts_with(':') {
            Self::open(query.activation, &sink);
            return sink.answer(&query, Vec::new());
        }
        let shown = !text.is_empty()
            && demo(text).is_none()
            && Ranker::new().score(text, &picker).is_some();
        sink.answer(&query, if shown { vec![picker] } else { Vec::new() });
    }

    async fn activate(&self, activation: ActivationId, key: String, _action: String, sink: Sink) {
        if key == "picker" {
            Self::open(activation, &sink);
        } else {
            sink.finish(activation, Outcome::Keep);
        }
    }
}

impl Emoji {
    fn open(activation: ActivationId, sink: &Sink) {
        sink.send(Event::Push {
            activation,
            page: PageSpec {
                kind: PageKind::Grid { columns: 8 },
                title: gettext("Emoji picker"),
                placeholder: gettext("Search emoji"),
                filter: Filter::Host,
            },
            rows: Self::cells(),
        });
    }
}

#[derive(Default)]
struct Shell {
    command: Mutex<String>,
}

impl Plugin for Shell {
    fn manifest(&self) -> Manifest {
        Manifest {
            prefix: Some(">"),
            global: false,
            ..manifest("shell", gettext("Shell"), "utilities-terminal-symbolic", 60)
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let command = query.text.strip_prefix('>').unwrap_or_default().trim();
        if let Ok(mut held) = self.command.lock() {
            command.clone_into(&mut held);
        }
        let rows = (!command.is_empty()).then(|| RowSpec {
            subtitle: Some(gettext("Run in shell")),
            icon: Some("utilities-terminal-symbolic".to_owned()),
            relevance: 1.0,
            actions: vec![
                ActionSpec::new("run", gettext("Run"), Effect::Run),
                ActionSpec::new(
                    "copy",
                    gettext("Copy command"),
                    Effect::Copy(command.to_owned()),
                ),
            ],
            ..RowSpec::new("run", Kind::Menu, command)
        });
        sink.answer(&query, rows.into_iter().collect());
    }

    async fn activate(&self, activation: ActivationId, _key: String, _action: String, sink: Sink) {
        let command = self
            .command
            .lock()
            .map(|held| held.clone())
            .unwrap_or_default();
        let message = gettext("Would run: {command}").replace("{command}", &command);
        sink.finish(activation, Outcome::Status(message));
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        if !shown && let Ok(mut held) = self.command.lock() {
            *held = String::new();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mock/mod.rs"]
pub(crate) mod tests;
