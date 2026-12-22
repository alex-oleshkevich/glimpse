use clap::CommandFactory;

use super::Cli;

#[test]
fn the_argument_surface_is_valid() {
    Cli::command().debug_assert();
}
