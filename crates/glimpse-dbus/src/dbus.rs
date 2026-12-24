use std::pin::pin;

use futures_util::stream::{self, BoxStream, Stream, StreamExt};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;
use zbus::Connection;
use zbus::fdo::RequestNameFlags;

/// The session and system buses, each carrying either a connection or the reason there is none.
///
/// Connecting never fails: a session with no D-Bus still has a panel, a wallpaper and a lock
/// screen, so the daemon starts and each service that needs a bus reports its own `degraded`
/// carrying the reason. That reason is a `String` rather than an error type because `Buses` is
/// cloned into every service and the only thing anyone does with it is put it in that message.
#[derive(Clone)]
pub struct Buses {
    session: Result<Connection, String>,
    system: Result<Connection, String>,
}

impl Buses {
    pub async fn connect() -> Self {
        let (session, system) = tokio::join!(Connection::session(), Connection::system());
        Self {
            session: bus("session", session),
            system: bus("system", system),
        }
    }

    /// A session connection of the test's own and no system bus, for a service whose backend is
    /// a `PrivateBus`.
    #[cfg(feature = "testing")]
    pub fn for_session(connection: Connection) -> Self {
        Self {
            session: Ok(connection),
            system: Err("no system bus in tests".to_owned()),
        }
    }

    /// A system connection of the test's own and no session bus, for a service whose backend is
    /// a `PrivateBus` standing in for a system-bus service such as GeoClue2.
    #[cfg(feature = "testing")]
    pub fn for_system(connection: Connection) -> Self {
        Self {
            session: Err("no session bus in tests".to_owned()),
            system: Ok(connection),
        }
    }

    /// Neither bus, for a test or for a caller that deliberately runs without D-Bus.
    pub fn unavailable(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self {
            session: Err(reason.clone()),
            system: Err(reason),
        }
    }

    pub fn session_bus(&self) -> Result<&Connection, &str> {
        self.session.as_ref().map_err(String::as_str)
    }

    pub fn system_bus(&self) -> Result<&Connection, &str> {
        self.system.as_ref().map_err(String::as_str)
    }
}

#[expect(clippy::disallowed_methods, reason = "the one sanctioned call site")]
pub async fn own_name(connection: &Connection, name: &str) -> zbus::Result<()> {
    connection
        .request_name_with_flags(name, RequestNameFlags::DoNotQueue.into())
        .await
        .map(|_| ())
}

fn bus(kind: &'static str, connected: zbus::Result<Connection>) -> Result<Connection, String> {
    match connected {
        Ok(connection) => {
            tracing::info!(bus = kind, "connected");
            Ok(connection)
        }
        Err(error) => {
            tracing::warn!(bus = kind, %error, "unreachable; services needing it will degrade");
            Err(error.to_string())
        }
    }
}

pub struct Vanish {
    dbus: zbus::fdo::DBusProxy<'static>,
    changes: BoxStream<'static, Delivery<bool>>,
    name: zbus::names::BusName<'static>,
}

impl Vanish {
    pub async fn subscribe(connection: &zbus::Connection, sender: &str) -> zbus::fdo::Result<Self> {
        let name = zbus::names::BusName::try_from(sender.to_owned())
            .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))?;
        let unwatchable = |error: zbus::Error| {
            zbus::fdo::Error::Failed(format!("cannot watch {sender}: {error}"))
        };
        let dbus = zbus::fdo::DBusProxy::new(connection)
            .await
            .map_err(unwatchable)?;
        let changes = dbus
            .receive_name_owner_changed_with_args(&[(0, sender)])
            .await
            .map(|stream| {
                events(stream.filter_map(|change| async move {
                    change.args().ok().map(|args| args.new_owner().is_none())
                }))
            })
            .map_err(unwatchable)?;
        Ok(Self {
            dbus,
            changes,
            name,
        })
    }

    pub async fn wait(mut self) {
        if gone(&self.dbus, &self.name).await {
            return;
        }
        while let Some(change) = self.changes.next().await {
            let vanished = match change {
                Delivery::Item(vanished) => vanished,
                Delivery::Missed => gone(&self.dbus, &self.name).await,
            };
            if vanished {
                return;
            }
        }
    }
}

async fn gone(dbus: &zbus::fdo::DBusProxy<'_>, name: &zbus::names::BusName<'_>) -> bool {
    !dbus.name_has_owner(name.to_owned()).await.unwrap_or(true)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery<T> {
    Item(T),
    Missed,
}

pub fn wake<T, S>(source: S) -> BoxStream<'static, ()>
where
    T: Send + 'static,
    S: Stream<Item = T> + Send + 'static,
{
    let (tx, rx) = mpsc::channel(1);
    tokio::spawn(async move {
        let mut source = pin!(source);
        loop {
            tokio::select! {
                () = tx.closed() => break,
                item = source.next() => {
                    if item.is_none() || matches!(tx.try_send(()), Err(mpsc::error::TrySendError::Closed(()))) {
                        break;
                    }
                }
            }
        }
    });
    stream::unfold(
        rx,
        |mut rx| async move { rx.recv().await.map(|()| ((), rx)) },
    )
    .boxed()
}

pub fn events<T, S>(source: S) -> BoxStream<'static, Delivery<T>>
where
    T: Clone + Send + 'static,
    S: Stream<Item = T> + Send + 'static,
{
    let (tx, rx) = broadcast::channel(64);
    let stop = CancellationToken::new();
    let guard = stop.clone().drop_guard();
    tokio::spawn(async move {
        let mut source = pin!(source);
        loop {
            tokio::select! {
                () = stop.cancelled() => break,
                item = source.next() => {
                    if item.is_none_or(|item| tx.send(item).is_err()) {
                        break;
                    }
                }
            }
        }
    });
    stream::unfold((rx, guard), |(mut rx, guard)| async move {
        match rx.recv().await {
            Ok(item) => Some((Delivery::Item(item), (rx, guard))),
            Err(broadcast::error::RecvError::Lagged(_)) => Some((Delivery::Missed, (rx, guard))),
            Err(broadcast::error::RecvError::Closed) => None,
        }
    })
    .boxed()
}

#[cfg(test)]
#[path = "../tests/unit/dbus.rs"]
pub(crate) mod tests;
