mod cli;
mod errors;

use std::process::ExitCode;

use anyhow::{Context as _, Result, anyhow};
use clap::Parser;
use cli::Cli;
use errors::{AlreadyRunning, NoLayerShell};
use glimpse_config::{Documents, PANEL_STYLESHEET};
use glimpse_dbus::launcher::{LAUNCHER_BUS_NAME, LAUNCHER_PATH};
use glimpse_dbus::{Buses, DEADLINE};
use glimpse_launcher::remote::Remotes;
use glimpse_launcher::{app, bus};
use glimpse_utils::{init_app_tracing, init_translations};
use gtk4::prelude::ApplicationExt;
use relm4::{RELM_THREADS, RelmApp};
use tokio::signal::unix::{SignalKind, signal};

fn main() -> ExitCode {
    let cli = Cli::parse();
    cli.color.write_global();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            errors::exit_code(&error)
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    init_app_tracing(&cli.log.log, cli.log.log_format);
    glimpse_config::init(cli.config.config_dir.clone());
    daemon()
}

fn daemon() -> Result<()> {
    let (config, failure) = glimpse_config::load_or_default(Documents::Config);
    if let Some(error) = &failure {
        tracing::warn!("{error}");
    }
    init_translations();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("launcher-runtime")
        .enable_all()
        .build()?;
    let _entered = runtime.enter();
    let (input, inbox) = relm4::channel();
    let (remotes, requests) = Remotes::new();
    let (session, buses) = runtime.block_on(connect(input, remotes.clone()))?;
    runtime.block_on(watch_shutdown())?;

    let theme =
        glimpse_config::load_theme(&config.appearance.theme, PANEL_STYLESHEET).unwrap_or_default();
    gtk4::init().context("cannot initialize GTK")?;
    if !gtk4_layer_shell::is_supported() {
        return Err(NoLayerShell.into());
    }
    glimpse_launcher::register_resources()?;
    glimpse_launcher::ensure_types();
    if RELM_THREADS.set(4).is_err() {
        tracing::warn!("RELM_THREADS already initialized");
    }

    let app = RelmApp::new("me.aresa.GlimpseLauncher").visible_on_activate(false);
    #[cfg(all(debug_assertions, feature = "gtk-mcp"))]
    gtk_mcp_agent::attach(&relm4::main_application());
    app.with_args(Vec::new()).run::<app::App>(app::Init {
        config,
        failure: failure.map(|error| error.to_string()),
        theme,
        session,
        buses,
        inbox,
        remotes: remotes.clone(),
        requests,
        version: cli::build::PKG_VERSION,
    });
    let stopped = tokio::time::timeout(DEADLINE, remotes.stop());
    if runtime.block_on(stopped).is_err() {
        tracing::warn!("the launcher plugins did not stop in time");
    }
    Ok(())
}

async fn connect(
    input: relm4::Sender<app::Input>,
    remotes: Remotes,
) -> Result<(zbus::Connection, Buses)> {
    let buses = Buses::connect().await;
    let session = buses
        .session_bus()
        .map_err(|reason| anyhow!("{reason}"))
        .context("connect to the session bus")?
        .clone();
    session
        .object_server()
        .at(LAUNCHER_PATH, bus::Server::new(input, remotes))
        .await
        .context("export the launcher interface")?;
    if let Err(error) = glimpse_dbus::own_name(&session, LAUNCHER_BUS_NAME).await {
        tracing::debug!("{error:#}");
        return Err(AlreadyRunning.into());
    }
    Ok((session, buses))
}

async fn watch_shutdown() -> Result<()> {
    let mut terminate = signal(SignalKind::terminate()).context("watch SIGTERM")?;
    let mut interrupt = signal(SignalKind::interrupt()).context("watch SIGINT")?;
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => tracing::info!(signal = "SIGTERM", "shutdown requested"),
            _ = interrupt.recv() => tracing::info!(signal = "SIGINT", "shutdown requested"),
        }
        gtk4::glib::idle_add_once(|| relm4::main_application().quit());
    });
    Ok(())
}
