use std::cell::{Cell, Ref, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_config::Config;
use serde::Serialize;
use toml_edit::{Item, value};

use crate::compositor::Compositor;
use crate::pages::{self, Lists};
use crate::store::{Access, Key, Store};

type Changed = Rc<dyn Fn() -> bool>;

pub struct Bindings {
    store: Rc<Store>,
    compositor: Rc<Compositor>,
    follows_compositor: Cell<bool>,
    rows: RefCell<Vec<(String, Vec<Key>)>>,
    lists: RefCell<Vec<Lists>>,
}

pub fn name(value: &impl Serialize) -> String {
    match toml::Value::try_from(value) {
        Ok(toml::Value::String(name)) => name,
        _ => String::new(),
    }
}

pub fn path(path: PathBuf) -> Item {
    value(path.to_string_lossy().into_owned())
}

pub fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    glimpse_utils::clean(&name.to_string_lossy(), 80)
}

pub fn fill(row: &adw::EntryRow, text: &str) {
    row.set_show_apply_button(false);
    row.set_text(text);
    row.set_show_apply_button(true);
}

impl Bindings {
    pub fn new(store: &Rc<Store>, compositor: &Rc<Compositor>) -> Self {
        Self {
            store: Rc::clone(store),
            compositor: Rc::clone(compositor),
            follows_compositor: Cell::default(),
            rows: RefCell::default(),
            lists: RefCell::default(),
        }
    }

    pub fn compositor(&self) -> &Rc<Compositor> {
        &self.compositor
    }

    pub fn follow_compositor(&self, changed: impl Fn(&Rc<Compositor>) + 'static) {
        self.follows_compositor.set(true);
        self.compositor.connect_changed(changed);
    }

    pub fn follows_compositor(&self) -> bool {
        self.follows_compositor.get()
    }

    pub fn keep(&self, lists: Lists) {
        self.lists.borrow_mut().push(lists);
    }

    pub fn lists(&self) -> Ref<'_, Vec<Lists>> {
        self.lists.borrow()
    }

    pub fn store(&self) -> &Rc<Store> {
        &self.store
    }

    pub fn live(&self) -> bool {
        self.store.file().is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.borrow().is_empty()
    }

    pub fn changed(&self) -> Vec<(String, Vec<Key>)> {
        self.rows
            .borrow()
            .iter()
            .map(|(title, keys)| (title.clone(), self.store.set_keys(keys.iter().copied())))
            .filter(|(_, keys)| !keys.is_empty())
            .collect()
    }

    pub fn track(&self, widget: &impl IsA<gtk4::Widget>, title: &str, keys: &[Key]) {
        self.rows
            .borrow_mut()
            .push((title.to_owned(), keys.to_vec()));
        let group = widget
            .ancestor(adw::PreferencesGroup::static_type())
            .unwrap_or_else(|| widget.clone().upcast());
        self.store.connect_changed(move |store| {
            group.set_sensitive(store.access() == Access::Ready);
        });
    }

    pub fn bind(
        &self,
        widget: &impl IsA<gtk4::Widget>,
        title: &str,
        key: Key,
        show: impl Fn(&Config) + 'static,
        read: impl Fn() -> Option<Item> + 'static,
    ) -> Changed {
        self.track(widget, title, &[key]);
        self.store
            .connect_changed(move |store| show(&store.config()));
        let store = Rc::clone(&self.store);
        Rc::new(move || store.set(vec![(key, read())]).is_ok())
    }

    pub fn bind_now(
        &self,
        widget: &impl IsA<gtk4::Widget>,
        title: &str,
        key: Key,
        show: impl Fn(&Config) + 'static,
        read: impl Fn() -> Option<Item> + 'static,
    ) -> Changed {
        let changed = self.bind(widget, title, key, show, read);
        let store = Rc::clone(&self.store);
        Rc::new(move || {
            let accepted = changed();
            if !store.showing() {
                store.write();
            }
            accepted
        })
    }

    pub fn switch(&self, row: &adw::SwitchRow, key: Key, get: fn(&Config) -> bool) {
        let (shown, read) = (row.clone(), row.clone());
        let changed = self.bind_now(
            row,
            &row.title(),
            key,
            move |config| shown.set_active(get(config)),
            move || Some(value(read.is_active())),
        );
        row.connect_active_notify(move |_| {
            changed();
        });
    }

    pub fn number(
        &self,
        widget: &impl IsA<gtk4::Widget>,
        adjustment: &gtk4::Adjustment,
        title: &str,
        key: Key,
        get: impl Fn(&Config) -> f64 + 'static,
        put: impl Fn(f64) -> Item + 'static,
    ) {
        let (shown, read) = (adjustment.clone(), adjustment.clone());
        let (get, put) = (Rc::new(get), Rc::new(put));
        let (held, write, store) = (Rc::clone(&get), Rc::clone(&put), Rc::clone(&self.store));
        let changed = self.bind(
            widget,
            title,
            key,
            move |config| {
                let number = get(config);
                shown.set_lower(shown.lower().min(number));
                shown.set_upper(shown.upper().max(number));
                if shown.value() != number {
                    shown.set_value(number);
                }
            },
            move || Some(put(read.value())),
        );
        adjustment.connect_value_changed(move |adjustment| {
            let saved = write(held(&store.config())).to_string();
            if write(adjustment.value()).to_string() != saved {
                changed();
            }
        });
    }

    pub fn whole(&self, row: &adw::SpinRow, key: Key, get: impl Fn(&Config) -> u64 + 'static) {
        self.number(
            row,
            &row.adjustment(),
            &row.title(),
            key,
            move |config| get(config) as f64,
            |number| value(number.round() as i64),
        );
    }

    pub fn choice(
        &self,
        row: &adw::ComboRow,
        key: Key,
        values: &[impl ToString],
        get: impl Fn(&Config) -> String + 'static,
    ) {
        let values: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(
            values.iter().map(ToString::to_string).collect(),
        ));
        let (shown, held) = (row.clone(), Rc::clone(&values));
        let read = row.clone();
        let changed = self.bind_now(
            row,
            &row.title(),
            key,
            move |config| {
                let wanted = get(config);
                let at = held.borrow().iter().position(|value| *value == wanted);
                let at = at.unwrap_or_else(|| {
                    if let Some(names) = shown.model().and_downcast::<gtk4::StringList>() {
                        names.append(&glimpse_utils::clean(&wanted, 80));
                    }
                    held.borrow_mut().push(wanted);
                    held.borrow().len() - 1
                });
                shown.set_selected(at as u32);
            },
            move || {
                let values = values.borrow();
                values
                    .get(read.selected() as usize)
                    .map(|name| value(name.as_str()))
            },
        );
        row.connect_selected_notify(move |_| {
            changed();
        });
    }

    pub fn buttons(
        &self,
        title: &str,
        key: Key,
        buttons: &[(&gtk4::ToggleButton, &'static str)],
        get: impl Fn(&Config) -> String + 'static,
    ) {
        let buttons: Vec<_> = buttons
            .iter()
            .map(|(button, name)| ((*button).clone(), *name))
            .collect();
        let (shown, read) = (buttons.clone(), buttons.clone());
        let changed = self.bind_now(
            &buttons[0].0,
            title,
            key,
            move |config| {
                let wanted = get(config);
                for (button, name) in &shown {
                    button.set_active(*name == wanted);
                }
            },
            move || {
                let pressed = read.iter().find(|(button, _)| button.is_active());
                pressed.map(|(_, name)| value(*name))
            },
        );
        for (button, _) in buttons {
            let changed = Rc::clone(&changed);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    changed();
                }
            });
        }
    }

    pub fn entry(&self, row: &adw::EntryRow, key: Key, get: impl Fn(&Config) -> String + 'static) {
        self.entry_as(row, key, get, |text| value(text));
    }

    pub fn entry_as(
        &self,
        row: &adw::EntryRow,
        key: Key,
        get: impl Fn(&Config) -> String + 'static,
        put: impl Fn(&str) -> Item + 'static,
    ) {
        row.set_show_apply_button(true);
        let shown = row.clone();
        let read = row.clone();
        let last = Rc::new(RefCell::new(row.text().to_string()));
        let saved = Rc::clone(&last);
        let changed = self.bind(
            row,
            &row.title(),
            key,
            move |config| {
                let wanted = get(config);
                let editing = shown.text() != last.borrow().as_str();
                if !editing && shown.text() != wanted.as_str() {
                    fill(&shown, &wanted);
                }
                last.replace(wanted);
            },
            move || Some(put(&read.text())),
        );
        row.connect_apply(move |row| {
            if changed() {
                row.remove_css_class("error");
                let text = saved.borrow().clone();
                fill(row, &text);
            } else {
                row.add_css_class("error");
            }
        });
        row.connect_changed(|row| row.remove_css_class("error"));
    }

    pub fn picture(
        &self,
        (row, clear): (&adw::ActionRow, &gtk4::Button),
        keys: [Key; 2],
        unset: String,
        get: impl Fn(&Config) -> [Option<PathBuf>; 2] + 'static,
    ) {
        row.set_use_markup(false);
        self.track(row, &row.title(), &keys);
        let (shown, button) = (row.clone(), clear.clone());
        self.store.connect_changed(move |store| {
            let [image, dark] = get(&store.config());
            button.set_visible(image.is_some() || dark.is_some());
            let mut lines = vec![image.as_deref().map_or_else(|| unset.clone(), file_name)];
            if dark.is_some() {
                lines.push(gettext("Dark style has its own picture"));
            }
            shown.set_subtitle(&lines.join("\n"));
        });
        let store = Rc::clone(&self.store);
        clear.connect_clicked(move |_| {
            let _ = store.set(keys.iter().map(|key| (*key, None)).collect());
        });
        let store = Rc::clone(&self.store);
        row.connect_activated(move |row| {
            let store = Rc::clone(&store);
            pages::pick_picture(row, &gettext("Choose a Picture"), move |file| {
                if let Some(file) = file {
                    let _ = store.set(vec![(keys[0], Some(path(file)))]);
                }
            });
        });
    }
}
