mod dialog_row;
mod picker;
mod settings_dialog;

use gtk4::glib::prelude::StaticTypeExt;

pub use dialog_row::DialogRow;
pub use picker::Picker;
pub use settings_dialog::SettingsDialog;

macro_rules! preset {
    (
        $module:ident $name:ident: $parent:ty = $template:literal
        extends [$($class:ty),*] implements [$($interface:ty),*] { $($code:item)* }
    ) => {
        mod $module {
            use adw::subclass::prelude::*;
            use gtk4::glib;

            #[derive(Default, gtk4::CompositeTemplate)]
            #[template(resource = $template)]
            pub struct Imp;

            #[glib::object_subclass]
            impl ObjectSubclass for Imp {
                const NAME: &'static str = stringify!($name);
                type Type = super::$name;
                type ParentType = $parent;

                fn class_init(klass: &mut Self::Class) {
                    klass.bind_template();
                }

                fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
                    obj.init_template();
                }
            }

            impl ObjectImpl for Imp {}
            $($code)*
        }

        gtk4::glib::wrapper! {
            pub struct $name(ObjectSubclass<$module::Imp>)
                @extends $parent, $($class,)* gtk4::Widget,
                @implements $($interface,)* gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
        }
    };
}

preset!(property_row PropertyRow: adw::ActionRow = "/me/aresa/Glimpse/SettingsApp/property_row.ui"
    extends [adw::PreferencesRow, gtk4::ListBoxRow] implements [gtk4::Actionable] {
    impl WidgetImpl for Imp {}
    impl ListBoxRowImpl for Imp {}
    impl PreferencesRowImpl for Imp {}
    impl ActionRowImpl for Imp {}
});

preset!(slider Slider: gtk4::Scale = "/me/aresa/Glimpse/SettingsApp/slider.ui"
    extends [gtk4::Range] implements [gtk4::AccessibleRange, gtk4::Orientable] {
    use adw::prelude::*;

    impl WidgetImpl for Imp {
        fn root(&self) {
            self.parent_root();
            let slider = self.obj();
            let row = slider.ancestor(adw::PreferencesRow::static_type());
            if let Some(row) = row.and_downcast::<adw::PreferencesRow>() {
                slider.update_property(&[gtk4::accessible::Property::Label(&row.title())]);
            }
        }
    }

    impl RangeImpl for Imp {}
    impl ScaleImpl for Imp {}
});

preset!(flat_button FlatButton: gtk4::Button = "/me/aresa/Glimpse/SettingsApp/flat_button.ui"
    extends [] implements [gtk4::Actionable] {
    impl WidgetImpl for Imp {}
    impl ButtonImpl for Imp {}
});

preset!(edge_button EdgeButton: gtk4::ToggleButton = "/me/aresa/Glimpse/SettingsApp/edge_button.ui"
    extends [gtk4::Button] implements [gtk4::Actionable] {
    impl WidgetImpl for Imp {}
    impl ButtonImpl for Imp {}
    impl ToggleButtonImpl for Imp {}
});

pub fn register() {
    SettingsDialog::ensure_type();
    DialogRow::ensure_type();
    PropertyRow::ensure_type();
    Slider::ensure_type();
    FlatButton::ensure_type();
    EdgeButton::ensure_type();
}
