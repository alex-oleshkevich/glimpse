use adw::prelude::*;
use gtk4 as gtk;

pub const RESOURCES: &str = "/me/aresa/Glimpse/SettingsApp";

pub fn object<T: IsA<gtk::glib::Object>>(builder: &gtk::Builder, file: &str, id: &str) -> T {
    builder
        .object(id)
        .unwrap_or_else(|| panic!("{file}.blp has no {} named {id}", T::static_type()))
}

pub fn load_styles() {
    let styles = gtk4::CssProvider::new();
    styles.load_from_resource(&format!("{RESOURCES}/style.css"));
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &styles,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub trait Dialogs {
    fn dialogs(&self) -> &[adw::Dialog];
}

pub fn dialogs(builder: &gtk::Builder) -> Vec<adw::Dialog> {
    let dialogs: Vec<adw::Dialog> = builder
        .objects()
        .into_iter()
        .filter_map(|object| object.downcast().ok())
        .collect();
    for dialog in &dialogs {
        if let Some(child) = dialog.child() {
            let toasts = adw::ToastOverlay::new();
            dialog.set_child(Some(&toasts));
            toasts.set_child(Some(&child));
        }
    }
    dialogs
}

macro_rules! ui {
    ($name:ident: $root:ty = $file:literal { $($field:ident: $kind:ty),* $(,)? }) => {
        #[derive(Debug, Clone)]
        pub struct $name {
            root: $root,
            dialogs: Vec<adw::Dialog>,
            $(pub $field: $kind,)*
        }

        impl relm4::WidgetTemplate for $name {
            type Root = $root;
            type Init = ();

            fn init((): ()) -> Self {
                let builder = gtk4::Builder::from_resource(&format!(
                    "{}/{}.ui",
                    $crate::ui::RESOURCES,
                    $file
                ));
                Self {
                    dialogs: $crate::ui::dialogs(&builder),
                    root: $crate::ui::object(&builder, $file, "root"),
                    $($field: $crate::ui::object(&builder, $file, stringify!($field)),)*
                }
            }
        }

        impl $crate::ui::Dialogs for $name {
            fn dialogs(&self) -> &[adw::Dialog] {
                &self.dialogs
            }
        }

        impl std::ops::Deref for $name {
            type Target = $root;

            fn deref(&self) -> &$root {
                &self.root
            }
        }

        impl AsRef<$root> for $name {
            fn as_ref(&self) -> &$root {
                &self.root
            }
        }
    };
}

pub(crate) use ui;
