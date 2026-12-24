use adw::subclass::prelude::*;
use gtk4::glib;

mod imp {
    use std::marker::PhantomData;

    use gtk4::prelude::*;
    use gtk4::{CompositeTemplate, TemplateChild};

    use super::*;

    #[derive(Debug, Default, CompositeTemplate, glib::Properties)]
    #[template(resource = "/me/aresa/Glimpse/SettingsApp/dialog_row.ui")]
    #[properties(wrapper_type = super::DialogRow)]
    pub struct DialogRow {
        #[template_child]
        #[property(type = String, get = Self::value, set = Self::set_value)]
        value: TemplateChild<gtk4::Label>,
        #[property(type = String, set = Self::set_dialog)]
        dialog: PhantomData<String>,
    }

    impl DialogRow {
        fn value(&self) -> String {
            self.value.label().into()
        }

        fn set_value(&self, value: &str) {
            self.value.set_label(value);
            self.value.set_visible(!value.is_empty());
        }

        fn set_dialog(&self, id: &str) {
            let action = format!("dialog.open::{id}");
            self.obj().set_detailed_action_name(&action);
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DialogRow {
        const NAME: &'static str = "DialogRow";
        type Type = super::DialogRow;
        type ParentType = adw::ActionRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for DialogRow {}
    impl WidgetImpl for DialogRow {}
    impl ListBoxRowImpl for DialogRow {}
    impl PreferencesRowImpl for DialogRow {}
    impl ActionRowImpl for DialogRow {}
}

glib::wrapper! {
    pub struct DialogRow(ObjectSubclass<imp::DialogRow>)
        @extends adw::ActionRow, adw::PreferencesRow, gtk4::ListBoxRow, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Actionable, gtk4::Buildable, gtk4::ConstraintTarget;
}
