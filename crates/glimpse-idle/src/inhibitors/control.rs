use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use glimpse_dbus::Exported;
use glimpse_dbus::idle::{
    GLIMPSE_IDLE_BUS_NAME, GLIMPSE_IDLE_OBJECT_PATH, HealthWire, IdleInhibitorRecord,
    IdleInhibitorSource, IdleSnapshot, InhibitionTargets, InhibitorWire, Login1Mode,
};
use glimpse_dbus::login1::{Login1ManagerProxy, current_uid};
use glimpse_dbus::provider::Changes;
use tokio::sync::watch;
use zbus::message::Header;

use super::{Health, SharedRegistry, WHY_CAP, unix_now};

const MAX_SLEEP_SECS: u64 = 30;

pub struct Idle1Server {
    registry: Arc<SharedRegistry>,
    login1: Option<Login1ManagerProxy<'static>>,
    view: Mutex<IdleSnapshot>,
}

impl Idle1Server {
    pub async fn new(
        registry: Arc<SharedRegistry>,
        login1: Option<Login1ManagerProxy<'static>>,
        health: &Health,
    ) -> Self {
        Self {
            view: Mutex::new(sample(&registry, health).await),
            registry,
            login1,
        }
    }

    pub async fn start(
        connection: zbus::Connection,
        registry: Arc<SharedRegistry>,
        login1: Option<Login1ManagerProxy<'static>>,
        health: Health,
        mut generation: watch::Receiver<u64>,
        mut health_changes: watch::Receiver<u64>,
    ) -> zbus::Result<Exported<Self>> {
        let server = Self::new(registry.clone(), login1, &health).await;
        let source = connection.clone();
        let follow = async move {
            let Ok(interface) = source
                .object_server()
                .interface::<_, Self>(GLIMPSE_IDLE_OBJECT_PATH)
                .await
            else {
                return;
            };
            let Ok(properties) = source
                .object_server()
                .interface::<_, zbus::fdo::Properties>(GLIMPSE_IDLE_OBJECT_PATH)
                .await
            else {
                return;
            };
            loop {
                tokio::select! {
                    changed = generation.changed() => if changed.is_err() { return },
                    changed = health_changes.changed() => if changed.is_err() { return },
                }
                let next = sample(&registry, &health).await;
                let changes = {
                    let _get_all = properties.get_mut().await;
                    interface.get().await.publish(next)
                };
                if let Err(error) = changes.emit(&interface).await {
                    tracing::warn!(%error, "cannot publish idle changes");
                }
            }
        };
        Exported::start(
            connection,
            GLIMPSE_IDLE_BUS_NAME,
            GLIMPSE_IDLE_OBJECT_PATH,
            server,
            follow,
        )
        .await
    }

    fn view(&self) -> MutexGuard<'_, IdleSnapshot> {
        self.view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn publish(&self, next: IdleSnapshot) -> Changes {
        let mut previous = self.view();
        let mut changes = Changes::default();
        if previous.inhibitors != next.inhibitors {
            changes.invalidate("Inhibitors");
        }
        if previous.hold_expiries != next.hold_expiries {
            changes.invalidate("HoldExpiries");
        }
        changes.compare("Health", &previous.health, &next.health);
        *previous = next;
        changes
    }
}

async fn sample(registry: &SharedRegistry, health: &Health) -> IdleSnapshot {
    let (records, expiries) = registry
        .read(|registry| (registry.snapshot(), registry.hold_expiries()))
        .await;
    IdleSnapshot {
        inhibitors: records.into_iter().map(InhibitorWire::from).collect(),
        hold_expiries: expiries.into_iter().collect(),
        health: health.snapshot().into(),
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.Session.Idle1")]
impl Idle1Server {
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn inhibitors(&self) -> Vec<InhibitorWire> {
        self.view().inhibitors.clone()
    }

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn hold_expiries(&self) -> HashMap<u64, u64> {
        self.view().hold_expiries.clone()
    }

    #[zbus(property)]
    fn health(&self) -> HealthWire {
        self.view().health.clone()
    }

    #[zbus(out_args("id"))]
    async fn hold(
        &self,
        seconds: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<u64> {
        let Some(login1) = self.login1.as_ref() else {
            return Err(zbus::fdo::Error::NotSupported(
                "Idle1.Hold needs org.freedesktop.login1, which is unavailable on this system"
                    .to_owned(),
            ));
        };

        let bus_name = header
            .sender()
            .map(|name| name.as_str().to_owned())
            .unwrap_or_default();

        let uid = current_uid();
        let added_at_unix = unix_now();
        let id = self
            .registry
            .mutate(move |registry| -> Result<u64, String> {
                registry.check_capacity(Some(&bus_name))?;
                let id = registry.mint_id();
                let record = IdleInhibitorRecord {
                    id,
                    who: "glimpse-idle".to_owned(),
                    why: "Manual hold".to_owned(),
                    bus_name,
                    process_name: String::new(),
                    source: IdleInhibitorSource::login1(std::process::id(), uid, Login1Mode::Block),
                    targets: InhibitionTargets::manual_hold(),
                    can_release: true,
                    added_at_unix,
                };
                registry.insert(record, None);
                if seconds > 0 {
                    registry.set_hold_expiry(id, added_at_unix + u64::from(seconds));
                }
                Ok(id)
            })
            .await
            .map_err(zbus::fdo::Error::LimitsExceeded)?;

        let fd = match login1
            .inhibit("idle:sleep", "glimpse-idle", "Manual hold", "block")
            .await
        {
            Ok(fd) => fd,
            Err(error) => {
                self.registry
                    .mutate(move |registry| registry.release_record(id))
                    .await;
                return Err(zbus::fdo::Error::Failed(glimpse_utils::clean(
                    &error.to_string(),
                    WHY_CAP,
                )));
            }
        };
        self.registry
            .mutate(move |registry| registry.attach_fd(id, fd))
            .await;

        if seconds > 0 {
            let deadline = added_at_unix + u64::from(seconds);
            tokio::spawn(release_at(self.registry.clone(), id, deadline, unix_now));
        }

        Ok(id)
    }

    async fn release(
        &self,
        id: u64,
        #[zbus(object_server)] object_server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<()> {
        let handles = self
            .registry
            .mutate(|registry| match registry.can_release(id) {
                None => Err(zbus::fdo::Error::UnknownObject(format!(
                    "no such idle inhibitor: {id}"
                ))),
                Some(false) => Err(zbus::fdo::Error::NotSupported(
                    "this idle inhibitor is not releasable through Idle1".to_owned(),
                )),
                Some(true) => {
                    let handles = registry.portal_handle(id).into_iter().collect();
                    registry.release_record(id);
                    Ok(handles)
                }
            })
            .await?;
        super::portal::remove_requests(object_server, handles).await;
        Ok(())
    }
}

async fn release_at(registry: Arc<SharedRegistry>, id: u64, deadline: u64, now: impl Fn() -> u64) {
    loop {
        let left = deadline.saturating_sub(now());
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_secs(left.min(MAX_SLEEP_SECS))).await;
    }
    registry
        .mutate(|registry| registry.release_record(id))
        .await;
}

#[cfg(test)]
#[path = "../../tests/unit/inhibitors/control.rs"]
pub(crate) mod tests;
