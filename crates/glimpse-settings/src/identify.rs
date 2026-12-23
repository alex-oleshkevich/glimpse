use std::time::Duration;

use adw::prelude::*;
use gtk4::{cairo, gdk, glib};
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};

const SHOWN: Duration = Duration::from_secs(3);

pub fn show(numbers: &[(String, usize)]) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    if !gtk4_layer_shell::is_supported() {
        return;
    }
    let monitors = display.monitors();
    for monitor in
        (0..monitors.n_items()).filter_map(|at| monitors.item(at).and_downcast::<gdk::Monitor>())
    {
        let connector = monitor.connector();
        let number = numbers
            .iter()
            .find(|(name, _)| connector.as_deref() == Some(name.as_str()));
        let Some((_, number)) = number else { continue };
        let window = gtk4::Window::builder()
            .css_classes(["identify"])
            .child(&gtk4::Label::new(Some(&number.to_string())))
            .build();
        window.init_layer_shell();
        window.set_namespace(Some("glimpse-identify"));
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_monitor(Some(&monitor));
        window.connect_realize(|window| {
            if let Some(surface) = window.surface() {
                surface.set_input_region(Some(&cairo::Region::create()));
            }
        });
        window.present();
        glib::timeout_add_local_once(SHOWN, move || window.destroy());
    }
}
