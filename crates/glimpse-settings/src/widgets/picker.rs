use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;

use super::SettingsDialog;
use crate::ui::ui;

ui!(Picker: SettingsDialog = "picker" {
    search: gtk4::SearchEntry,
    results: adw::PreferencesGroup,
});

impl Picker {
    pub fn new(title: &str, placeholder: &str) -> Self {
        let picker = <Self as relm4::WidgetTemplate>::init(());
        picker.set_title(title);
        picker.search.set_placeholder_text(Some(placeholder));
        picker
    }

    pub fn open(&self, parent: &impl IsA<gtk4::Widget>) {
        self.search.set_text("");
        self.present(Some(parent));
        self.search.grab_focus();
    }

    pub fn pick(
        &self,
        parent: &impl IsA<gtk4::Widget>,
        names: Vec<(String, String)>,
        picked: impl Fn(usize) + 'static,
    ) {
        let picked = Rc::new(picked);
        let mut rows = Vec::new();
        for (at, (title, subtitle)) in names.into_iter().enumerate() {
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&title)
                .subtitle(&subtitle)
                .activatable(true)
                .build();
            row.add_suffix(&gtk4::Image::from_icon_name("list-add-symbolic"));
            let (picked, dialog) = (Rc::clone(&picked), self.downgrade());
            row.connect_activated(move |_| {
                picked(at);
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
            });
            self.results.add(&row);
            rows.push((
                row.downgrade(),
                format!("{title} {subtitle}").to_lowercase(),
            ));
        }
        let nothing = adw::ActionRow::builder()
            .title(gettext("No Results"))
            .sensitive(false)
            .visible(false)
            .build();
        self.results.add(&nothing);
        let nothing = nothing.downgrade();
        self.search.connect_search_changed(move |search| {
            let wanted = search.text().to_lowercase();
            let mut any = false;
            for (row, text) in &rows {
                let shown = text.contains(wanted.trim());
                any |= shown;
                if let Some(row) = row.upgrade() {
                    row.set_visible(shown);
                }
            }
            if let Some(nothing) = nothing.upgrade() {
                nothing.set_visible(!any);
            }
        });
        self.open(parent);
    }
}
