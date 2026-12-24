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
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Compositor {
    #[default]
    Niri,
    Hyprland,
}
