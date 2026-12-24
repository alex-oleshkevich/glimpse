use std::time::Duration;

use futures_util::StreamExt;
use glimpse_dbus::systemd1::Systemd1ManagerProxy;
use zbus::{MatchRule, MessageStream, message::Type};

use crate::live;

const PATTERN: &str = "glimpse-*.service";
const SETTLE: Duration = Duration::from_millis(200);
const DEADLINE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitState {
    Running,
    Restarting,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub name: String,
    pub state: UnitState,
}

fn state(active: &str) -> UnitState {
    match active {
        "active" => UnitState::Running,
        "activating" | "reloading" | "deactivating" => UnitState::Restarting,
        "failed" => UnitState::Failed,
        _ => UnitState::Stopped,
    }
}

async fn list(manager: &Systemd1ManagerProxy<'_>) -> zbus::Result<Vec<Unit>> {
    let units = manager.list_units_by_patterns(&[], &[PATTERN]).await?;
    Ok(units
        .into_iter()
        .map(|unit| Unit {
            state: state(&unit.3),
            name: unit.0,
        })
        .collect())
}

pub async fn follow(
    connection: zbus::Connection,
    changed: impl Fn(Vec<Unit>) -> bool,
) -> zbus::Result<()> {
    let manager = Systemd1ManagerProxy::new(&connection).await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.systemd1")?
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path_namespace("/org/freedesktop/systemd1/unit")?
        .arg(0, "org.freedesktop.systemd1.Unit")?
        .build();
    let mut signals = glimpse_dbus::wake(
        MessageStream::for_match_rule(rule, &connection, None)
            .await?
            .filter_map(|signal| async move {
                let signal = signal.ok()?;
                let header = signal.header();
                header.path()?.contains("/glimpse_2d").then_some(())
            }),
    );
    manager.subscribe().await?;
    while changed(list(&manager).await?) && signals.next().await.is_some() {
        tokio::time::sleep(SETTLE).await;
    }
    Ok(())
}

pub async fn restart(name: &str, changed: impl Fn(Vec<Unit>) -> bool) -> anyhow::Result<()> {
    let connection = live::session().await?;
    let manager = Systemd1ManagerProxy::new(&connection).await?;
    let _ = manager.reset_failed_unit(name).await;
    let restarted = tokio::time::timeout(DEADLINE, manager.restart_unit(name, "replace")).await;
    changed(list(&manager).await?);
    restarted??;
    Ok(())
}
