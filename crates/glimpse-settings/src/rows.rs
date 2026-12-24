use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_compositors::model::Setting;

use crate::bind::Bindings;
use crate::pages::{Lists, Restore};

impl Bindings {
    pub fn setting(
        &self,
        row: &impl IsA<gtk4::Widget>,
        title: &str,
        name: &'static str,
        show: impl Fn(&Setting) + 'static,
    ) {
        self.keep_setting(title, name);
        let row = row.clone();
        self.compositor().connect_changed(move |compositor| {
            row.set_sensitive(compositor.ready() && !compositor.fixed(name));
            if let Some(value) = compositor.value(name) {
                show(&value);
            }
        });
    }

    pub fn keep_setting(&self, title: &str, name: &'static str) {
        let title = match name.starts_with("touchpad.") {
            true => gettext("Touchpad: {setting}").replace("{setting}", title),
            false => title.to_owned(),
        };
        let (now, held, back) = (
            Rc::clone(self.compositor()),
            Rc::clone(self.compositor()),
            Rc::clone(self.compositor()),
        );
        self.keep(Lists {
            title,
            changed: Box::new(move || now.changed(name)),
            reset: Rc::new(move || back.set(name, None)),
            current: Box::new(move || {
                let (compositor, value) = (Rc::clone(&held), held.value(name));
                Rc::new(move || compositor.set(name, value.clone())) as Restore
            }),
        });
    }

    pub fn setting_switch(&self, row: &adw::SwitchRow, name: &'static str) {
        let shown = row.clone();
        self.setting(row, &row.title(), name, move |value| {
            shown.set_active(*value == Setting::Flag(true));
        });
        let compositor = Rc::clone(self.compositor());
        row.connect_active_notify(move |row| {
            compositor.set(name, Some(Setting::Flag(row.is_active())));
        });
    }

    pub fn setting_number(
        &self,
        row: &impl IsA<gtk4::Widget>,
        title: &str,
        adjustment: &gtk4::Adjustment,
        name: &'static str,
    ) {
        let shown = adjustment.clone();
        self.setting(row, title, name, move |value| {
            if let Setting::Number(number) = value {
                let number = match shown.step_increment() {
                    1.0 => number.ceil(),
                    _ => *number,
                };
                shown.set_lower(shown.lower().min(number));
                shown.set_upper(shown.upper().max(number));
                shown.set_value(number);
            }
        });
        let compositor = Rc::clone(self.compositor());
        adjustment.connect_value_changed(move |adjustment| {
            let number = (adjustment.value() * 1000.0).round() / 1000.0;
            compositor.set(name, Some(Setting::Number(number)));
        });
    }

    pub fn setting_choice(&self, row: &adw::ComboRow, name: &'static str, values: Vec<Setting>) {
        let values = Rc::new(RefCell::new(values));
        let (shown, held) = (row.clone(), Rc::clone(&values));
        self.setting(row, &row.title(), name, move |value| {
            let at = held.borrow().iter().position(|held| held == value);
            let at = at.unwrap_or_else(|| {
                if let (Setting::Text(text), Some(names)) =
                    (value, shown.model().and_downcast::<gtk4::StringList>())
                {
                    names.append(&glimpse_utils::clean(text, 80));
                }
                held.borrow_mut().push(value.clone());
                held.borrow().len() - 1
            });
            shown.set_selected(at as u32);
        });
        let compositor = Rc::clone(self.compositor());
        row.connect_selected_notify(move |row| {
            let value = values.borrow().get(row.selected() as usize).cloned();
            if value.is_some() {
                compositor.set(name, value);
            }
        });
    }
}
