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

impl Echo {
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
        let action = |id: &'static str, title: &'static str| {
            Record::from([("id", id.into()), ("title", title.into())])
        };
        let mut copy = action("copy", "Copy");
        copy.insert("kind", "copy".into());
        copy.insert("value", text.clone().into());
        let actions = vec![copy, action("keep", "Keep"), action("fail", "Fail")];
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
        vec![self.shout()]
    }

    async fn query(&self, text: String) -> Vec<Record> {
        if text.is_empty() {
            return vec![self.shout()];
        }
        vec![self.text(text), self.shout()]
    }

    async fn activate(&self, key: String, action: String) -> fdo::Result<Record> {
        match (key.as_str(), action.as_str()) {
            ("text", "keep") => Ok(Record::from([("status", "Kept".into())])),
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
