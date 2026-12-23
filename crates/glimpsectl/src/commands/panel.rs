use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use glimpse_dbus::gtk_actions::{GtkActionsProxy, object_path};
use glimpse_dbus::panel::{INTERFACE, PATH, Panel1Proxy};
use glimpse_dbus::{applet_host_name, panel_bus_name, panel_id_from_bus_name};
use serde::Serialize;
use zbus::Connection;
use zbus::export::futures_core::Stream;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedValue;

use super::{emit, safe, within, yes_no};
use crate::cli::{
    AppletCommand, AppletTarget, PanelCommand, PanelTarget, PopoversCommand, Position,
};
use crate::errors::{Gone, Refused};
use crate::render::{self, Table};

type Record = HashMap<String, OwnedValue>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Indicator {
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overlay: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tooltip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    badge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attention: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    severity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    class: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct AppletRow {
    #[serde(skip)]
    action: String,
    connector: String,
    position: Position,
    zone: String,
    index: u32,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    alive: bool,
    #[serde(rename = "own-view")]
    own_view: bool,
    popover: bool,
    indicators: Vec<Indicator>,
}

fn text(values: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    Some(safe(<&str>::try_from(values.get(key)?).ok()?))
}

fn flag(values: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    bool::try_from(values.get(key)?).ok()
}

fn decode(values: Record) -> Option<AppletRow> {
    let action = <&str>::try_from(values.get("Id")?).ok()?;
    action.strip_prefix("applet.")?.parse::<u64>().ok()?;
    let indicators = Vec::<Record>::try_from(values.get("Indicators")?.clone())
        .ok()?
        .iter()
        .map(|values| {
            Some(Indicator {
                icon: text(values, "Icon"),
                overlay: text(values, "Overlay"),
                dot: text(values, "Dot"),
                label: text(values, "Label"),
                tooltip: text(values, "Tooltip"),
                badge: text(values, "Badge"),
                attention: Some(flag(values, "Attention")?),
                notice: Some(flag(values, "Notice")?),
                severity: text(values, "Severity"),
                class: text(values, "Class"),
            })
        })
        .collect::<Option<_>>()?;
    Some(AppletRow {
        action: action.to_owned(),
        connector: text(&values, "Connector")?,
        position: text(&values, "Position")?.parse().ok()?,
        zone: text(&values, "Zone")?,
        index: u32::try_from(values.get("Index")?).ok()?,
        name: text(&values, "Name")?,
        kind: text(&values, "Kind"),
        alive: flag(&values, "Alive")?,
        own_view: flag(&values, "OwnView")?,
        popover: flag(&values, "Popover")?,
        indicators,
    })
}

fn sort(rows: &mut [AppletRow]) {
    let zone = |zone: &str| match zone {
        "left" => 0,
        "center" => 1,
        "right" => 2,
        _ => 3,
    };
    rows.sort_by(|a, b| {
        (&a.connector, a.position, zone(&a.zone), a.index).cmp(&(
            &b.connector,
            b.position,
            zone(&b.zone),
            b.index,
        ))
    });
}

async fn rows(proxy: &Panel1Proxy<'_>) -> Result<Vec<AppletRow>> {
    let mut ids = BTreeSet::new();
    let mut rows = Vec::new();
    for record in within(proxy.applets()).await? {
        let row = decode(record).ok_or_else(|| Refused("invalid panel applet".into()))?;
        if !ids.insert(row.action.clone()) {
            return Err(Refused("duplicate panel applet id".into()).into());
        }
        rows.push(row);
    }
    sort(&mut rows);
    Ok(rows)
}

fn indicator_summary(row: &AppletRow) -> String {
    let value = if row.own_view {
        "(own view)".to_owned()
    } else if row.indicators.is_empty() {
        "—".to_owned()
    } else {
        row.indicators
            .iter()
            .map(|indicator| match (&indicator.icon, &indicator.label) {
                (Some(icon), Some(label)) => format!("{icon} \"{label}\""),
                (Some(icon), None) => icon.clone(),
                (None, Some(label)) => format!("\"{label}\""),
                (None, None) => "—".to_owned(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    if row.alive {
        value
    } else {
        format!("{value} (panicked)")
    }
}

fn cells(row: &AppletRow) -> [String; 9] {
    [
        row.connector.clone(),
        row.position.to_string(),
        row.zone.clone(),
        row.index.to_string(),
        row.name.clone(),
        row.kind.clone().unwrap_or_else(|| "—".into()),
        yes_no(row.alive).to_owned(),
        yes_no(row.popover).to_owned(),
        indicator_summary(row),
    ]
}

fn print_rows(rows: &[AppletRow], json: bool) -> Result<()> {
    if json {
        return emit(&rows);
    }
    render::print(
        &Table::default()
            .with_headers([
                "OUTPUT",
                "BAR",
                "ZONE",
                "#",
                "APPLET",
                "KIND",
                "ALIVE",
                "POPOVER",
                "INDICATORS",
            ])
            .with_empty("no applets")
            .with_rows(rows.iter().map(cells))
            .render(),
    )?;
    Ok(())
}

async fn proxy(
    connection: &Connection,
    owner: zbus::names::OwnedUniqueName,
) -> Result<Panel1Proxy<'static>> {
    within(
        Panel1Proxy::builder(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build(),
    )
    .await
}

pub(super) async fn panel_owner(
    dbus: &zbus::fdo::DBusProxy<'_>,
    app_id: &str,
) -> Result<OwnedUniqueName> {
    let name = panel_bus_name(app_id);
    let owner = within(dbus.get_name_owner(name.as_str().try_into()?)).await?;
    if within(dbus.get_name_owner(app_id.try_into()?)).await? != owner {
        return Err(Refused("the panel and GTK application have different owners".into()).into());
    }
    Ok(owner)
}

async fn instance(connection: &Connection, app_id: &str) -> Result<Panel1Proxy<'static>> {
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    proxy(connection, panel_owner(&dbus, app_id).await?).await
}

fn print_watch_row(row: &AppletRow, json: bool) -> Result<render::Flow> {
    if json {
        render::print(&serde_json::to_string(row)?)
    } else {
        render::print(&Table::default().with_row(cells(row)).render())
    }
}

fn removal_line(action: &str, json: bool) -> Option<String> {
    let serial = action.strip_prefix("applet.")?;
    Some(if json {
        serde_json::json!({"removed": action}).to_string()
    } else {
        format!("{serial} removed")
    })
}

async fn applets(connection: &Connection, app_id: &str, watch: bool, json: bool) -> Result<()> {
    if !watch {
        let panel = instance(connection, app_id).await?;
        return print_rows(&rows(&panel).await?, json);
    }
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    let name = panel_bus_name(app_id);
    let mut owners = Box::pin(within(dbus.receive_name_owner_changed()).await?);
    let owner = panel_owner(&dbus, app_id).await?;
    let followed = owner.clone();
    let mut lost = Box::pin(async move {
        loop {
            let Some(change) = std::future::poll_fn(|cx| owners.as_mut().poll_next(cx)).await
            else {
                return Err(Gone.into());
            };
            let args = change.args()?;
            if (args.name().as_str() == name || args.name().as_str() == app_id)
                && args
                    .old_owner()
                    .as_ref()
                    .is_some_and(|old| old.as_str() == followed.as_str())
            {
                return Err(Gone.into());
            }
        }
    });
    let follow = async {
        let panel = proxy(connection, owner).await?;
        let mut changes = within(glimpse_dbus::changes(panel.inner())).await?;
        let mut visible: Vec<AppletRow> = Vec::new();
        loop {
            let next = rows(&panel).await?;
            for row in &visible {
                if !next.iter().any(|current| current.action == row.action)
                    && let Some(line) = removal_line(&row.action, json)
                    && let render::Flow::Stop = render::print(&line)?
                {
                    return Ok(());
                }
            }
            for row in &next {
                if !visible.contains(row)
                    && let render::Flow::Stop = print_watch_row(row, json)?
                {
                    return Ok(());
                }
            }
            visible = next;
            std::future::poll_fn(|cx| changes.as_mut().poll_next(cx))
                .await
                .ok_or(Gone)?;
        }
    };
    tokio::select! {
        biased;
        result = &mut lost => result,
        result = follow => result,
    }
}

pub async fn panel(
    connection: &Connection,
    app_id: &str,
    command: PanelCommand,
    json: bool,
) -> Result<()> {
    match command {
        PanelCommand::List { watch } => panel_list(connection, watch, json).await,
        PanelCommand::Reload => panel_reload(connection, app_id).await,
        PanelCommand::Show(target) => visibility(connection, app_id, "show", &target, 0).await,
        PanelCommand::Hide(target) => visibility(connection, app_id, "hide", &target, 0).await,
        PanelCommand::Toggle(target) => visibility(connection, app_id, "toggle", &target, 0).await,
        PanelCommand::Reveal(args) => {
            let duration = args.duration.unwrap_or(0);
            visibility(connection, app_id, "reveal", &args.target, duration).await
        }
        PanelCommand::Conceal(target) => {
            visibility(connection, app_id, "conceal", &target, 0).await
        }
        PanelCommand::Popovers(PopoversCommand::Close) => {
            let panel = instance(connection, app_id).await?;
            within(panel.close_popovers()).await
        }
    }
}

async fn visibility(
    connection: &Connection,
    app_id: &str,
    verb: &str,
    target: &PanelTarget,
    duration: u32,
) -> Result<()> {
    let panel = instance(connection, app_id).await?;
    let bars = decode_bars(within(panel.bars()).await?)
        .ok_or_else(|| Refused("invalid panel bars".into()))?;
    select(&bars, target)?;
    let output = target.output.as_deref().unwrap_or_default();
    let edge = target.edge.map(|edge| edge.to_string()).unwrap_or_default();
    within(panel.set_visibility(verb, output, &edge, duration)).await
}

fn select(bars: &[BarRow], target: &PanelTarget) -> Result<(), Refused> {
    let matched = bars.iter().any(|bar| {
        target
            .output
            .as_ref()
            .is_none_or(|output| *output == bar.connector)
            && target.edge.is_none_or(|wanted| wanted == bar.position)
    });
    if matched {
        return Ok(());
    }
    let mut selector = Vec::new();
    if let Some(output) = &target.output {
        selector.push(format!("--output {}", safe(output)));
    }
    if let Some(edge) = target.edge {
        selector.push(format!("--edge {edge}"));
    }
    Err(Refused(match selector.is_empty() {
        true => "the panel has no bars".into(),
        false => format!("no panel matches {}", selector.join(" ")),
    }))
}

fn resolve_live<'a>(
    rows: &'a [AppletRow],
    target: &AppletTarget,
) -> Result<&'a AppletRow, Refused> {
    let mut matching = rows.iter().filter(|row| {
        row.name == target.name
            && target
                .output
                .as_ref()
                .is_none_or(|output| row.connector == *output)
            && target.edge.is_none_or(|edge| row.position == edge)
    });
    let row = matching.next().ok_or_else(|| {
        Refused(format!(
            "no matching applet `{}`; use applet list",
            target.name
        ))
    })?;
    if matching.next().is_some() {
        return Err(Refused(format!(
            "applet `{}` is ambiguous; pass --output and --edge",
            target.name
        )));
    }
    Ok(row)
}

pub async fn applet_live(
    connection: &Connection,
    app_id: &str,
    command: AppletCommand,
    json: bool,
) -> Result<()> {
    if let AppletCommand::List { watch, .. } = command {
        return applets(connection, app_id, watch, json).await;
    }
    let target = match &command {
        AppletCommand::Inspect { target, .. }
        | AppletCommand::Click { target, .. }
        | AppletCommand::Scroll { target, .. }
        | AppletCommand::Open(target)
        | AppletCommand::Close(target)
        | AppletCommand::Toggle(target) => target,
        _ => return Err(Refused("expected a live applet command".into()).into()),
    };
    let panel = instance(connection, app_id).await?;
    let rows = rows(&panel).await?;
    let row = resolve_live(&rows, target)?;
    let id = row.action.as_str();
    match command {
        AppletCommand::Inspect { .. } if json => emit(row),
        AppletCommand::Inspect { .. } => print_rows(std::slice::from_ref(row), false),
        AppletCommand::Click { .. } | AppletCommand::Scroll { .. } if row.own_view => Err(Refused(
            format!("{} takes input per item; use applet open", target.name),
        )
        .into()),
        AppletCommand::Click { button, .. } => within(panel.click(id, button)).await,
        AppletCommand::Scroll {
            direction, steps, ..
        } => {
            let (dx, dy) = direction.delta();
            for _ in 0..steps {
                within(panel.scroll(id, dx, dy)).await?;
            }
            Ok(())
        }
        AppletCommand::Open(_) => within(panel.open(id)).await,
        AppletCommand::Close(_) => within(panel.close(id)).await,
        AppletCommand::Toggle(_) => within(panel.toggle(id)).await,
        _ => unreachable!(),
    }
}

async fn panel_owners(dbus: &zbus::fdo::DBusProxy<'_>) -> Result<Vec<(String, OwnedUniqueName)>> {
    let mut panels = Vec::new();
    for name in within(dbus.list_names()).await? {
        if let Some(id) = panel_id_from_bus_name(name.as_str())
            && panel_bus_name(&id) == name.as_str()
            && let Ok(owner) = panel_owner(dbus, &id).await
        {
            panels.push((id, owner));
        }
    }
    panels.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(panels)
}

pub(super) async fn panel_names(connection: &Connection) -> Result<Vec<String>> {
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    Ok(panel_owners(&dbus)
        .await?
        .into_iter()
        .map(|(id, _)| id)
        .collect())
}

#[derive(Serialize)]
struct PanelRow {
    app_id: String,
    #[serde(skip)]
    owner: String,
    pid: Option<u32>,
    unit: Option<String>,
    version: Option<String>,
    config: Option<(bool, String)>,
    bars: Option<Vec<BarRow>>,
    applet_count: Option<usize>,
    applet_host: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct BarRow {
    index: u32,
    connector: String,
    position: Position,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'static str>,
}

fn decode_bars(records: Vec<Record>) -> Option<Vec<BarRow>> {
    records
        .into_iter()
        .map(|record| {
            let state = match (flag(&record, "Pinned"), flag(&record, "Visible")) {
                (Some(true), Some(_)) => Some("shown"),
                (Some(false), Some(true)) => Some("revealed"),
                (Some(false), Some(false)) => Some("hidden"),
                (None, None)
                    if !record.contains_key("Pinned") && !record.contains_key("Visible") =>
                {
                    None
                }
                _ => return None,
            };
            Some(BarRow {
                index: u32::try_from(record.get("Index")?).ok()?,
                connector: text(&record, "Connector")?,
                position: text(&record, "Edge")?.parse().ok()?,
                state,
            })
        })
        .collect()
}

async fn panel_row(
    connection: &Connection,
    dbus: &zbus::fdo::DBusProxy<'_>,
    app_id: String,
    owner: OwnedUniqueName,
    manager: Option<&glimpse_dbus::systemd1::Systemd1ManagerProxy<'_>>,
) -> Result<PanelRow> {
    use glimpse_dbus::systemd1::Systemd1UnitProxy;
    let pid = within(dbus.get_connection_unix_process_id(owner.as_str().try_into()?))
        .await
        .ok();
    let unit = async {
        let manager = manager?;
        let path = within(manager.get_unit_by_pid(pid?)).await.ok()?;
        let unit = within(
            Systemd1UnitProxy::builder(connection)
                .destination(manager.inner().destination().as_str().to_owned())
                .ok()?
                .path(path)
                .ok()?
                .cache_properties(CacheProperties::No)
                .build(),
        )
        .await
        .ok()?;
        within(unit.id()).await.ok()
    }
    .await;
    let descriptions = async {
        let actions = within(
            GtkActionsProxy::builder(connection)
                .destination(owner.clone())
                .ok()?
                .path(object_path(&app_id))
                .ok()?
                .cache_properties(CacheProperties::No)
                .build(),
        )
        .await
        .ok()?;
        within(actions.describe_all()).await.ok()
    }
    .await;
    let version = descriptions
        .as_ref()
        .and_then(|descriptions| descriptions.get("version"))
        .and_then(|(_, _, state)| state.first())
        .and_then(|value| String::try_from(value.clone()).ok())
        .map(|value| safe(&value));
    let config = descriptions
        .as_ref()
        .and_then(|descriptions| descriptions.get("config-status"))
        .and_then(|(_, _, state)| state.first())
        .and_then(|value| zbus::zvariant::Structure::try_from(value.clone()).ok())
        .and_then(|value| <(bool, String)>::try_from(value).ok())
        .map(|(ok, message)| (ok, safe(&message)));
    let (bars, applet_count) = match proxy(connection, owner.clone()).await {
        Ok(panel) => (
            within(panel.bars()).await.ok().and_then(decode_bars),
            rows(&panel).await.ok().map(|rows| rows.len()),
        ),
        Err(_) => (None, None),
    };
    let host = applet_host_name(&app_id);
    let host = within(dbus.get_name_owner(host.as_str().try_into()?))
        .await
        .ok();
    let applet_host = match (pid, host) {
        (Some(pid), Some(host)) => {
            within(dbus.get_connection_unix_process_id(host.as_str().try_into()?))
                .await
                .is_ok_and(|host_pid| host_pid == pid)
        }
        _ => false,
    };
    Ok(PanelRow {
        app_id,
        owner: owner.to_string(),
        pid,
        unit,
        version,
        config,
        bars,
        applet_count,
        applet_host,
    })
}

async fn panel_rows(connection: &Connection) -> Result<Vec<PanelRow>> {
    use glimpse_dbus::systemd1::Systemd1ManagerProxy;
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    let manager = match within(dbus.get_name_owner("org.freedesktop.systemd1".try_into()?)).await {
        Ok(owner) => within(
            Systemd1ManagerProxy::builder(connection)
                .destination(owner)?
                .cache_properties(CacheProperties::No)
                .build(),
        )
        .await
        .ok(),
        Err(_) => None,
    };
    let mut result = Vec::new();
    for (app_id, owner) in panel_owners(&dbus).await? {
        result.push(panel_row(connection, &dbus, app_id, owner, manager.as_ref()).await?);
    }
    Ok(result)
}

fn print_panels(rows: &[PanelRow], json: bool, watch: bool) -> Result<render::Flow> {
    if json {
        return render::print(&if watch {
            serde_json::to_string(rows)?
        } else {
            serde_json::to_string_pretty(rows)?
        });
    }
    render::print(
        &Table::default()
            .with_headers([
                "APP ID", "PID", "UNIT", "VERSION", "CONFIG", "BARS", "APPLETS", "HOST",
            ])
            .with_empty("no panels")
            .with_rows(rows.iter().map(|row| {
                [
                    safe(&row.app_id),
                    row.pid
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "-".into()),
                    row.unit.as_deref().map(safe).unwrap_or_else(|| "-".into()),
                    row.version.clone().unwrap_or_else(|| "unknown".into()),
                    row.config
                        .as_ref()
                        .map(|(ok, message)| {
                            if *ok {
                                "ok".into()
                            } else {
                                format!("rejected: {message}")
                            }
                        })
                        .unwrap_or_else(|| "unknown".into()),
                    row.bars
                        .as_ref()
                        .map(|bars| {
                            bars.iter()
                                .map(|bar| {
                                    let state = bar.state.unwrap_or("unknown");
                                    format!(
                                        "{}:{}:{}:{state}",
                                        bar.index, bar.connector, bar.position
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_else(|| "unknown".into()),
                    row.applet_count
                        .map(|count| count.to_string())
                        .unwrap_or_else(|| "unknown".into()),
                    yes_no(row.applet_host).into(),
                ]
            }))
            .render(),
    )
}

async fn panel_list(connection: &Connection, watch: bool, json: bool) -> Result<()> {
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    if !watch {
        print_panels(&panel_rows(connection).await?, json, false)?;
        return Ok(());
    }
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.gtk.Actions")?
        .member("Changed")?
        .build();
    let mut changes = Box::pin(
        within(zbus::MessageStream::for_match_rule(
            rule,
            connection,
            Some(64),
        ))
        .await?,
    );
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .path(PATH)?
        .member("PropertiesChanged")?
        .arg(0, INTERFACE)?
        .build();
    let mut properties = Box::pin(
        within(zbus::MessageStream::for_match_rule(
            rule,
            connection,
            Some(64),
        ))
        .await?,
    );
    let mut owners = Box::pin(within(dbus.receive_name_owner_changed()).await?);
    let mut ids = within(dbus.list_names())
        .await?
        .iter()
        .filter_map(|name| panel_id_from_bus_name(name.as_str()))
        .collect::<BTreeSet<_>>();
    let mut visible: Option<Vec<PanelRow>> = None;
    let mut pending = false;
    let mut read = Box::pin(panel_rows(connection));
    let mut reading = true;
    loop {
        let refresh = tokio::select! {
            biased;
            owner = std::future::poll_fn(|cx| owners.as_mut().poll_next(cx)) => {
                let Some(owner) = owner else { return Err(Gone.into()); };
                let args = owner.args()?;
                let name = args.name().as_str();
                if let Some(id) = panel_id_from_bus_name(name) {
                    if args.new_owner().is_some() {
                        ids.insert(id);
                    } else {
                        ids.remove(&id);
                    }
                } else if !ids.contains(name) && !ids.iter().any(|id| applet_host_name(id) == name) {
                    continue;
                }
                visible = None;
                pending = false;
                reading = false;
                true
            }
            change = std::future::poll_fn(|cx| changes.as_mut().poll_next(cx)) => {
                let change = change.ok_or(Gone)??;
                let header = change.header();
                visible.as_ref().map_or_else(
                    || ids.iter().any(|id| header.path().is_some_and(|path| path.as_str() == object_path(id))),
                    |rows| rows.iter().any(|row| header.sender().is_some_and(|sender| sender.as_str() == row.owner) && header.path().is_some_and(|path| path.as_str() == object_path(&row.app_id))),
                )
            }
            change = std::future::poll_fn(|cx| properties.as_mut().poll_next(cx)) => {
                let change = change.ok_or(Gone)??;
                visible.as_ref().is_none_or(|rows| rows.iter().any(|row| change.header().sender().is_some_and(|sender| sender.as_str() == row.owner)))
            }
            result = &mut read, if reading => {
                let rows = result?;
                if let render::Flow::Stop = print_panels(&rows, json, true)? {
                    return Ok(());
                }
                visible = Some(rows);
                reading = false;
                std::mem::take(&mut pending)
            }
        };
        if refresh {
            if reading {
                pending = true;
            } else {
                read = Box::pin(panel_rows(connection));
                reading = true;
            }
        }
    }
}

async fn panel_reload(connection: &Connection, app_id: &str) -> Result<()> {
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    let owner = within(dbus.get_name_owner(app_id.try_into()?)).await?;
    let pid = within(dbus.get_connection_unix_process_id(owner.as_str().try_into()?)).await?;
    let pid = i32::try_from(pid).map_err(|_| Refused("panel PID is out of range".into()))?;
    if pid <= 0 {
        return Err(Refused("invalid panel PID".into()).into());
    }
    if unsafe { libc::kill(pid, libc::SIGHUP) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/commands/panel.rs"]
pub(crate) mod tests;
