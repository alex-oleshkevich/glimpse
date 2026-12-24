use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use zbus::zvariant::{OwnedValue, Value};

use glimpse_dbus::network_manager as nm;

type Group = HashMap<String, OwnedValue>;

const IPV4: &str = "ipv4";
const IPV6: &str = "ipv6";
const LEGACY: [&str; 3] = ["addresses", "routes", "dns"];
const MAC: &str = "assigned-mac-address";
const OLD_MAC: [&str; 2] = ["cloned-mac-address", "mac-address-randomization"];
const METERED: i32 = 1;
const NOT_METERED: i32 = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Method {
    #[default]
    Automatic,
    Manual,
    Off,
    Other,
}

impl Method {
    fn read(name: Option<&str>) -> Self {
        match name {
            None | Some("auto") => Self::Automatic,
            Some("manual") => Self::Manual,
            Some("disabled") => Self::Off,
            Some(_) => Self::Other,
        }
    }

    fn name(self) -> Option<&'static str> {
        match self {
            Self::Automatic => Some("auto"),
            Self::Manual => Some("manual"),
            Self::Off => Some("disabled"),
            Self::Other => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mac {
    #[default]
    Default,
    Permanent,
    Random,
    Stable,
    Other,
}

impl Mac {
    fn read(name: Option<&str>) -> Self {
        match name {
            None => Self::Default,
            Some("permanent") => Self::Permanent,
            Some("random") => Self::Random,
            Some("stable") => Self::Stable,
            Some(_) => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub autoconnect: bool,
    pub metered: Option<bool>,
    pub ipv4: Method,
    pub address: Option<(Ipv4Addr, u8)>,
    pub gateway: Option<Ipv4Addr>,
    pub auto_dns: bool,
    pub dns: Vec<IpAddr>,
    pub ipv6: Method,
    pub mac: Mac,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Autoconnect(bool),
    Metered(bool),
    Addresses { from: Options, to: Options },
}

fn text<'a>(group: Option<&'a Group>, key: &str) -> Option<&'a str> {
    <&str>::try_from(group?.get(key)?).ok()
}

fn set<'a>(group: &mut Group, key: &str, value: impl Into<Value<'a>>) {
    if let Ok(value) = OwnedValue::try_from(value.into()) {
        group.insert(key.to_owned(), value);
    }
}

fn clear(group: &mut Group, keys: &[&str]) {
    group.retain(|key, _| !keys.contains(&key.as_str()));
}

fn addresses(group: Option<&Group>) -> Vec<Group> {
    group
        .and_then(|group| group.get("address-data"))
        .and_then(|value| Vec::<Group>::try_from(value.clone()).ok())
        .unwrap_or_default()
}

fn servers(group: Option<&Group>) -> impl Iterator<Item = IpAddr> {
    let found = group
        .and_then(|group| group.get("dns-data"))
        .and_then(|value| Vec::<String>::try_from(value.clone()).ok());
    let found = found.unwrap_or_default().into_iter();
    found.filter_map(|server| server.parse().ok())
}

fn ignores_dns(group: Option<&Group>) -> bool {
    group
        .and_then(|group| group.get("ignore-auto-dns"))
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or_default()
}

fn hardware(settings: &nm::Settings) -> Option<String> {
    text(settings.get("connection"), "type").map(str::to_owned)
}

pub fn read(settings: &nm::Settings) -> Options {
    let (ipv4, ipv6) = (settings.get(IPV4), settings.get(IPV6));
    let connection = settings.get("connection");
    let metered = connection
        .and_then(|group| group.get("metered"))
        .and_then(|value| i32::try_from(value).ok());
    let address = addresses(ipv4).into_iter().next().and_then(|entry| {
        let address = text(Some(&entry), "address")?.parse().ok()?;
        let prefix = u32::try_from(entry.get("prefix")?).ok()?;
        Some((address, u8::try_from(prefix).ok()?))
    });
    let mac = hardware(settings);
    let mac = mac.and_then(|kind| text(settings.get(&kind), MAC));
    Options {
        autoconnect: nm::decode_profile(settings).autoconnect,
        metered: match metered {
            Some(METERED) => Some(true),
            Some(NOT_METERED) => Some(false),
            _ => None,
        },
        ipv4: Method::read(text(ipv4, "method")),
        address,
        gateway: text(ipv4, "gateway").and_then(|gateway| gateway.parse().ok()),
        auto_dns: !ignores_dns(ipv4) && !ignores_dns(ipv6),
        dns: servers(ipv4).chain(servers(ipv6)).collect(),
        ipv6: Method::read(text(ipv6, "method")),
        mac: Mac::read(mac),
    }
}

pub fn apply(settings: &mut nm::Settings, change: &Change) {
    drop_legacy(settings);
    let connection = settings.entry("connection".to_owned()).or_default();
    match change {
        Change::Autoconnect(on) => set(connection, "autoconnect", *on),
        Change::Metered(true) => set(connection, "metered", METERED),
        Change::Metered(false) => set(connection, "metered", NOT_METERED),
        Change::Addresses { from, to } => write(settings, from, to),
    }
}

pub fn drop_legacy(settings: &mut nm::Settings) {
    for family in [IPV4, IPV6] {
        if let Some(group) = settings.get_mut(family) {
            clear(group, &LEGACY);
        }
    }
}

fn write(settings: &mut nm::Settings, from: &Options, to: &Options) {
    let new_dns = (from.auto_dns, &from.dns) != (to.auto_dns, &to.dns);
    for (family, before, after) in [(IPV4, from.ipv4, to.ipv4), (IPV6, from.ipv6, to.ipv6)] {
        let group = settings.entry(family.to_owned()).or_default();
        if before != after {
            put_method(group, after);
        }
        if (new_dns || before != after) && after != Method::Off {
            let same_family = |server: &&IpAddr| server.is_ipv4() == (family == IPV4);
            let servers = to.dns.iter().filter(same_family);
            let servers: Vec<String> = servers.map(IpAddr::to_string).collect();
            set(group, "dns-data", servers);
            set(group, "ignore-auto-dns", !to.auto_dns);
        }
    }
    if to.ipv4 == Method::Manual
        && (from.ipv4, from.address, from.gateway) != (to.ipv4, to.address, to.gateway)
    {
        put_address(settings.entry(IPV4.to_owned()).or_default(), to);
    }
    if from.mac != to.mac {
        put_mac(settings, to.mac);
    }
}

fn put_method(group: &mut Group, method: Method) {
    let Some(name) = method.name() else {
        return;
    };
    set(group, "method", name);
    if method != Method::Manual {
        clear(group, &["address-data", "gateway"]);
    }
    if method == Method::Off {
        clear(group, &["dns-data", "dns-search", "ignore-auto-dns"]);
    }
}

fn put_address(group: &mut Group, to: &Options) {
    let Some((address, prefix)) = to.address else {
        return;
    };
    let mut entry = Group::new();
    set(&mut entry, "address", address.to_string());
    set(&mut entry, "prefix", u32::from(prefix));
    let others = addresses(Some(group)).into_iter().skip(1);
    let all: Vec<Group> = [entry].into_iter().chain(others).collect();
    set(group, "address-data", all);
    match to.gateway {
        Some(gateway) => set(group, "gateway", gateway.to_string()),
        None => drop(group.remove("gateway")),
    }
}

fn put_mac(settings: &mut nm::Settings, mac: Mac) {
    let Some(kind) = hardware(settings) else {
        return;
    };
    let group = settings.entry(kind).or_default();
    clear(group, &OLD_MAC);
    match mac {
        Mac::Default => drop(group.remove(MAC)),
        Mac::Permanent => set(group, MAC, "permanent"),
        Mac::Random => set(group, MAC, "random"),
        Mac::Stable => set(group, MAC, "stable"),
        Mac::Other => {}
    }
}

#[cfg(test)]
mod tests;
