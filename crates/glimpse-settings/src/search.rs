use adw::prelude::*;

use crate::pages::{Loaded, Page};

#[derive(Debug, Clone)]
pub struct Target {
    pub title: String,
    pub page: Page,
    pub dialog: Option<String>,
    pub row: gtk4::glib::WeakRef<gtk4::Widget>,
}

pub fn descend(widget: &gtk4::Widget, visit: &mut impl FnMut(&gtk4::Widget) -> bool) {
    if !visit(widget) {
        return;
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        descend(&next, visit);
        child = next.next_sibling();
    }
}

pub fn reveal(widget: &gtk4::Widget) {
    let mut child = widget.clone();
    while let Some(parent) = child.parent() {
        if let Some(stack) = parent.downcast_ref::<gtk4::Stack>() {
            stack.set_visible_child(&child);
        }
        child = parent;
    }
}

pub fn index(page: Page, loaded: &Loaded) -> Vec<Target> {
    let mut targets = Vec::new();
    rows(page, loaded.view.upcast_ref(), None, &mut targets);
    let dialogs = loaded.dialogs.iter();
    for dialog in dialogs.filter(|dialog| !dialog.has_css_class("item")) {
        let name = dialog.buildable_id().map(Into::into);
        if let Some(content) = dialog.child() {
            rows(page, &content, name, &mut targets);
        }
    }
    targets
}

fn rows(page: Page, root: &gtk4::Widget, dialog: Option<String>, targets: &mut Vec<Target>) {
    descend(root, &mut |widget| {
        if !widget.get_visible() {
            return false;
        }
        if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>()
            && !row.title().is_empty()
            && !row.has_css_class("item")
        {
            targets.push(Target {
                title: row.title().into(),
                page,
                dialog: dialog.clone(),
                row: widget.downgrade(),
            });
        }
        true
    });
}
