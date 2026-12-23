use std::time::Duration;

use gettextrs::gettext;
use glimpse_dbus::bluez::Power;
use glimpse_services::{
    Bluetooth, BluetoothState, DeviceId, DriveId, Network, NetworkId, NetworkState, Removable,
    RemovableState, removable_drive_icon, removable_main_volume, removable_shown,
};

use super::glimpse::CONFIRM;
use super::{Lease, Started, file_uri, matching, settle, strings, toggle};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Scope, Sink,
};

pub const ID: PluginId = "devices";
pub const CONNECT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Bluetooth(DeviceId),
    WiFi(NetworkId),
    Drive(DriveId),
}

pub fn target(key: &str) -> Option<Target> {
    let (prefix, id) = key.split_once(':')?;
    match prefix {
        "bt" => Some(Target::Bluetooth(DeviceId::new(id))),
        "wifi" => Some(Target::WiFi(NetworkId::new(id))),
        "drive" => Some(Target::Drive(DriveId::new(id))),
        _ => None,
    }
}

pub fn bluetooth_rows(state: &BluetoothState) -> Vec<RowSpec> {
    if state.adapter.as_ref().map(|adapter| adapter.power) != Some(Power::On) {
        return Vec::new();
    }
    state
        .devices
        .iter()
        .filter(|device| device.known())
        .map(|device| RowSpec {
            relevance: 60.0,
            ..toggle(
                format!("bt:{}", device.id.as_str()),
                device.name.clone(),
                device.icon.icon_name(),
                &["Bluetooth"],
                device.connected,
                None,
            )
        })
        .collect()
}

pub fn wifi_rows(state: &NetworkState) -> Vec<RowSpec> {
    state
        .known
        .iter()
        .filter(|saved| saved.in_range || saved.active)
        .map(|saved| RowSpec {
            relevance: 60.0,
            ..toggle(
                format!("wifi:{}", saved.id.as_str()),
                saved
                    .name
                    .clone()
                    .unwrap_or_else(|| gettext("Wi-Fi network")),
                "network-wireless-symbolic",
                &["Wi-Fi", "network"],
                saved.active,
                None,
            )
        })
        .collect()
}

pub fn drive_rows(state: &RemovableState) -> Vec<RowSpec> {
    state
        .drives
        .iter()
        .filter(|drive| removable_shown(drive))
        .map(|drive| {
            let mut actions = Vec::new();
            if let Some(main) = removable_main_volume(drive) {
                actions.push(match &main.mount {
                    Some(mount) => {
                        ActionSpec::new("open", gettext("Open"), Effect::Open(file_uri(&mount.at)))
                    }
                    None => ActionSpec::new("mount", gettext("Mount"), Effect::Run),
                });
            }
            actions.push(ActionSpec::new("eject", gettext("Eject"), Effect::Run));
            RowSpec {
                icon: Some(removable_drive_icon(drive).to_owned()),
                keywords: strings(&["drive", "USB"]),
                actions,
                relevance: 60.0,
                ..RowSpec::new(
                    format!("drive:{}", drive.id.as_str()),
                    Kind::Menu,
                    drive.name.clone(),
                )
            }
        })
        .collect()
}

pub fn connected(mut rows: Vec<RowSpec>) -> Vec<RowSpec> {
    rows.retain(|row| !matches!(row.kind, Kind::Toggle { on: false, .. }));
    rows
}

fn republish(sink: &Sink, key: &str, rows: Vec<RowSpec>) {
    if let Some(row) = published(sink, rows, key) {
        sink.update(Scope::Root, vec![row]);
    }
}

fn connection_failed(on: bool, name: &str) -> Outcome {
    let message = if on {
        gettext("Could not connect {device}")
    } else {
        gettext("Could not disconnect {device}")
    };
    Outcome::Failed(message.replace("{device}", name))
}

fn published(sink: &Sink, rows: Vec<RowSpec>, key: &str) -> Option<RowSpec> {
    let row = rows.into_iter().find(|row| row.key == key);
    if row.is_none() {
        sink.remove(Scope::Root, vec![key.to_owned()]);
    }
    row
}

fn switched(
    sink: &Sink,
    row: &RowSpec,
    rows: Vec<RowSpec>,
    on: bool,
    set: Result<(), impl std::fmt::Display>,
) -> Outcome {
    republish(sink, &row.key, rows);
    match set {
        Ok(()) => Outcome::Keep,
        Err(error) => {
            tracing::debug!(%error, key = row.key.as_str(), "cannot change a connection");
            connection_failed(on, &row.title)
        }
    }
}

pub struct Devices {
    network: Lease<Network>,
    bluetooth: Lease<Bluetooth>,
    removable: Lease<Removable>,
    started: Started,
}

impl Devices {
    pub fn new(
        network: Lease<Network>,
        bluetooth: Lease<Bluetooth>,
        removable: Lease<Removable>,
    ) -> Self {
        Self {
            network,
            bluetooth,
            removable,
            started: Started::default(),
        }
    }

    async fn drive(&self, key: &str, id: DriveId, action: &str, sink: &Sink) -> Outcome {
        let Some(removable) = self.removable.ready().await else {
            return Outcome::Keep;
        };
        let state = removable.snapshot();
        let Some(drive) = state.drives.iter().find(|drive| drive.id == id) else {
            return Outcome::Keep;
        };
        match action {
            "mount" => {
                let Some(volume) = removable_main_volume(drive).map(|main| main.id.clone()) else {
                    return Outcome::Keep;
                };
                if let Err(error) = removable.mount(volume.clone()).await {
                    tracing::debug!(%error, "cannot mount a drive");
                    return Outcome::Failed(
                        gettext("Could not mount {drive}").replace("{drive}", &drive.name),
                    );
                }
                settle(removable.subscribe(), CONFIRM, |state| {
                    state
                        .volume(&volume)
                        .is_some_and(|volume| volume.mount.is_some())
                })
                .await;
                republish(sink, key, drive_rows(&removable.snapshot()));
                Outcome::Keep
            }
            "eject" => {
                if let Err(error) = removable.remove(id).await {
                    tracing::debug!(%error, "cannot eject a drive");
                    return Outcome::Failed(
                        gettext("Could not eject {drive}").replace("{drive}", &drive.name),
                    );
                }
                sink.remove(Scope::Root, vec![key.to_owned()]);
                Outcome::Keep
            }
            _ => Outcome::Keep,
        }
    }

    async fn bluetooth(&self, key: &str, id: DeviceId, on: bool, sink: &Sink) -> Outcome {
        let Some(bluetooth) = self.bluetooth.ready().await else {
            return Outcome::Keep;
        };
        let Some(row) = published(sink, bluetooth_rows(&bluetooth.snapshot()), key) else {
            return Outcome::Keep;
        };
        let set = if on {
            bluetooth.connect(id.clone()).await
        } else {
            bluetooth.disconnect(id.clone()).await
        };
        if set.is_ok() {
            settle(bluetooth.subscribe(), CONNECT, |state| {
                state
                    .device(&id)
                    .is_none_or(|device| device.connected == on)
            })
            .await;
        }
        let rows = bluetooth_rows(&bluetooth.snapshot());
        switched(sink, &row, rows, on, set)
    }

    async fn wifi(&self, key: &str, id: NetworkId, on: bool, sink: &Sink) -> Outcome {
        let Some(network) = self.network.ready().await else {
            return Outcome::Keep;
        };
        let Some(row) = published(sink, wifi_rows(&network.snapshot()), key) else {
            return Outcome::Keep;
        };
        let set = if on {
            network.connect_profile(id.clone()).await
        } else {
            network.disconnect(id.clone()).await
        };
        if set.is_ok() {
            settle(network.subscribe(), CONNECT, |state| {
                state
                    .known
                    .iter()
                    .find(|saved| saved.id == id)
                    .is_none_or(|saved| saved.active == on)
            })
            .await;
        }
        let rows = wifi_rows(&network.snapshot());
        switched(sink, &row, rows, on, set)
    }
}

impl Plugin for Devices {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Devices"),
            icon: "drive-removable-media-symbolic".to_owned(),
            prefix: None,
            priority: 66,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let mut rows = Vec::new();
        if let Some(bluetooth) = self.bluetooth.ready().await {
            rows.extend(bluetooth_rows(&bluetooth.snapshot()));
        }
        if let Some(network) = self.network.ready().await {
            rows.extend(wifi_rows(&network.snapshot()));
        }
        if let Some(removable) = self.removable.ready().await {
            rows.extend(drive_rows(&removable.snapshot()));
        }
        if query.text.is_empty() {
            return self.started.answer(&query, &sink, connected(rows));
        }
        sink.answer(&query, matching(&query.text, rows));
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        let outcome = match target(&key) {
            Some(Target::Drive(id)) => self.drive(&key, id, &action, &sink).await,
            _ => Outcome::Keep,
        };
        sink.finish(activation, outcome);
    }

    async fn toggle(&self, activation: ActivationId, key: String, on: bool, sink: Sink) {
        let outcome = match target(&key) {
            Some(Target::Bluetooth(id)) => self.bluetooth(&key, id, on, &sink).await,
            Some(Target::WiFi(id)) => self.wifi(&key, id, on, &sink).await,
            _ => Outcome::Keep,
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        if !shown {
            self.started.hide(&sink);
        }
        self.network.shown(shown);
        self.bluetooth.shown(shown);
        self.removable.shown(shown);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/devices.rs"]
pub(crate) mod tests;
