use anyhow::{Context, Result};
use glimpse_dbus::launcher::LauncherProxy;
use zbus::Connection;

use super::{proxy, within};
use crate::cli::LauncherCommand;

pub async fn launcher(connection: &Connection, command: LauncherCommand) -> Result<()> {
    let launcher = proxy::<LauncherProxy>(connection).await?;
    let sent = match command {
        LauncherCommand::Toggle => within(launcher.toggle()).await,
        LauncherCommand::Show { query } => {
            within(launcher.show(query.as_deref().unwrap_or_default())).await
        }
        LauncherCommand::Hide => within(launcher.hide()).await,
    };
    sent.context("the launcher did not answer")
}
