pub mod app;
pub mod builtin;
pub mod bus;
pub mod host;
pub mod keys;
pub mod remote;
pub mod ui;

use gtk4::{gio, glib, prelude::*};

pub fn register_resources() -> Result<(), glib::Error> {
    glimpse_widgets::register_resources()?;
    gio::resources_register_include!("glimpse-launcher.gresource")
}

pub fn ensure_types() {
    glimpse_widgets::Placeholder::ensure_type();
    ui::AnswerRow::ensure_type();
    ui::GridCell::ensure_type();
    ui::ListPage::ensure_type();
    ui::GridPage::ensure_type();
    ui::ActionsMenu::ensure_type();
}
