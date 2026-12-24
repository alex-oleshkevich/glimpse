use adw::prelude::*;
use gtk4::{self as gtk, gio};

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

pub fn load(file: &str) -> (gtk::Builder, Vec<adw::Dialog>) {
    crate::widgets::register();
    let path = format!("{RESOURCES}/{file}.ui");
    let source = gio::resources_lookup_data(&path, gio::ResourceLookupFlags::NONE);
    let source = source.unwrap_or_else(|error| panic!("{file}.blp: {error}"));
    let source = String::from_utf8_lossy(&source);
    let builder = gtk::Builder::from_string(&source);
    let mut dialogs: Vec<adw::Dialog> = builder
        .objects()
        .into_iter()
        .filter_map(|object| object.downcast().ok())
        .collect();
    dialogs.sort_by_key(|dialog| source.find(&format!(r#"id="{}""#, dialog.buildable_id()?)));
    for dialog in &dialogs {
        if let Some(child) = dialog.child() {
            let toasts = adw::ToastOverlay::new();
            dialog.set_child(Some(&toasts));
            toasts.set_child(Some(&child));
        }
    }
    (builder, dialogs)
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
                let (builder, dialogs) = $crate::ui::load($file);
                Self {
                    dialogs,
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
