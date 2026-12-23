use std::path::PathBuf;

use glimpse_dbus::bluez::DeviceIcon;
use glimpse_dbus::udisks2::Media;
use glimpse_services::{
    Adapter, Device, Drive, RemovableEncryption, RemovableMount, Saved, Volume, VolumeId,
};

use super::*;

fn on(row: &RowSpec) -> bool {
    match row.kind {
        Kind::Toggle { on, .. } => on,
        ref kind => panic!("not a toggle: {kind:?}"),
    }
}

fn device(id: &str, icon: DeviceIcon, paired: bool, connected: bool) -> Device {
    Device {
        id: DeviceId::new(id),
        address: "AA:BB:CC:DD:EE:FF".to_owned(),
        name: "Headset".to_owned(),
        icon,
        paired,
        bonded: paired,
        trusted: paired,
        blocked: false,
        connected,
        battery: None,
        codec: None,
        rssi: None,
        profiles: Vec::new(),
        busy: None,
        failure: None,
    }
}

fn bluetooth(power: Power, devices: Vec<Device>) -> BluetoothState {
    BluetoothState {
        adapter: Some(Adapter {
            alias: "laptop".to_owned(),
            power,
            discoverable: false,
        }),
        devices,
        ..BluetoothState::default()
    }
}

fn saved(id: &str, name: Option<&str>, in_range: bool, active: bool) -> Saved {
    Saved {
        id: NetworkId::new(id),
        name: name.map(str::to_owned),
        kind: "802-11-wireless".to_owned(),
        uuid: None,
        autoconnect: true,
        in_range,
        active,
        busy: None,
    }
}

fn drive(volumes: Vec<Volume>, media_available: bool) -> Drive {
    Drive {
        id: DriveId::new("/org/freedesktop/UDisks2/drives/Stick"),
        name: "Stick".to_owned(),
        media: Media::Thumb,
        size: 1 << 30,
        ejectable: true,
        can_power_off: true,
        media_available,
        busy: None,
        failure: None,
        volumes,
    }
}

fn volume(mounted: Option<&str>) -> Volume {
    Volume {
        id: VolumeId::new("/org/freedesktop/UDisks2/block_devices/sda1"),
        label: "STICK".to_owned(),
        fs: Some("vfat".to_owned()),
        size: 1 << 30,
        read_only: false,
        encryption: RemovableEncryption::None,
        mount: mounted.map(|at| RemovableMount {
            at: PathBuf::from(at),
            capacity: None,
        }),
        busy: None,
        failure: None,
    }
}

fn actions(row: &RowSpec) -> Vec<(&str, &Effect)> {
    row.actions
        .iter()
        .map(|action| (action.id.as_str(), &action.effect))
        .collect()
}

#[test]
fn bluetooth_devices_are_known_ones_as_toggles() {
    let devices = vec![
        device("/org/bluez/hci0/dev_AA", DeviceIcon::Headset, true, true),
        device("/org/bluez/hci0/dev_BB", DeviceIcon::Unknown, false, false),
    ];
    let rows = bluetooth_rows(&bluetooth(Power::On, devices.clone()));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, "bt:/org/bluez/hci0/dev_AA");
    assert!(on(&rows[0]));
    assert_eq!(rows[0].icon.as_deref(), Some("audio-headset-symbolic"));
    assert!(bluetooth_rows(&bluetooth(Power::Off, devices)).is_empty());
}

#[test]
fn saved_networks_in_range_are_toggles() {
    let state = NetworkState {
        known: vec![
            saved(
                "/org/freedesktop/NetworkManager/Settings/3",
                Some("Home"),
                true,
                true,
            ),
            saved(
                "/org/freedesktop/NetworkManager/Settings/4",
                Some("Cafe"),
                true,
                false,
            ),
            saved(
                "/org/freedesktop/NetworkManager/Settings/5",
                Some("Away"),
                false,
                false,
            ),
            saved(
                "/org/freedesktop/NetworkManager/Settings/6",
                None,
                true,
                false,
            ),
        ],
        ..NetworkState::default()
    };
    let rows = wifi_rows(&state);
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "wifi:/org/freedesktop/NetworkManager/Settings/3",
            "wifi:/org/freedesktop/NetworkManager/Settings/4",
            "wifi:/org/freedesktop/NetworkManager/Settings/6",
        ]
    );
    assert!(on(&rows[0]));
    assert!(!on(&rows[1]));
    let start = connected(rows.clone());
    assert_eq!(start.len(), 1);
    assert_eq!(start[0].relevance, 60.0);
    assert_eq!(rows[2].title, "Wi-Fi network");
}

#[test]
fn drive_rows_open_a_mounted_volume_and_mount_otherwise() {
    let mounted = drive_rows(&RemovableState {
        drives: vec![drive(vec![volume(Some("/run/media/u/STICK"))], true)],
    });
    assert_eq!(mounted.len(), 1);
    assert_eq!(
        mounted[0].key,
        "drive:/org/freedesktop/UDisks2/drives/Stick"
    );
    assert_eq!(mounted[0].kind, Kind::Menu);
    assert_eq!(
        actions(&mounted[0]),
        [
            (
                "open",
                &Effect::Open("file:///run/media/u/STICK".to_owned())
            ),
            ("eject", &Effect::Run),
        ]
    );
    let unmounted = drive_rows(&RemovableState {
        drives: vec![drive(vec![volume(None)], true)],
    });
    assert_eq!(
        actions(&unmounted[0]),
        [("mount", &Effect::Run), ("eject", &Effect::Run)]
    );
    let empty = drive_rows(&RemovableState {
        drives: vec![drive(Vec::new(), false)],
    });
    assert!(empty.is_empty());
}

#[test]
fn devices_target_parses_its_own_keys() {
    assert_eq!(
        target("bt:/a"),
        Some(Target::Bluetooth(DeviceId::new("/a")))
    );
    assert_eq!(target("wifi:/b"), Some(Target::WiFi(NetworkId::new("/b"))));
    assert_eq!(target("drive:/c"), Some(Target::Drive(DriveId::new("/c"))));
    assert_eq!(target("vpn:/d"), None);
    assert_eq!(target("bt"), None);
}
