use std::collections::{BTreeMap, HashMap};
use std::pin::Pin;
use std::time::Duration;

use futures_util::{Stream, StreamExt, future, stream};
use zbus::fdo::{DBusProxy, ObjectManagerProxy};
use zbus::message::Type;
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, MatchRule, Message, MessageStream};

use glimpse_dbus::bluez::{self, DisconnectReason};

use crate::context::Ctx;

use super::{Action, Bluetooth, Event, Interfaces, Objects, Properties, call, settle};

type Events = Pin<Box<dyn Stream<Item = Event> + Send>>;

const SCAN_ANSWER: Duration = Duration::from_secs(5);

fn nothing() -> Events {
    Box::pin(stream::empty())
}

fn unavailable(reason: impl Into<String>) -> Events {
    let reason = reason.into();
    Box::pin(stream::once(async move { Event::Unavailable(reason) }))
}

pub(super) async fn signals(connection: &Connection) -> zbus::Result<Events> {
    let bus = DBusProxy::new(connection).await?;
    let owner = bus.get_name_owner(bluez::SERVICE.try_into()?).await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(owner.into_inner())?
        .build();
    let queued = glimpse_dbus::events(
        MessageStream::for_match_rule(rule, connection, None)
            .await?
            .filter_map(|message| future::ready(message.ok())),
    );
    Ok(Box::pin(queued.filter_map(|delivery| {
        future::ready(match delivery {
            glimpse_dbus::Delivery::Item(message) => decode(&message),
            glimpse_dbus::Delivery::Missed => Some(Event::OwnerMissed),
        })
    })))
}

fn decode(message: &Message) -> Option<Event> {
    match message.header().member()?.as_str() {
        "InterfacesAdded" => interfaces_added(message),
        "InterfacesRemoved" => interfaces_removed(message),
        "PropertiesChanged" => properties_changed(message),
        "Disconnected" => disconnected(message),
        _ => None,
    }
}

pub async fn name_owner(ctx: Ctx<Bluetooth>) -> Events {
    let Ok(connection) = ctx.system_bus() else {
        return nothing();
    };
    let Ok(proxy) = DBusProxy::new(connection).await else {
        return nothing();
    };
    let Ok(owners) = proxy.receive_name_owner_changed().await.map(|stream| {
        glimpse_dbus::events(stream.filter_map(|signal| async move {
            let args = signal.args().ok()?;
            (args.name.as_str() == bluez::SERVICE)
                .then(|| args.new_owner.as_ref().map(ToString::to_string))
        }))
    }) else {
        return nothing();
    };

    Box::pin(owners.map(|delivery| match delivery {
        glimpse_dbus::Delivery::Item(owner) => Event::NameOwner(owner),
        glimpse_dbus::Delivery::Missed => Event::OwnerMissed,
    }))
}

pub async fn objects(ctx: Ctx<Bluetooth>) -> Events {
    let connection = match ctx.system_bus() {
        Ok(connection) => connection.clone(),
        Err(reason) => return unavailable(reason),
    };

    let changes = signals(&connection).await.unwrap_or_else(|_| nothing());
    let first = stream::once(async move { enumerate(&connection).await });
    Box::pin(first.chain(changes))
}

pub async fn scan(adapter: String, generation: u64) -> Events {
    let connection = Connection::system().await;
    let started = match &connection {
        Ok(connection) => {
            let start = call::start_scan(connection, &adapter);
            let answer = tokio::time::timeout(SCAN_ANSWER, start).await;
            answer.unwrap_or(Ok(()))
        }
        Err(error) => Err(error.clone()),
    };
    let told = Event::Scanning {
        generation,
        outcome: settle(Action::Scan, started),
    };
    Box::pin(stream::iter([told]).chain(stream::once(async move {
        let _open = connection;
        future::pending().await
    })))
}

fn disconnected(message: &Message) -> Option<Event> {
    let path = message.header().path()?.to_string();
    let (reason, _detail) = message.body().deserialize::<(String, String)>().ok()?;

    Some(Event::Disconnected {
        path,
        reason: DisconnectReason::parse(&reason),
    })
}

async fn enumerate(connection: &Connection) -> Event {
    let manager = ObjectManagerProxy::builder(connection)
        .destination(bluez::SERVICE)
        .and_then(|builder| builder.path(bluez::ROOT));
    let manager = match manager {
        Ok(builder) => builder.build().await,
        Err(error) => Err(error),
    };
    let manager = match manager {
        Ok(manager) => manager,
        Err(error) => return Event::Unavailable(error.to_string()),
    };

    match manager.get_managed_objects().await {
        Ok(objects) => Event::Enumerated(Box::new(collect(objects))),
        Err(error) => Event::Unavailable(error.to_string()),
    }
}

fn collect(objects: zbus::fdo::ManagedObjects) -> Objects {
    objects
        .into_iter()
        .map(|(path, interfaces)| {
            let interfaces: Interfaces = interfaces
                .into_iter()
                .map(|(name, properties)| (name.to_string(), properties))
                .collect();
            (path.to_string(), interfaces)
        })
        .collect::<BTreeMap<_, _>>()
}

fn interfaces_added(message: &Message) -> Option<Event> {
    let (path, interfaces) = message
        .body()
        .deserialize::<(OwnedObjectPath, HashMap<String, Properties>)>()
        .ok()?;

    Some(Event::InterfacesAdded {
        path: path.to_string(),
        interfaces: interfaces.into_iter().collect(),
    })
}

fn interfaces_removed(message: &Message) -> Option<Event> {
    let (path, interfaces) = message
        .body()
        .deserialize::<(OwnedObjectPath, Vec<String>)>()
        .ok()?;

    Some(Event::InterfacesRemoved {
        path: path.to_string(),
        interfaces,
    })
}

fn properties_changed(message: &Message) -> Option<Event> {
    let path = message.header().path()?.to_string();
    let (interface, changed, invalidated) = message
        .body()
        .deserialize::<(String, Properties, Vec<String>)>()
        .ok()?;

    Some(Event::PropertiesChanged {
        path,
        interface,
        changed,
        invalidated,
    })
}
