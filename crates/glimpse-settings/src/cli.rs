use clap::{Args, Parser, ValueEnum};
use glimpse_utils::{ConfigArg, LogArgs};

use crate::pages::Page;

#[derive(Debug, Parser)]
#[command(
    name = "glimpse-settings",
    version,
    about = "Settings for the glimpse desktop."
)]
pub struct Cli {
    /// Page to open.
    #[arg(value_enum)]
    pub page: Option<Page>,

    #[command(flatten)]
    pub config: ConfigArg,

    #[command(flatten)]
    pub sample: Sample,

    #[command(flatten)]
    pub log: LogArgs,
}

#[derive(Debug, Clone, Copy, Args)]
pub struct Sample {
    /// Show every planned page with sample data; nothing is saved.
    #[arg(long = "sample")]
    pub on: bool,

    /// Compositor whose features the sample data shows.
    #[arg(long, value_enum, default_value_t, requires = "on")]
    pub compositor: Compositor,

    /// How many Wi-Fi and Bluetooth adapters the sample data has.
    #[arg(long, default_value_t = 1, requires = "on", value_parser = clap::value_parser!(u8).range(1..=2))]
    pub adapters: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Compositor {
    #[default]
    Niri,
    Hyprland,
}
