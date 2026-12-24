use std::pin::pin;

use futures_util::future;
use futures_util::stream::{self, BoxStream, Stream, StreamExt};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;
use zbus::fdo::{DBusProxy, RequestNameFlags};
use zbus::message::Type;
use zbus::{Connection, MatchRule, Message, MessageStream};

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
        Self {
            session: bus("session", Connection::session().await),
            system: bus("system", Connection::system().await),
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

pub async fn signals_of(
    connection: &Connection,
    service: &str,
) -> zbus::Result<BoxStream<'static, Delivery<Message>>> {
    let bus = DBusProxy::new(connection).await?;
    let owner = bus.get_name_owner(service.try_into()?).await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(owner.into_inner())?
        .build();
    Ok(events(
        MessageStream::for_match_rule(rule, connection, None)
            .await?
            .filter_map(|message| future::ready(message.ok())),
    ))
}

#[cfg(test)]
mod tests;
