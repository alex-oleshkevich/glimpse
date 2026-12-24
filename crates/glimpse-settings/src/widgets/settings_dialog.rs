use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk4::glib;

mod imp {
    use std::sync::OnceLock;

    use glib::subclass::Signal;
    use gtk4::{CompositeTemplate, TemplateChild};

    use super::*;

    #[derive(Debug, Default, CompositeTemplate, glib::Properties)]
    #[template(resource = "/me/aresa/Glimpse/SettingsApp/settings_dialog.ui")]
    #[properties(wrapper_type = super::SettingsDialog)]
    pub struct SettingsDialog {
        #[template_child]
        header: TemplateChild<adw::HeaderBar>,
        #[template_child]
        cancel: TemplateChild<gtk4::Button>,
        #[template_child]
        #[property(name = "accept-label", type = String, set = Self::set_accept_label)]
        pub accept: TemplateChild<gtk4::Button>,
        #[template_child]
        page: TemplateChild<adw::PreferencesPage>,
    }

    #[gtk4::template_callbacks]
    impl SettingsDialog {
        fn set_accept_label(&self, label: &str) {
            self.accept.set_label(label);
            self.cancel.set_visible(true);
            self.obj().set_default_widget(Some(&*self.accept));
        }

        #[template_callback]
        fn cancel(&self) {
            self.obj().close();
        }

        #[template_callback]
        fn accept(&self) {
            self.obj().emit_by_name::<()>("accepted", &[]);
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SettingsDialog {
        const NAME: &'static str = "SettingsDialog";
        type Type = super::SettingsDialog;
        type ParentType = adw::Dialog;
        type Interfaces = (gtk4::Buildable,);

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for SettingsDialog {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<[Signal; 1]> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                let accepted = Signal::builder("accepted").run_last();
                let accepted = accepted.class_handler(|values| {
                    values[0].get::<adw::Dialog>().ok()?.close();
                    None
                });
                [accepted.build()]
            })
        }
    }

    impl WidgetImpl for SettingsDialog {}
    impl AdwDialogImpl for SettingsDialog {}

    impl BuildableImpl for SettingsDialog {
        fn add_child(&self, builder: &gtk4::Builder, child: &glib::Object, kind: Option<&str>) {
            if let Some(group) = child.downcast_ref::<adw::PreferencesGroup>() {
                self.page.add(group);
            } else if let (Some(button), Some("end")) = (child.downcast_ref::<gtk4::Button>(), kind)
            {
                self.header.pack_end(button);
            } else {
                self.parent_add_child(builder, child, kind);
            }
        }
    }
}

glib::wrapper! {
    pub struct SettingsDialog(ObjectSubclass<imp::SettingsDialog>)
        @extends adw::Dialog, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::ShortcutManager;
}

impl SettingsDialog {
    pub fn accept_button(&self) -> gtk4::Button {
        self.imp().accept.get()
    }

    pub fn connect_accepted(&self, accepted: impl Fn(&Self) + 'static) {
        self.connect_closure(
            "accepted",
            false,
            glib::closure_local!(move |dialog: Self| accepted(&dialog)),
        );
    }
}
