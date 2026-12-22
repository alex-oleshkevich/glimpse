pub mod applet_tools;
pub mod applets;
pub mod applets_author;
pub mod clipboard;
pub mod config;
pub mod dev;
pub mod doctor;
pub mod idle;
pub mod launcher;
pub mod notifications;
pub mod osd;
pub mod package_manager;
pub mod panel;
pub mod run;
pub mod session;
pub mod settings;
pub mod status;
pub mod sunset;
pub mod tree;
mod watch;
pub mod weather;

pub use applets::{applets_inspect, applets_list, applets_restart};
pub use applets_author::applets_new;
pub use clipboard::{
    clipboard_clear, clipboard_copy, clipboard_forget, clipboard_list, clipboard_pin,
};
pub use config::{config_path, config_show};
pub use doctor::doctor;
pub use idle::{idle_release, idle_status};
pub use launcher::launcher;
pub use notifications::{
    notifications_clear, notifications_dismiss, notifications_dnd, notifications_list,
};
pub use osd::{osd_hide, osd_show};
pub use panel::panel;
pub use run::applets_run;
pub use session::{session_action, session_declare, session_suspend};
pub use settings::{settings_mode, settings_resume, settings_status};
pub use status::status;
pub use sunset::{sunset_mode, sunset_pause, sunset_resume, sunset_status, sunset_temperature};
pub use tree::tree;
pub use weather::{weather_refresh, weather_status};

use anyhow::Result;
use serde::Serialize;
use zbus::Connection;
use zbus::proxy::CacheProperties;

use crate::render;

pub const ABSENT: &str = "-";

pub(super) async fn proxy<'a, P>(connection: &'a Connection) -> Result<P>
where
    P: From<zbus::Proxy<'a>> + zbus::proxy::Defaults,
{
    let name = P::DESTINATION
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("missing provider destination"))?;
    let dbus = within(zbus::fdo::DBusProxy::new(connection)).await?;
    let owner = within(async {
        match dbus.get_name_owner(name.clone()).await {
            Err(zbus::fdo::Error::NameHasNoOwner(_)) => {
                let service = zbus::names::WellKnownName::try_from(name.as_str())
                    .map_err(zbus::Error::from)?;
                dbus.start_service_by_name(service, 0).await?;
                dbus.get_name_owner(name.clone()).await
            }
            result => result,
        }
    })
    .await?;
    within(
        zbus::proxy::Builder::<P>::new(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build(),
    )
    .await
}

pub async fn within<T, E>(request: impl Future<Output = Result<T, E>>) -> Result<T>
where
    E: std::error::Error + Send + Sync + 'static,
{
    match tokio::time::timeout(crate::errors::DEADLINE, request).await {
        Ok(answered) => Ok(answered?),
        Err(_) => Err(crate::errors::TimedOut.into()),
    }
}

pub(super) async fn has_owner(connection: &Connection, name: &str) -> Result<bool> {
    let dbus = zbus::fdo::DBusProxy::new(connection).await?;
    within(dbus.name_has_owner(name.try_into()?)).await
}

pub(super) fn emit<T: Serialize>(value: &T) -> Result<()> {
    render::print(&serde_json::to_string_pretty(value)?)?;
    Ok(())
}

pub fn safe(text: &str) -> String {
    glimpse_utils::clean(text, REASON)
}

const REASON: usize = 240;

pub fn yes_no(value: bool) -> &'static str {
    match value {
        true => "yes",
        false => "no",
    }
}

pub fn reason_or_absent(reason: &str) -> String {
    match reason.is_empty() {
        true => ABSENT.to_owned(),
        false => reason.to_owned(),
    }
}
