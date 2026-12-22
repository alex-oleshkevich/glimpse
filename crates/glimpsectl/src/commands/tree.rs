use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::Serialize;
use zbus::Connection;

use super::{emit, within};

const PREFIX: &str = "me.aresa.Glimpse";
const ENDPOINTS: [&str; 13] = [
    "Calendar",
    "Clipboard",
    "NightLight",
    "Notifications",
    "Settings",
    "Weather",
    "Session.Actions",
    "Session.Compositor",
    "Session.Idle",
    "Shell.AppletHost",
    "Shell.Launcher",
    "Shell.Osd",
    "Shell.Panel",
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Running,
    Activatable,
    Offline,
}

#[derive(Debug, Serialize)]
struct Endpoint {
    interface: String,
    bus_name: String,
    path: String,
    state: State,
}

pub async fn tree(connection: &Connection, json: bool) -> Result<()> {
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    let running: BTreeSet<_> = within(dbus.list_names())
        .await?
        .into_iter()
        .map(|name| name.to_string())
        .collect();
    let activatable: BTreeSet<_> = within(dbus.list_activatable_names())
        .await?
        .into_iter()
        .map(|name| name.to_string())
        .collect();
    let endpoints = discover(&running, &activatable);

    if json {
        return emit(&endpoints);
    }

    crate::render::print(&render(&endpoints))?;
    Ok(())
}

fn render(endpoints: &[Endpoint]) -> String {
    let mut output = PREFIX.to_owned();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for endpoint in endpoints {
        let name = &endpoint.bus_name[PREFIX.len() + 1..];
        let state = state_name(&endpoint.state);
        if let Some((group, member)) = name.split_once('.') {
            let label = match member.split_once('.') {
                Some((service, id)) => format!("{service} ({id})"),
                None => member.to_owned(),
            };
            groups
                .entry(group)
                .or_default()
                .push(format!("{label} [{state}]"));
        } else {
            output.push_str(&format!("\n├── {name} [{state}]"));
        }
    }
    let mut groups = groups.into_iter().peekable();
    while let Some((group, children)) = groups.next() {
        let (branch, stem) = if groups.peek().is_some() {
            ("├──", "│   ")
        } else {
            ("└──", "    ")
        };
        output.push_str(&format!("\n{branch} {group}"));
        for (index, child) in children.iter().enumerate() {
            let branch = if index + 1 == children.len() {
                "└──"
            } else {
                "├──"
            };
            output.push_str(&format!("\n{stem}{branch} {child}"));
        }
    }
    output
}

fn discover(running: &BTreeSet<String>, activatable: &BTreeSet<String>) -> Vec<Endpoint> {
    let mut endpoints = BTreeMap::new();
    for suffix in ENDPOINTS {
        let bus_name = format!("{PREFIX}.{suffix}");
        endpoints.insert(
            (suffix.to_owned(), bus_name.clone()),
            endpoint(suffix, &bus_name, running, activatable),
        );
    }

    for name in running.union(activatable) {
        let custom_suffix = if name.starts_with("me.aresa.Glimpse.Shell.Panel.")
            && glimpse_dbus::panel_id_from_bus_name(name).is_some()
        {
            Some("Shell.Panel")
        } else if let Some(suffix) = name.strip_prefix("me.aresa.Glimpse.Shell.AppletHost.") {
            let panel_name = format!("me.aresa.Glimpse.Shell.Panel.{suffix}");
            glimpse_dbus::panel_id_from_bus_name(&panel_name).map(|_| "Shell.AppletHost")
        } else {
            None
        };
        if let Some(suffix) = custom_suffix {
            endpoints.insert(
                (suffix.to_owned(), name.clone()),
                endpoint(suffix, name, running, activatable),
            );
        }
    }
    endpoints.into_values().collect()
}

fn endpoint(
    suffix: &str,
    bus_name: &str,
    running: &BTreeSet<String>,
    activatable: &BTreeSet<String>,
) -> Endpoint {
    let path = suffix.replace('.', "/");
    let state = match running.contains(bus_name) {
        true => State::Running,
        false if activatable.contains(bus_name) => State::Activatable,
        false => State::Offline,
    };
    Endpoint {
        interface: format!("{PREFIX}.{suffix}1"),
        bus_name: bus_name.to_owned(),
        path: format!("/me/aresa/Glimpse/{path}"),
        state,
    }
}

fn state_name(state: &State) -> &'static str {
    match state {
        State::Running => "running",
        State::Activatable => "activatable",
        State::Offline => "offline",
    }
}

#[cfg(test)]
#[path = "../../tests/unit/commands/tree.rs"]
pub(crate) mod tests;
