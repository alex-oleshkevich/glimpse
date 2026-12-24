use std::collections::HashMap;

use zbus::Connection;
use zbus::zvariant::{ObjectPath, Value};

use glimpse_dbus::network_manager as nm;

use super::Share;
use super::options::{self, Change, Options};

type Setting<'a> = HashMap<&'a str, Value<'a>>;
type Settings<'a> = HashMap<&'a str, Setting<'a>>;

const ROOT: &str = "/";
const WIRELESS: &str = "802-11-wireless";
const WIRELESS_SECURITY: &str = "802-11-wireless-security";
const UPDATE2_TO_DISK: u32 = 0x1;

fn path(value: &str) -> zbus::Result<ObjectPath<'_>> {
    ObjectPath::try_from(value).map_err(zbus::Error::from)
}

async fn manager(connection: &Connection) -> zbus::Result<nm::NetworkManagerProxy<'static>> {
    nm::NetworkManagerProxy::new(connection).await
}

async fn wireless(
    connection: &Connection,
    device: &str,
) -> zbus::Result<nm::DeviceWirelessProxy<'static>> {
    nm::DeviceWirelessProxy::builder(connection)
        .path(device.to_owned())?
        .build()
        .await
}

async fn profile(
    connection: &Connection,
    saved: &str,
) -> zbus::Result<nm::SettingsConnectionProxy<'static>> {
    nm::SettingsConnectionProxy::builder(connection)
        .path(saved.to_owned())?
        .build()
        .await
}

pub async fn scan(connection: &Connection, device: &str) -> zbus::Result<()> {
    wireless(connection, device)
        .await?
        .request_scan(HashMap::new())
        .await
}

pub async fn activate(
    connection: &Connection,
    saved: &str,
    device: &str,
    specific: &str,
) -> zbus::Result<()> {
    manager(connection)
        .await?
        .activate_connection(&path(saved)?, &path(device)?, &path(specific)?)
        .await
        .map(|_| ())
}

fn wifi_settings<'a>(ssid: &'a [u8], security: nm::Security, hidden: bool) -> Settings<'a> {
    let mut connection: Setting<'a> = HashMap::new();
    connection.insert("type", Value::from(WIRELESS));

    let mut wireless: Setting<'a> = HashMap::new();
    wireless.insert("ssid", Value::from(ssid));
    wireless.insert("mode", Value::from("infrastructure"));
    if hidden {
        wireless.insert("hidden", Value::from(true));
    }

    let mut settings: Settings<'a> = HashMap::new();
    settings.insert("connection", connection);
    settings.insert(WIRELESS, wireless);

    if let Some(management) = key_mgmt(security) {
        let mut guard: Setting<'a> = HashMap::new();
        guard.insert("key-mgmt", Value::from(management));
        settings.insert(WIRELESS_SECURITY, guard);
    }
    settings
}

/// The `key-mgmt` a fresh profile carries, or `None` for a network that needs no security setting.
/// **Enterprise is not one of them**: 802.1X wants a certificate, an identity and a phase-2 method,
/// none of which a password box collects, so it is refused rather than written as a PSK profile
/// NetworkManager will reject.
fn key_mgmt(security: nm::Security) -> Option<&'static str> {
    match security {
        nm::Security::Open => None,
        nm::Security::Owe => Some("owe"),
        nm::Security::Wep => Some("none"),
        nm::Security::Wpa3 => Some("sae"),
        nm::Security::Enterprise => None,
        nm::Security::Wpa | nm::Security::Wpa2 => Some("wpa-psk"),
    }
}

pub fn joinable(security: nm::Security) -> bool {
    !security.is_enterprise()
}

/// Whether a saved profile can join this access point. Two profiles may carry the same SSID with
/// different security, and activating the wrong one fails without ever asking for a password.
/// A WPA3 access point in transition mode answers a `wpa-psk` profile, which is why it takes both.
pub fn fits(profile: &nm::Profile, point: &nm::AccessPointProperties) -> bool {
    let saved = profile.key_mgmt.as_deref();
    match point.security() {
        nm::Security::Open => saved.is_none(),
        nm::Security::Owe => saved == Some("owe"),
        nm::Security::Wep => saved == Some("none"),
        nm::Security::Wpa | nm::Security::Wpa2 => saved == Some("wpa-psk"),
        nm::Security::Wpa3 => saved == Some("sae") || saved == Some("wpa-psk"),
        nm::Security::Enterprise => {
            saved == Some("wpa-eap") || saved == Some("wpa-eap-suite-b-192")
        }
    }
}

pub async fn add_and_activate(
    connection: &Connection,
    ssid: &[u8],
    security: nm::Security,
    hidden: bool,
    device: &str,
    specific: &str,
) -> zbus::Result<()> {
    let specific = if hidden { ROOT } else { specific };
    manager(connection)
        .await?
        .add_and_activate_connection2(
            wifi_settings(ssid, security, hidden),
            &path(device)?,
            &path(specific)?,
            HashMap::new(),
        )
        .await
        .map(|_| ())
}

pub async fn set_networking(connection: &Connection, enabled: bool) -> zbus::Result<()> {
    manager(connection).await?.enable(enabled).await
}

pub async fn set_wifi(connection: &Connection, enabled: bool) -> zbus::Result<()> {
    manager(connection)
        .await?
        .set_wireless_enabled(enabled)
        .await
}

pub async fn deactivate(connection: &Connection, active: &str) -> zbus::Result<()> {
    manager(connection)
        .await?
        .deactivate_connection(&path(active)?)
        .await
}

pub async fn forget(connection: &Connection, saved: &str) -> zbus::Result<()> {
    profile(connection, saved).await?.delete().await
}

fn borrowed(settings: &nm::Settings) -> Settings<'_> {
    let settings = settings.iter().map(|(group, entries)| {
        let entries = entries.iter();
        let entries = entries.map(|(key, value)| (key.as_str(), Value::from(value.clone())));
        (group.as_str(), entries.collect())
    });
    settings.collect()
}

async fn save(
    proxy: &nm::SettingsConnectionProxy<'_>,
    settings: &nm::Settings,
) -> zbus::Result<()> {
    proxy
        .update2(borrowed(settings), UPDATE2_TO_DISK, HashMap::new())
        .await
        .map(|_| ())
}

pub async fn options(connection: &Connection, saved: &str) -> zbus::Result<Options> {
    let settings = profile(connection, saved).await?.get_settings().await?;
    Ok(options::read(&settings))
}

pub async fn edit(
    connection: &Connection,
    saved: &str,
    device: Option<&str>,
    change: &Change,
) -> zbus::Result<()> {
    let proxy = profile(connection, saved).await?;
    let mut settings = proxy.get_settings().await?;
    options::apply(&mut settings, change);
    save(&proxy, &settings).await?;
    let Some(device) = device.filter(|_| !matches!(change, Change::Autoconnect(_))) else {
        return Ok(());
    };
    let running = nm::DeviceProxy::builder(connection)
        .path(device.to_owned())?
        .build()
        .await?;
    match running.reapply(HashMap::new(), 0, 0).await {
        Err(zbus::Error::MethodError(name, ..)) if name.ends_with(".IncompatibleConnection") => {
            match change {
                Change::Addresses { .. } => activate(connection, saved, device, ROOT).await,
                _ => Ok(()),
            }
        }
        outcome => outcome,
    }
}

pub async fn share(connection: &Connection, saved: &str) -> zbus::Result<Option<Share>> {
    let proxy = profile(connection, saved).await?;
    let settings = proxy.get_settings().await?;
    let found = nm::decode_profile(&settings);
    let ssid = settings.get(WIRELESS).and_then(|group| group.get("ssid"));
    let ssid = ssid.and_then(|ssid| Vec::<u8>::try_from(ssid.clone()).ok());
    let ssid = ssid.and_then(|ssid| String::from_utf8(ssid).ok());
    let security = nm::Security::of_profile(found.key_mgmt.as_deref());
    let (Some(ssid), false) = (ssid, security.is_enterprise()) else {
        return Ok(None);
    };
    let password = match security.needs_a_secret() {
        true => {
            let secrets = proxy.get_secrets(WIRELESS_SECURITY).await?;
            let password = secrets
                .get(WIRELESS_SECURITY)
                .and_then(|one| one.get("psk"));
            match password.and_then(|password| <&str>::try_from(password).ok()) {
                Some(password) => Some(password.to_owned()),
                None => return Ok(None),
            }
        }
        false => None,
    };
    Ok(Some(Share {
        ssid,
        password,
        hidden: found.hidden,
    }))
}

fn hotspot_settings<'a>(name: &'a str, password: &'a str) -> Settings<'a> {
    HashMap::from([
        (
            "connection",
            HashMap::from([
                ("id", Value::from("Hotspot")),
                ("type", Value::from(WIRELESS)),
                ("autoconnect", Value::from(false)),
            ]),
        ),
        (
            WIRELESS,
            HashMap::from([
                ("ssid", Value::from(name.as_bytes())),
                ("mode", Value::from("ap")),
            ]),
        ),
        (
            WIRELESS_SECURITY,
            HashMap::from([
                ("key-mgmt", Value::from("wpa-psk")),
                ("proto", Value::from(vec!["rsn"])),
                ("pairwise", Value::from(vec!["ccmp"])),
                ("group", Value::from(vec!["ccmp"])),
                ("psk", Value::from(password)),
            ]),
        ),
        ("ipv4", HashMap::from([("method", Value::from("shared"))])),
        ("ipv6", HashMap::from([("method", Value::from("ignore"))])),
    ])
}

pub async fn start_hotspot(
    connection: &Connection,
    saved: Option<&str>,
    device: &str,
    name: &str,
    password: &str,
) -> zbus::Result<()> {
    let mut wanted = hotspot_settings(name, password);
    let Some(saved) = saved else {
        let manager = manager(connection).await?;
        return manager
            .add_and_activate_connection2(wanted, &path(device)?, &path(ROOT)?, HashMap::new())
            .await
            .map(|_| ());
    };
    let proxy = profile(connection, saved).await?;
    let mut held = proxy.get_settings().await?;
    options::drop_legacy(&mut held);
    if let Some(group) = held.get_mut("connection") {
        group.remove("interface-name");
    }
    held.remove(WIRELESS_SECURITY);
    let mut settings = borrowed(&held);
    for group in [WIRELESS, WIRELESS_SECURITY] {
        let new = wanted.remove(group).unwrap_or_default();
        settings.entry(group).or_default().extend(new);
    }
    proxy
        .update2(settings, UPDATE2_TO_DISK, HashMap::new())
        .await?;
    activate(connection, saved, device, ROOT).await
}

/// Bring a device up on whichever saved profile NetworkManager judges best, which is what a wired
/// row needs: it is a device, not a profile, and one may not have been written for it yet.
pub async fn activate_device(connection: &Connection, device: &str) -> zbus::Result<()> {
    manager(connection)
        .await?
        .activate_connection(&path(ROOT)?, &path(device)?, &path(ROOT)?)
        .await
        .map(|_| ())
}

pub async fn activate_vpn(connection: &Connection, saved: &str) -> zbus::Result<()> {
    manager(connection)
        .await?
        .activate_connection(&path(saved)?, &path(ROOT)?, &path(ROOT)?)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests;
