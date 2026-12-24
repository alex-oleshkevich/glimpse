use glimpse_dbus::launcher::{PROTOCOL, Record};
use zbus::fdo;
use zbus::message::Header;
use zbus::names::OwnedUniqueName;

use crate::app::Input;
use crate::remote::Remotes;

const QUERY_MAX_CHARS: usize = 4096;

pub struct Server {
    input: relm4::Sender<Input>,
    remotes: Remotes,
}

impl Server {
    pub fn new(input: relm4::Sender<Input>, remotes: Remotes) -> Self {
        Self { input, remotes }
    }

    fn send(&self, input: Input) -> fdo::Result<()> {
        self.input
            .send(input)
            .map_err(|_| fdo::Error::Failed("the launcher is shutting down".into()))
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.Shell.Launcher1")]
impl Server {
    async fn show(&self, query: &str) -> fdo::Result<()> {
        if query.chars().count() > QUERY_MAX_CHARS {
            return Err(fdo::Error::InvalidArgs(format!(
                "the query is longer than {QUERY_MAX_CHARS} characters"
            )));
        }
        let query = glimpse_utils::clean(query, QUERY_MAX_CHARS);
        self.send(Input::Show((!query.is_empty()).then_some(query)))
    }

    async fn hide(&self) -> fdo::Result<()> {
        self.send(Input::Hide)
    }

    async fn toggle(&self) -> fdo::Result<()> {
        self.send(Input::Toggle)
    }

    async fn register(
        &self,
        protocol: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> fdo::Result<()> {
        if protocol != PROTOCOL {
            return Err(fdo::Error::NotSupported(format!(
                "protocol {protocol} is not supported"
            )));
        }
        let sender = sender(&header)?;
        let pid = fdo::DBusProxy::new(connection)
            .await?
            .get_connection_unix_process_id(sender.clone().into())
            .await?;
        let cgroup = tokio::fs::read_to_string(format!("/proc/{pid}/cgroup"))
            .await
            .map_err(|error| {
                fdo::Error::Failed(format!("cannot read the caller's unit: {error}"))
            })?;
        self.remotes.register(sender, cgroup).await
    }

    async fn update(
        &self,
        rows: Vec<Record>,
        remove: Vec<String>,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let bytes = header.primary().body_len();
        self.remotes
            .update(sender(&header)?, bytes, rows, remove)
            .await
    }
}

fn sender(header: &Header<'_>) -> fdo::Result<OwnedUniqueName> {
    header
        .sender()
        .map(|sender| sender.to_owned().into())
        .ok_or_else(|| fdo::Error::AccessDenied("no sender".into()))
}
