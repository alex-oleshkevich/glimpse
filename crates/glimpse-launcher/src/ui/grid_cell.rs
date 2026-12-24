use gtk4::{accessible, glib, prelude::*, subclass::prelude::*};

mod imp {
    use gtk4::{CompositeTemplate, TemplateChild, glib, prelude::*, subclass::prelude::*};

    #[derive(Debug, Default, CompositeTemplate)]
    #[template(resource = "/me/aresa/GlimpseShell/launcher/grid_cell.ui")]
    pub struct GridCell {
        #[template_child]
        pub icon: TemplateChild<gtk4::Image>,
        #[template_child]
        pub glyph: TemplateChild<gtk4::Label>,
        pub position: std::cell::Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridCell {
        const NAME: &'static str = "GridCell";
        type Type = super::GridCell;
        type ParentType = gtk4::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_accessible_role(gtk4::AccessibleRole::GridCell);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GridCell {
        fn dispose(&self) {
            self.dispose_template();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for GridCell {}
}

glib::wrapper! {
    pub struct GridCell(ObjectSubclass<imp::GridCell>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for GridCell {
    fn default() -> Self {
        Self::new()
    }
}

impl GridCell {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_face(&self, icon: Option<&str>, glyph: &str) {
        let (image, label) = (&self.imp().icon, &self.imp().glyph);
        if image.icon_name().as_deref() != icon {
            image.set_icon_name(icon);
        }
        if label.text() != glyph {
            label.set_text(glyph);
        }
        image.set_visible(icon.is_some());
        label.set_visible(icon.is_none());
    }

    pub fn position(&self) -> u32 {
        self.imp().position.get()
    }

    pub fn set_position(&self, position: u32) {
        self.imp().position.set(position);
    }

    pub fn set_label(&self, label: &str) {
        self.update_property(&[accessible::Property::Label(label)]);
    }
}
