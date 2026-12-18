use std::collections::HashMap;
use std::future::Future;
use std::marker::PhantomData;

use tokio::sync::watch;
use tokio_util::task::AbortOnDropHandle;
use zbus::Connection;
use zbus::object_server::{Interface, InterfaceRef};
use zbus::zvariant::Value;

use crate::own_name;

#[derive(Default)]
pub struct Changes {
    changed: HashMap<&'static str, Value<'static>>,
    invalidated: Vec<&'static str>,
}

impl Changes {
    pub fn set(&mut self, name: &'static str, value: impl Into<Value<'static>>) {
        self.changed.insert(name, value.into());
    }

    pub fn compare<T: Clone + PartialEq + Into<Value<'static>>>(
        &mut self,
        name: &'static str,
        current: &T,
        next: &T,
    ) {
        if current != next {
            self.set(name, next.clone());
        }
    }

    pub fn invalidate(&mut self, name: &'static str) {
        self.invalidated.push(name);
    }

    pub async fn emit<I: Interface>(self, interface: &InterfaceRef<I>) -> zbus::Result<()> {
        if self.changed.is_empty() && self.invalidated.is_empty() {
            return Ok(());
        }
        zbus::fdo::Properties::properties_changed(
            interface.signal_emitter(),
            I::name(),
            self.changed,
            self.invalidated.into(),
        )
        .await
    }
}

pub trait Snapshot: Interface {
    fn publish(&mut self) -> Changes;
}

pub async fn publish<I: Snapshot>(interface: &InterfaceRef<I>) -> zbus::Result<()> {
    let changes = interface.get_mut().await.publish();
    changes.emit(interface).await
}

pub struct Exported<I: Interface> {
    connection: Connection,
    name: &'static str,
    path: &'static str,
    changes: AbortOnDropHandle<()>,
    interface: PhantomData<fn() -> I>,
}

impl<I: Interface> Exported<I> {
    pub async fn start(
        connection: Connection,
        name: &'static str,
        path: &'static str,
        interface: I,
        follow: impl Future<Output = ()> + Send + 'static,
    ) -> zbus::Result<Self> {
        connection.object_server().at(path, interface).await?;
        if let Err(error) = own_name(&connection, name).await {
            let _ = connection.object_server().remove::<I, _>(path).await;
            return Err(error);
        }
        tracing::info!(bus_name = name, "provider D-Bus name acquired");

        Ok(Self {
            connection,
            name,
            path,
            changes: AbortOnDropHandle::new(tokio::spawn(follow)),
            interface: PhantomData,
        })
    }

    async fn follow<T, H>(
        connection: Connection,
        path: &'static str,
        mut state: watch::Receiver<T>,
        mut health: watch::Receiver<H>,
    ) where
        I: Snapshot,
        T: Send + Sync + 'static,
        H: Send + Sync + 'static,
    {
        loop {
            tokio::select! {
                changed = state.changed() => if changed.is_err() { return },
                changed = health.changed() => if changed.is_err() { return },
            }

            let interface = match connection.object_server().interface::<_, I>(path).await {
                Ok(interface) => interface,
                Err(error) => {
                    tracing::error!(%error, path, "provider object disappeared");
                    return;
                }
            };
            if let Err(error) = publish(&interface).await {
                tracing::warn!(%error, path, "provider snapshot change signal failed");
            }
        }
    }

    pub async fn serve<T, H>(
        connection: Connection,
        name: &'static str,
        path: &'static str,
        interface: I,
        state: watch::Receiver<T>,
        health: watch::Receiver<H>,
    ) -> zbus::Result<Self>
    where
        I: Snapshot,
        T: Send + Sync + 'static,
        H: Send + Sync + 'static,
    {
        let follow = Self::follow(connection.clone(), path, state, health);
        Self::start(connection, name, path, interface, follow).await
    }

    pub fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let connection = self.connection.clone();
        async move { connection.closed().await }
    }

    pub async fn shutdown(self) {
        let Self {
            connection,
            name,
            path,
            changes,
            ..
        } = self;
        drop(changes);
        if let Err(error) = connection.release_name(name).await {
            tracing::warn!(%error, bus_name = name, "provider D-Bus name release failed");
        }
        if let Err(error) = connection.object_server().remove::<I, _>(path).await {
            tracing::warn!(%error, bus_name = name, "provider D-Bus object removal failed");
        }
        tracing::info!(bus_name = name, "provider stopped");
    }
}
