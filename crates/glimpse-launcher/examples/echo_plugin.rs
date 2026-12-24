use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use glimpse_dbus::launcher::{LauncherProxy, PLUGIN_PATH, PROTOCOL};
use zbus::fdo;
use zbus::zvariant::Value;

const UNAVAILABLE: u8 = 69;

type Record = HashMap<&'static str, Value<'static>>;

#[derive(Default)]
struct Echo {
    shouting: AtomicBool,
}

fn copy(text: String) -> Record {
    Record::from([
        ("id", "copy".into()),
        ("title", "Copy".into()),
        ("kind", "copy".into()),
        ("value", text.into()),
    ])
}

fn action(id: &'static str, title: &'static str) -> Record {
    Record::from([("id", id.into()), ("title", title.into())])
}

fn opener(key: &'static str, title: &'static str, relevance: f64) -> Record {
    let mut open = action("open", "Open");
    open.insert("kind", "push".into());
    Record::from([
        ("key", key.into()),
        ("title", title.into()),
        ("relevance", relevance.into()),
        ("actions", vec![open].into()),
    ])
}

fn letters() -> Record {
    let mut rows: Vec<Record> = ('A'..='Z')
        .map(|letter| {
            Record::from([
                ("key", format!("letter-{letter}").into()),
                ("title", letter.to_string().into()),
                ("actions", vec![copy(letter.to_string())].into()),
            ])
        })
        .collect();
    rows.push(Record::from([
        ("key", "letter-smile".into()),
        ("title", "Smile".into()),
        ("icon", "face-smile-symbolic".into()),
        ("actions", vec![copy(":)".to_owned())].into()),
    ]));
    Record::from([
        ("id", "letters".into()),
        ("title", "Letters".into()),
        ("placeholder", "Find a letter".into()),
        ("columns", 8_u32.into()),
        ("rows", rows.into()),
    ])
}

impl Echo {
    fn repeat(&self) -> Record {
        Record::from([
            ("id", "repeat".into()),
            ("title", "Repeat".into()),
            ("placeholder", "Repeat what".into()),
            ("filter", "plugin".into()),
            ("rows", vec![self.shout()].into()),
        ])
    }

    fn repeated(&self, text: &str) -> Vec<Record> {
        let mut rows = vec![self.shout()];
        if !text.is_empty() {
            rows.extend((1..=3).map(|times| {
                let text = vec![text; times].join(" ");
                Record::from([
                    ("key", format!("repeat-{times}").into()),
                    ("title", text.clone().into()),
                    ("section", "Repeated".into()),
                    ("actions", vec![copy(text), action("done", "Done")].into()),
                ])
            }));
        }
        rows
    }

    fn start_rows(&self) -> Vec<Record> {
        vec![
            self.shout(),
            opener("letters", "Letters", 40.0),
            opener("repeat", "Repeat", 30.0),
        ]
    }

    fn shout(&self) -> Record {
        HashMap::from([
            ("key", "shout".into()),
            ("type", "toggle".into()),
            ("title", "Shout".into()),
            ("on", self.shouting.load(Ordering::Relaxed).into()),
            ("relevance", 50_f64.into()),
        ])
    }

    fn text(&self, text: String) -> Record {
        let text = if self.shouting.load(Ordering::Relaxed) {
            text.to_uppercase()
        } else {
            text
        };
        let actions = vec![
            copy(text.clone()),
            action("keep", "Keep"),
            action("fail", "Fail"),
        ];
        HashMap::from([
            ("key", "text".into()),
            ("title", text.into()),
            ("relevance", 100_f64.into()),
            ("actions", actions.into()),
        ])
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.LauncherPlugin1")]
impl Echo {
    async fn start(&self) -> Vec<Record> {
        self.start_rows()
    }

    async fn query(&self, page: String, text: String) -> Vec<Record> {
        match (page.as_str(), text.is_empty()) {
            ("repeat", _) => self.repeated(&text),
            (_, true) => self.start_rows(),
            _ => vec![self.text(text), self.shout()],
        }
    }

    async fn activate(&self, key: String, action: String) -> fdo::Result<Record> {
        match (key.as_str(), action.as_str()) {
            ("text", "keep") => Ok(Record::from([("status", "Kept".into())])),
            ("letters", _) => Ok(Record::from([("page", letters().into())])),
            ("repeat", _) => Ok(Record::from([("page", self.repeat().into())])),
            (_, "done") => Ok(Record::from([("back", true.into())])),
            _ => Err(fdo::Error::Failed("echo cannot do that".into())),
        }
    }

    async fn toggle(&self, key: String, on: bool) -> fdo::Result<Vec<Record>> {
        if key != "shout" {
            return Err(fdo::Error::Failed("echo has no such switch".into()));
        }
        self.shouting.store(on, Ordering::Relaxed);
        Ok(vec![self.shout()])
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("echo_plugin: {error}");
            ExitCode::from(UNAVAILABLE)
        }
    }
}

async fn run() -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    connection
        .object_server()
        .at(PLUGIN_PATH, Echo::default())
        .await?;
    LauncherProxy::new(&connection)
        .await?
        .register(PROTOCOL)
        .await?;
    connection.closed().await;
    Ok(())
}
