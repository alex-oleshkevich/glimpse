use std::time::Duration;

use gettextrs::gettext;
use tokio::sync::mpsc;

use crate::host::{
    ActionSpec, ActivationId, Effect, Envelope, Kind, Manifest, Outcome, Plugin, PluginHandle,
    PluginId, Query, Ranker, RowSpec, Sink, Tone,
};

const ROWS_MAX: usize = 5;

struct Entry {
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    link: Option<&'static str>,
    icon: Option<&'static str>,
    keywords: &'static [&'static str],
}

const fn entry(key: &'static str, title: &'static str, subtitle: &'static str) -> Entry {
    Entry {
        key,
        title,
        subtitle,
        link: None,
        icon: None,
        keywords: &[],
    }
}

const fn link(
    key: &'static str,
    title: &'static str,
    url: &'static str,
    keywords: &'static [&'static str],
) -> Entry {
    Entry {
        link: Some(url),
        keywords,
        ..entry(key, title, url)
    }
}

const BOOKMARKS: &[Entry] = &[
    link(
        "gtk-docs",
        "GTK 4 documentation",
        "https://docs.gtk.org/gtk4/",
        &["file chooser", "toolkit", "reference"],
    ),
    link(
        "board",
        "Project board",
        "https://plane.example.com/",
        &["tasks", "planning"],
    ),
    link(
        "pulls",
        "Pull requests",
        "https://github.com/pulls",
        &["review", "code"],
    ),
    link(
        "niri",
        "Arch Wiki: niri",
        "https://wiki.archlinux.org/title/Niri",
        &["compositor", "wayland"],
    ),
    link(
        "broken",
        "Broken link",
        "file:///nonexistent/glimpse-launcher",
        &["missing", "fails"],
    ),
];

const NOTES: &[Entry] = &[
    entry("design", "Launcher design notes", "Edited yesterday"),
    entry("ideas", "Project ideas", "Edited 3 days ago"),
    entry("groceries", "Groceries", "Edited today"),
    Entry {
        icon: Some("/etc/passwd"),
        ..entry("shared", "Shared note", "Edited last week")
    },
];

const FLIGHTS: &[Entry] = &[
    entry(
        "lh1234",
        "LH 1234 Berlin → Lisbon",
        "Departs 09:40 · Gate B12",
    ),
    entry("tp571", "TP 571 Lisbon → Berlin", "Departs 18:05 · On time"),
];

#[derive(Clone, Copy)]
struct Remote {
    id: PluginId,
    title: fn() -> String,
    icon: &'static str,
    priority: u8,
    delay: Option<Duration>,
    entries: &'static [Entry],
    demos: &'static [&'static str],
    searchable: bool,
    stopped: bool,
}

pub fn plugins(events: &mpsc::UnboundedSender<Envelope>) -> Vec<PluginHandle> {
    let bookmarks = Remote {
        id: "bookmarks",
        title: || gettext("Bookmarks"),
        icon: "user-bookmarks-symbolic",
        priority: 50,
        delay: Some(Duration::from_millis(300)),
        entries: BOOKMARKS,
        demos: &["late"],
        searchable: true,
        stopped: false,
    };
    [
        bookmarks,
        Remote {
            id: "notes",
            title: || gettext("Notes"),
            icon: "text-x-generic-symbolic",
            priority: 45,
            delay: Some(Duration::from_millis(1200)),
            entries: NOTES,
            ..bookmarks
        },
        Remote {
            id: "flights",
            title: || gettext("Flights"),
            icon: "airplane-mode-symbolic",
            priority: 40,
            delay: Some(Duration::from_millis(2500)),
            entries: FLIGHTS,
            demos: &["loading", "stale"],
            searchable: false,
            ..bookmarks
        },
        Remote {
            id: "tracker",
            title: || gettext("Package tracker"),
            icon: "package-x-generic-symbolic",
            priority: 35,
            delay: None,
            entries: &[],
            demos: &["timeout"],
            searchable: false,
            ..bookmarks
        },
        Remote {
            id: "mail",
            title: || gettext("Mail"),
            icon: "mail-unread-symbolic",
            priority: 30,
            entries: &[],
            demos: &["stopped", "rows"],
            searchable: false,
            stopped: true,
            ..bookmarks
        },
    ]
    .into_iter()
    .map(|remote| PluginHandle::spawn(remote, events.clone()))
    .collect()
}

impl Remote {
    fn rows(&self, text: &str) -> Vec<RowSpec> {
        let section = Some((self.title)());
        let mut ranker = Ranker::new();
        self.entries
            .iter()
            .map(|entry| self.row(entry, section.clone()))
            .filter(|row| text.is_empty() || ranker.score(text, row).is_some())
            .take(ROWS_MAX)
            .collect()
    }

    fn row(&self, entry: &Entry, section: Option<String>) -> RowSpec {
        let actions = match entry.link {
            Some(url) => vec![
                ActionSpec::new("open", gettext("Open"), Effect::Open(url.to_owned())),
                ActionSpec::new("copy", gettext("Copy link"), Effect::Copy(url.to_owned())),
            ],
            None => vec![ActionSpec::new("open", gettext("Open"), Effect::Run)],
        };
        RowSpec {
            subtitle: Some(entry.subtitle.to_owned()),
            icon: Some(entry.icon.unwrap_or(self.icon).to_owned()),
            keywords: entry.keywords.iter().map(|k| (*k).to_owned()).collect(),
            section,
            actions,
            ..RowSpec::new(entry.key, Kind::Menu, entry.title)
        }
    }

    fn stopped_row(&self) -> RowSpec {
        let restart = gettext("Restart");
        RowSpec {
            subtitle: Some(gettext("Results from this plugin are missing")),
            accessory: Some(restart.clone()),
            actions: vec![ActionSpec::new("restart", restart, Effect::Run)],
            ..RowSpec::new(
                "stopped",
                Kind::Status { tone: Tone::Error },
                gettext("{plugin} stopped").replace("{plugin}", &(self.title)()),
            )
        }
    }
}

impl Plugin for Remote {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: self.id,
            title: (self.title)(),
            icon: self.icon.to_owned(),
            prefix: None,
            priority: self.priority,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let text = query.text.trim();
        let demo = text.strip_prefix('!');
        let answers = match demo {
            Some(name) => self.demos.contains(&name),
            None => self.searchable && !text.is_empty(),
        };
        if !answers {
            return sink.answer(&query, Vec::new());
        }
        if self.stopped {
            return sink.answer(&query, vec![self.stopped_row()]);
        }
        let Some(delay) = self.delay else {
            return std::future::pending().await;
        };
        tokio::time::sleep(delay).await;
        sink.answer(&query, self.rows(if demo.is_some() { "" } else { text }));
    }

    async fn activate(&self, activation: ActivationId, key: String, _action: String, sink: Sink) {
        let message = match self.entries.iter().find(|entry| entry.key == key) {
            Some(entry) => gettext("Would open {item}").replace("{item}", entry.title),
            None => gettext("Restarting {plugin}").replace("{plugin}", &(self.title)()),
        };
        sink.finish(activation, Outcome::Status(message));
    }
}
