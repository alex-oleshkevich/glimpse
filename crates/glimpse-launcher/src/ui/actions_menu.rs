use gettextrs::gettext;
use gtk4::{glib, prelude::*, subclass::prelude::*};

use crate::host::ActionSpec;

mod imp {
    use gtk4::{CompositeTemplate, TemplateChild, glib, prelude::*, subclass::prelude::*};
    use std::cell::RefCell;

    #[derive(Default, CompositeTemplate)]
    #[template(resource = "/me/aresa/GlimpseShell/launcher/actions_menu.ui")]
    pub struct ActionsMenu {
        #[template_child]
        pub list: TemplateChild<gtk4::ListBox>,
        pub shown: RefCell<Vec<(String, String, bool)>>,
        pub chosen: crate::ui::Callback<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ActionsMenu {
        const NAME: &'static str = "ActionsMenu";
        type Type = super::ActionsMenu;
        type ParentType = gtk4::Popover;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ActionsMenu {
        fn constructed(&self) {
            self.parent_constructed();
            let menu = self.obj().downgrade();
            self.list.connect_row_activated(move |_, row| {
                let Some(menu) = menu.upgrade() else {
                    return;
                };
                menu.popdown();
                if let Some(chosen) = menu.imp().chosen.get() {
                    chosen(row.widget_name().to_string());
                }
            });
            let list = self.list.get();
            self.obj().connect_show(move |_| {
                if let Some(row) = list.selected_row() {
                    row.grab_focus();
                }
            });
        }

        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for ActionsMenu {}
    impl PopoverImpl for ActionsMenu {}
}

glib::wrapper! {
    pub struct ActionsMenu(ObjectSubclass<imp::ActionsMenu>)
        @extends gtk4::Popover, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Native, gtk4::ShortcutManager;
}

impl Default for ActionsMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl ActionsMenu {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn connect_chosen(&self, f: impl Fn(String) + 'static) {
        if self.imp().chosen.set(Box::new(f)).is_err() {
            tracing::warn!("the actions menu already has a handler");
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.imp()
            .list
            .selected_row()
            .map(|row| row.widget_name().to_string())
    }

    pub fn set_actions(&self, actions: &[ActionSpec]) {
        let imp = self.imp();
        let wanted: Vec<(String, String, bool)> = actions
            .iter()
            .map(|action| (action.id.clone(), action.title.clone(), action.destructive))
            .collect();
        if *imp.shown.borrow() == wanted {
            return;
        }
        let keep = self.selected();
        let focused = imp.list.focus_child().is_some();
        imp.list.remove_all();
        for (index, action) in actions.iter().enumerate() {
            imp.list.append(&row(action, index));
        }
        imp.shown.replace(wanted);
        let at = keep
            .and_then(|id| actions.iter().position(|action| action.id == id))
            .unwrap_or(0);
        let selected = i32::try_from(at)
            .ok()
            .and_then(|at| imp.list.row_at_index(at));
        imp.list.select_row(selected.as_ref());
        if let (true, Some(row)) = (focused, selected) {
            row.grab_focus();
        }
    }
}

fn row(action: &ActionSpec, index: usize) -> gtk4::ListBoxRow {
    let builder = super::built("action_item");
    let row: gtk4::ListBoxRow = super::part(&builder, "item");
    super::part::<gtk4::Label>(&builder, "title").set_text(&action.title);
    let accel = match index {
        0 => Some(gettext("Enter")),
        1 if !action.destructive => Some(gettext("Shift+Enter")),
        _ => None,
    };
    if let Some(accel) = accel {
        let hint: gtk4::Label = super::part(&builder, "accel");
        hint.set_text(&accel);
        hint.set_visible(true);
    }
    row.set_widget_name(&action.id);
    if action.destructive {
        row.add_css_class("launcher-actions__destructive");
    }
    row
}
