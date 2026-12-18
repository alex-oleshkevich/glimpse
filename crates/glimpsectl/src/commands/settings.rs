use anyhow::{Context, Result};
use glimpse_dbus::settings::{Mode, Settings1Proxy, decode_geolocation, decode_mode, decode_solar};
use serde_json::json;
use zbus::Connection;

use super::{emit, proxy, reason_or_absent, safe, within};
use crate::{
    cli::DesktopMode,
    render::{Section, Table},
};

pub async fn settings_status(connection: &Connection, json_output: bool) -> Result<()> {
    let proxy = proxy::<Settings1Proxy>(connection).await?;
    let properties = within(glimpse_dbus::get_all(proxy.inner()))
        .await
        .context("cannot read the settings provider")?;
    let solar = decode_solar(&properties).map_err(anyhow::Error::msg)?;
    let location = decode_geolocation(&properties).map_err(anyhow::Error::msg)?;
    let mode = decode_mode(&properties).map_err(anyhow::Error::msg)?;
    let phase = solar.value;
    let coordinates = location.value;
    let status = mode.value;
    if json_output {
        return emit(&json!({
            "solar": { "available": solar.available, "status": phase, "reason": safe(&solar.reason) },
            "geolocation": { "available": location.available, "coordinates": coordinates, "reason": safe(&location.reason) },
            "mode": { "available": mode.available, "policy": status.policy,
                "requested": status.requested, "observed": status.observed, "temporary": status.temporary, "reason": safe(&mode.reason) }
        }));
    }
    Section::new("Settings")
        .with(
            Table::default()
                .with_row([
                    "location".into(),
                    coordinates.map_or_else(
                        || "unknown".into(),
                        |fix| format!("{}, {}", fix.latitude, fix.longitude),
                    ),
                ])
                .with_row([
                    "location reason".into(),
                    reason_or_absent(&safe(&location.reason)),
                ])
                .with_row([
                    "solar".into(),
                    phase.as_ref().map_or_else(
                        || "unknown".into(),
                        |solar| format!("{:?}", solar.phase).to_lowercase(),
                    ),
                ])
                .with_row([
                    "next change".into(),
                    phase
                        .and_then(|solar| solar.next_change)
                        .map_or_else(|| "-".into(), |time| time.to_rfc3339()),
                ])
                .with_row([
                    "solar reason".into(),
                    reason_or_absent(&safe(&solar.reason)),
                ])
                .with_row(["policy".into(), status.policy.as_str().into()])
                .with_row(["requested".into(), name(status.requested).into()])
                .with_row(["observed".into(), name(status.observed).into()])
                .with_row(["temporary".into(), name(status.temporary).into()])
                .with_row(["mode reason".into(), reason_or_absent(&safe(&mode.reason))])
                .render(),
        )
        .print()
}

pub async fn settings_mode(connection: &Connection, mode: DesktopMode) -> Result<()> {
    within(
        proxy::<Settings1Proxy>(connection)
            .await?
            .set_temporary_mode(Mode::from(mode).code()),
    )
    .await
    .context("cannot set temporary desktop mode")?;
    Ok(())
}

pub async fn settings_resume(connection: &Connection) -> Result<()> {
    within(proxy::<Settings1Proxy>(connection).await?.resume())
        .await
        .context("cannot resume desktop mode")?;
    Ok(())
}

pub async fn appearance_status(connection: &Connection, json: bool) -> Result<()> {
    crate::render::print(
        &appearance_snapshot(&proxy::<Settings1Proxy>(connection).await?, json, false).await?,
    )?;
    Ok(())
}

async fn appearance_snapshot(
    proxy: &Settings1Proxy<'_>,
    json: bool,
    compact: bool,
) -> Result<String> {
    let properties = within(glimpse_dbus::get_all(proxy.inner()))
        .await
        .context("cannot read desktop appearance")?;
    let mode = decode_mode(&properties).map_err(anyhow::Error::msg)?;
    let status = mode.value;
    if json {
        let value = json!({"available": mode.available, "policy": status.policy,
            "requested": status.requested, "observed": status.observed, "temporary": status.temporary,
            "reason": safe(&mode.reason)});
        return Ok(if compact {
            serde_json::to_string(&value)?
        } else {
            serde_json::to_string_pretty(&value)?
        });
    }
    Ok(Section::new("Appearance")
        .with(
            Table::default()
                .with_row(["policy".into(), status.policy.as_str().into()])
                .with_row(["requested".into(), name(status.requested).into()])
                .with_row(["observed".into(), name(status.observed).into()])
                .with_row(["temporary".into(), name(status.temporary).into()])
                .with_row(["reason".into(), reason_or_absent(&safe(&mode.reason))])
                .render(),
        )
        .render())
}

pub async fn appearance_watch(connection: &Connection, json: bool) -> Result<()> {
    super::watch::watch(
        connection,
        glimpse_dbus::settings::GLIMPSE_SETTINGS_BUS_NAME,
        glimpse_dbus::settings::GLIMPSE_SETTINGS_OBJECT_PATH,
        "me.aresa.Glimpse.Settings1",
        |owner| async move {
            let proxy = within(
                Settings1Proxy::builder(connection)
                    .destination(owner)?
                    .cache_properties(zbus::proxy::CacheProperties::No)
                    .build(),
            )
            .await?;
            appearance_snapshot(&proxy, json, true).await
        },
    )
    .await
}

pub async fn geolocation_status(connection: &Connection, json_output: bool) -> Result<()> {
    let proxy = proxy::<Settings1Proxy>(connection).await?;
    let properties = within(glimpse_dbus::get_all(proxy.inner()))
        .await
        .context("cannot read geolocation")?;
    let solar = decode_solar(&properties).map_err(anyhow::Error::msg)?;
    let location = decode_geolocation(&properties).map_err(anyhow::Error::msg)?;
    let phase = solar.value;
    let coordinates = location.value;
    if json_output {
        return emit(&json!({
            "geolocation": {"available": location.available, "coordinates": coordinates, "reason": safe(&location.reason)},
            "solar": {"available": solar.available, "status": phase, "reason": safe(&solar.reason)}
        }));
    }
    Section::new("Geolocation")
        .with(
            Table::default()
                .with_row([
                    "location".into(),
                    coordinates.map_or_else(
                        || "unknown".into(),
                        |fix| format!("{}, {}", fix.latitude, fix.longitude),
                    ),
                ])
                .with_row([
                    "location reason".into(),
                    reason_or_absent(&safe(&location.reason)),
                ])
                .with_row([
                    "solar".into(),
                    phase.as_ref().map_or_else(
                        || "unknown".into(),
                        |value| format!("{:?}", value.phase).to_lowercase(),
                    ),
                ])
                .with_row([
                    "next change".into(),
                    phase
                        .and_then(|value| value.next_change)
                        .map_or_else(|| "-".into(), |time| time.to_rfc3339()),
                ])
                .with_row([
                    "solar reason".into(),
                    reason_or_absent(&safe(&solar.reason)),
                ])
                .render(),
        )
        .print()
}

fn name(mode: Option<Mode>) -> &'static str {
    match mode {
        None => "-",
        Some(Mode::Light) => "light",
        Some(Mode::Dark) => "dark",
    }
}
