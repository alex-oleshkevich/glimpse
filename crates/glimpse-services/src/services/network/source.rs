use std::collections::{BTreeMap, HashMap};
use std::pin::Pin;

use futures_util::{Stream, StreamExt, future, stream};
use zbus::fdo::{DBusProxy, ObjectManagerProxy};
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, Message};

use glimpse_dbus::network_manager as nm;

use crate::context::Ctx;

use super::{Event, Interfaces, Network, Objects, Properties};

type Events = Pin<Box<dyn Stream<Item = Event> + Send>>;
fn nothing() -> Events {
    Box::pin(stream::empty())
}

fn unavailable(reason: impl Into<String>) -> Events {
    let reason = reason.into();
    Box::pin(stream::once(async move { Event::Unavailable(reason) }))
}

pub(super) async fn signals(connection: &Connection) -> zbus::Result<Events> {
    let signals = glimpse_dbus::signals_of(connection, nm::SERVICE).await?;
    Ok(Box::pin(signals.filter_map(|delivery| {
        future::ready(match delivery {
            glimpse_dbus::Delivery::Item(message) => decode(&message),
            glimpse_dbus::Delivery::Missed => Some(Event::OwnerMissed),
        })
    })))
}

fn decode(message: &Message) -> Option<Event> {
    let header = message.header();
    match (header.interface()?.as_str(), header.member()?.as_str()) {
        (_, "InterfacesAdded") => interfaces_added(message),
        (_, "InterfacesRemoved") => interfaces_removed(message),
        (_, "PropertiesChanged") => properties_changed(message),
        (nm::ACTIVE1, "StateChanged") => active_state_changed(message),
        (nm::DEVICE1, "StateChanged") => device_state_changed(message),
        (nm::SETTINGS_CONNECTION1, "Updated") => profile_changed(message),
        _ => None,
    }
}

pub async fn name_owner(ctx: Ctx<Network>) -> Events {
    let Ok(connection) = ctx.system_bus() else {
        return nothing();
    };
    let Ok(proxy) = DBusProxy::new(connection).await else {
        return nothing();
    };
    let Ok(owners) = proxy.receive_name_owner_changed().await.map(|stream| {
        glimpse_dbus::events(stream.filter_map(|signal| async move {
            let args = signal.args().ok()?;
            (args.name.as_str() == nm::SERVICE)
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

pub async fn objects(ctx: Ctx<Network>) -> Events {
    let connection = match ctx.system_bus() {
        Ok(connection) => connection.clone(),
        Err(reason) => return unavailable(reason),
    };

    let changes = signals(&connection).await.unwrap_or_else(|_| nothing());
    let first = stream::once(async move { enumerate(&connection).await });
    Box::pin(first.chain(changes))
}

async fn enumerate(connection: &Connection) -> Event {
    let manager = ObjectManagerProxy::builder(connection)
        .destination(nm::SERVICE)
        .and_then(|builder| builder.path(nm::OBJECTS));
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

fn active_state_changed(message: &Message) -> Option<Event> {
    let path = message.header().path()?.to_string();
    let (state, reason) = message.body().deserialize::<(u32, u32)>().ok()?;
    Some(Event::ActiveStateChanged {
        path,
        state: nm::ActiveState::from_code(state),
        reason,
    })
}

fn device_state_changed(message: &Message) -> Option<Event> {
    let path = message.header().path()?.to_string();
    let (state, _previous, reason) = message.body().deserialize::<(u32, u32, u32)>().ok()?;
    Some(Event::DeviceStateChanged {
        path,
        state: nm::DeviceState::from_code(state),
        reason,
    })
}

fn profile_changed(message: &Message) -> Option<Event> {
    Some(Event::ProfilesChanged(message.header().path()?.to_string()))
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
