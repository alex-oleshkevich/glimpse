mod app;
mod arrangement;
mod autostart;
mod bind;
mod cli;
mod compositor;
mod errors;
mod identify;
mod ip;
mod item;
mod live;
mod pages;
mod qr;
mod rfkill;
mod rows;
mod search;
mod store;
mod themes;
mod ui;
mod units;
mod widgets;
mod xkb;

use std::process::ExitCode;

use adw::prelude::*;
use anyhow::{Context as _, Result};
use clap::Parser;
use glimpse_utils::{init_app_tracing, init_translations};
use gtk4::gio;
use relm4::{MessageBroker, RelmApp};

use crate::app::{App, Input};
use crate::cli::Cli;

const APP_ID: &str = "me.aresa.Glimpse.SettingsApp";

static BROKER: MessageBroker<Input> = MessageBroker::new();

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => errors::Exit::Ok.into(),
        Err(error) => {
            tracing::error!("{error:#}");
            errors::exit(&error).into()
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    init_app_tracing(&cli.log.log, cli.log.log_format);
    init_translations();
    let separate = cli.sample.on || cli.config.config_dir.is_some();
    glimpse_config::init(cli.config.config_dir);
    gio::resources_register_include!("glimpse-settings.gresource")
        .context("cannot load the interface")?;

    let id = std::env::var("GLIMPSE_SETTINGS_APP_ID").unwrap_or(APP_ID.into());
    let args: Vec<String> = std::env::args().collect();
    let mut flags = gio::ApplicationFlags::HANDLES_COMMAND_LINE;
    if separate {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    } else {
        let running = gio::Application::new(Some(&id), flags | gio::ApplicationFlags::IS_LAUNCHER);
        if running.register(gio::Cancellable::NONE).is_ok() {
            running.run_with_args(&args);
            return Ok(());
        }
    }

    let app = adw::Application::builder()
        .application_id(id)
        .flags(flags)
        .build();
    app.connect_startup(|_| {
        ui::load_styles();
        if let Some(settings) = gtk4::Settings::default() {
            settings.set_gtk_icon_theme_name(Some("Adwaita"));
        }
    });
    app.connect_command_line(|app, line| {
        if let Ok(cli) = Cli::try_parse_from(line.arguments())
            && let Some(page) = cli.page
        {
            BROKER.send(Input::Open(page, None));
        }
        app.activate();
        gtk4::glib::ExitCode::SUCCESS
    });

    RelmApp::from_app(app)
        .with_broker(&BROKER)
        .with_args(args)
        .run::<App>(cli.sample);
    Ok(())
}
