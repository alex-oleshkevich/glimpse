use clap::Parser;
use glimpse_utils::{ConfigArg, LogArgs};
use shadow_rs::shadow;

shadow!(build);

#[derive(Debug, Parser)]
#[command(
    name = "glimpse-launcher",
    about = "The glimpse launcher: search apps and commands from one box.",
    version = build::VERSION
)]
pub struct Cli {
    #[command(flatten)]
    pub config: ConfigArg,

    #[command(flatten)]
    pub log: LogArgs,

    #[command(flatten)]
    pub color: colorchoice_clap::Color,
}

#[cfg(test)]
#[path = "../tests/unit/cli.rs"]
pub(crate) mod tests;
