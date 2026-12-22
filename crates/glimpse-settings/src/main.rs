mod app;
mod arrangement;
mod changes;
mod cli;
mod errors;
mod ip;
mod item;
mod pages;
mod search;
mod ui;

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
    gio::resources_register_include!("glimpse-settings.gresource")
        .context("cannot load the interface")?;

    let app = adw::Application::builder()
        .application_id(std::env::var("GLIMPSE_SETTINGS_APP_ID").unwrap_or(APP_ID.into()))
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|_| ui::load_styles());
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
        .with_args(std::env::args().collect())
        .run::<App>(cli.sample);
    Ok(())
}
