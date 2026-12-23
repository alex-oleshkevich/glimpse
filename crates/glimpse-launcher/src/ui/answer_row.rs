use gtk4::{accessible, glib, prelude::*, subclass::prelude::*};

mod imp {
    use gtk4::{CompositeTemplate, TemplateChild, glib, prelude::*, subclass::prelude::*};

    #[derive(Debug, Default, CompositeTemplate)]
    #[template(resource = "/me/aresa/GlimpseShell/launcher/answer_row.ui")]
    pub struct AnswerRow {
        #[template_child]
        pub value: TemplateChild<gtk4::Label>,
        #[template_child]
        pub expression: TemplateChild<gtk4::Label>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AnswerRow {
        const NAME: &'static str = "AnswerRow";
        type Type = super::AnswerRow;
        type ParentType = gtk4::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_css_name("listrow");
            klass.set_accessible_role(gtk4::AccessibleRole::ListItem);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for AnswerRow {
        fn dispose(&self) {
            self.dispose_template();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for AnswerRow {}
}

glib::wrapper! {
    pub struct AnswerRow(ObjectSubclass<imp::AnswerRow>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for AnswerRow {
    fn default() -> Self {
        Self::new()
    }
}

impl AnswerRow {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_value(&self, value: &str) {
        let label = &self.imp().value;
        if label.text() == value {
            return;
        }
        label.set_text(value);
        self.sync_accessible();
        if self.is_mapped() {
            let spoken = format!("{value}, {}", self.imp().expression.text());
            self.announce(&spoken, gtk4::AccessibleAnnouncementPriority::Medium);
        }
    }

    pub fn set_expression(&self, expression: &str) {
        let label = &self.imp().expression;
        if label.text() == expression {
            return;
        }
        label.set_text(expression);
        self.sync_accessible();
    }

    fn sync_accessible(&self) {
        self.update_property(&[
            accessible::Property::Label(&self.imp().value.text()),
            accessible::Property::Description(&self.imp().expression.text()),
        ]);
    }
}
