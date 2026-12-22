use gtk4::glib;

fn main() -> glib::ExitCode {
    glimpse_widgets::preview::run(ensure_types)
}

fn ensure_types() {
    if let Err(error) = glimpse_launcher::register_resources() {
        eprintln!("preview: cannot register the launcher resources: {error}");
    }
    glimpse_launcher::ensure_types();
}
