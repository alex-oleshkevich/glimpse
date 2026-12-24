use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_compositors::contract::setting::{
    KEYBOARD_LAYOUTS, KEYBOARD_NUM_LOCK, KEYBOARD_OPTIONS, KEYBOARD_REPEAT_DELAY,
    KEYBOARD_REPEAT_RATE,
};
use glimpse_compositors::model::Setting;
use glimpse_compositors::sanitize::sanitize;
use glimpse_config::set_item;
use relm4::prelude::*;
use toml_edit::value;

use super::{Output, SHOWN, undo};
use crate::bind::{Bindings, fill, name};
use crate::item::{Act, Event, Item, List, reposition, shift};
use crate::store::Key;
use crate::ui::ui;
use crate::xkb;

const BADGE_MAX: usize = 4;
const MOST_LAYOUTS: usize = 4;
const LABELS: Key = &["keyboard", "labels"];

ui!(View: adw::ToolbarView = "keyboard" {
    layouts: adw::PreferencesGroup,
    add: gtk::Button,
    layout_dialog: adw::Dialog,
    badge: adw::EntryRow,
    switching: adw::ComboRow,
    remember: adw::ComboRow,
    delay: adw::ActionRow,
    delay_scale: gtk::Scale,
    rate: adw::ActionRow,
    rate_scale: gtk::Scale,
    num_lock: adw::SwitchRow,
    caps: adw::ComboRow,
    compose: adw::ComboRow,
});

ui!(AddDialog: adw::Dialog = "layout_add" {
    search: gtk::SearchEntry,
    results: adw::PreferencesGroup,
});

pub struct Keyboard {
    view: View,
    adding: AddDialog,
    bindings: Rc<Bindings>,
    layouts: Vec<String>,
    languages: BTreeMap<String, String>,
    selected: usize,
    found: Vec<xkb::Layout>,
    list: List,
    results: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Changed,
    Languages(BTreeMap<String, String>),
    Layout(Event),
    AddDialog,
    Search(String),
    Add(Event),
    Badge(String),
    Restore(Vec<String>),
}

fn switches(option: &str) -> bool {
    option.starts_with("grp:")
}

fn caps(option: &str) -> bool {
    option.starts_with("caps:")
        || ["ctrl:nocaps", "ctrl:swapcaps", "compose:caps"].contains(&option)
}

fn composes(option: &str) -> bool {
    option.starts_with("compose:") && !caps(option)
}

fn replaced(options: &str, owned: fn(&str) -> bool, picked: &str) -> String {
    let kept = options.split(',').map(str::trim);
    let kept = kept.filter(|option| !owned(option)).chain([picked]);
    let kept: Vec<_> = kept.filter(|option| !option.is_empty()).collect();
    kept.join(",")
}

#[relm4::component(pub)]
impl SimpleComponent for Keyboard {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            add {
                #[watch]
                set_sensitive: model.layouts.len() < MOST_LAYOUTS,
                connect_clicked => Input::AddDialog,
            },
            #[template_child]
            badge {
                connect_apply[sender] => move |row| {
                    sender.input(Input::Badge(row.text().into()));
                },
            },
            #[template_child]
            layout_dialog {
                #[watch]
                set_title: &model
                    .layouts
                    .get(model.selected)
                    .map(|code| xkb::translated(&xkb::layout(code).name))
                    .unwrap_or_default(),
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let adding = <AddDialog as relm4::WidgetTemplate>::init(());
        let input = sender.input_sender().clone();
        adding.search.connect_search_changed(move |search| {
            let _ = input.send(Input::Search(search.text().into()));
        });
        let mut model = Keyboard {
            view: root.clone(),
            layouts: Vec::new(),
            languages: BTreeMap::new(),
            selected: 0,
            found: Vec::new(),
            list: List::new(&root.layouts, sender.input_sender(), Input::Layout),
            results: List::new(&adding.results, sender.input_sender(), Input::Add),
            adding,
            bindings,
        };
        let widgets = view_output!();
        bind(&model.bindings, &root);
        let input = sender.input_sender().clone();
        model.bindings.follow_compositor(move |_| {
            let _ = input.send(Input::Changed);
        });
        let input = sender.input_sender().clone();
        model.bindings.store().connect_changed(move |_| {
            let _ = input.send(Input::Changed);
        });
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let _ = input.send(Input::Languages(glimpse_services::keyboard_codes().await));
        });
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Changed => {
                let layouts = self.bindings.compositor().text(KEYBOARD_LAYOUTS);
                let layouts = layouts.split(',').filter(|code| !code.is_empty());
                self.layouts = layouts.map(str::to_owned).collect();
            }
            Input::Languages(languages) => self.languages = languages,
            Input::Layout(Event::Activate(at)) => {
                self.selected = at.min(self.layouts.len().saturating_sub(1));
                fill(&self.view.badge, &self.badge(self.selected));
                self.view.layout_dialog.present(Some(&*self.view));
            }
            Input::Layout(Event::Act(_, Act::Remove)) if self.layouts.len() == 1 => {}
            Input::Layout(Event::Act(at, act)) => {
                let before = self.layouts.clone();
                shift(&mut self.layouts, at, act);
                self.save();
                if act == Act::Remove {
                    let message = Input::Restore(before);
                    let title = gettext("Layout removed");
                    let _ = sender.output(undo(title, sender.input_sender(), message));
                }
            }
            Input::Layout(Event::Drop { from, to, .. }) => {
                reposition(&mut self.layouts, from, to);
                self.save();
            }
            Input::Layout(_) => {}
            Input::AddDialog => {
                self.adding.search.set_text("");
                self.found = xkb::matches("", SHOWN);
                self.adding.present(Some(&*self.view));
                self.adding.search.grab_focus();
            }
            Input::Search(text) => self.found = xkb::matches(&text, SHOWN),
            Input::Add(Event::Activate(at)) => {
                let Some(layout) = self.found.get(at) else {
                    return;
                };
                if self.layouts.contains(&layout.code) {
                    let title = gettext("This layout is already in the list");
                    let _ = sender.output(Output::Toast(title));
                } else {
                    self.layouts.push(layout.code.clone());
                    self.save();
                    self.adding.close();
                }
            }
            Input::Add(_) => {}
            Input::Badge(badge) => self.label(&badge),
            Input::Restore(layouts) => {
                self.layouts = layouts;
                self.save();
            }
        }
        self.render();
    }
}

fn bind(bindings: &Rc<Bindings>, ui: &View) {
    bindings.keep_setting(&gettext("Layouts"), KEYBOARD_LAYOUTS);
    bindings.keep_setting(&gettext("Switching and Special Keys"), KEYBOARD_OPTIONS);
    bindings.track(&ui.badge, &gettext("Layout Labels"), &[LABELS]);

    option(
        bindings,
        &ui.switching,
        &[
            "",
            "grp:win_space_toggle",
            "grp:alt_shift_toggle",
            "grp:caps_toggle",
            "grp:shifts_toggle",
        ],
        switches,
    );
    option(
        bindings,
        &ui.caps,
        &["", "caps:escape", "ctrl:nocaps", "compose:caps"],
        caps,
    );
    option(
        bindings,
        &ui.compose,
        &["", "compose:ralt", "compose:menu", "compose:rwin"],
        composes,
    );
    bindings.choice(
        &ui.remember,
        &["keyboard", "remember"],
        &["window", "app", "global"],
        |config| name(&config.keyboard.remember),
    );
    for (row, scale, name) in [
        (&ui.delay, &ui.delay_scale, KEYBOARD_REPEAT_DELAY),
        (&ui.rate, &ui.rate_scale, KEYBOARD_REPEAT_RATE),
    ] {
        bindings.setting_number(row, &row.title(), &scale.adjustment(), name);
    }
    bindings.setting_switch(&ui.num_lock, KEYBOARD_NUM_LOCK);
}

fn option(bindings: &Bindings, row: &adw::ComboRow, known: &[&str], owned: fn(&str) -> bool) {
    let values: Vec<String> = known.iter().map(|option| (*option).to_owned()).collect();
    let values = Rc::new(RefCell::new(values));
    let (shown, held) = (row.clone(), Rc::clone(&values));
    bindings.compositor().connect_changed(move |compositor| {
        let fixed = compositor.fixed(KEYBOARD_OPTIONS);
        shown.set_sensitive(compositor.ready() && !fixed);
        shown.set_subtitle(&match fixed {
            true => gettext("Set by a keymap file in config.kdl"),
            false => String::new(),
        });
        let options = compositor.text(KEYBOARD_OPTIONS);
        let mut options = options.split(',').map(str::trim);
        let wanted = options.find(|option| owned(option)).unwrap_or_default();
        let at = held.borrow().iter().position(|option| option == wanted);
        let at = at.unwrap_or_else(|| {
            if let Some(names) = shown.model().and_downcast::<gtk::StringList>() {
                names.append(&glimpse_utils::clean(&xkb::option(wanted), 80));
            }
            held.borrow_mut().push(wanted.to_owned());
            held.borrow().len() - 1
        });
        shown.set_selected(at as u32);
    });
    let compositor = Rc::clone(bindings.compositor());
    row.connect_selected_notify(move |row| {
        if let Some(picked) = values.borrow().get(row.selected() as usize) {
            let options = compositor.text(KEYBOARD_OPTIONS);
            let options = replaced(&options, owned, picked);
            compositor.set(KEYBOARD_OPTIONS, Some(Setting::Text(options)));
        }
    });
}

impl Keyboard {
    fn save(&self) {
        let layouts = Setting::Text(self.layouts.join(","));
        let compositor = self.bindings.compositor();
        compositor.set(KEYBOARD_LAYOUTS, Some(layouts));
    }

    fn badge(&self, at: usize) -> String {
        let name = self.layouts.get(at).map(|code| xkb::layout(code).name);
        let name = name.unwrap_or_default();
        let labels = &self.bindings.store().config().keyboard.labels;
        glimpse_services::keyboard_badge(labels, &name, &name, &self.languages)
    }

    fn label(&self, badge: &str) {
        let Some(code) = self.layouts.get(self.selected) else {
            return;
        };
        let name = xkb::layout(code).name;
        let store = self.bindings.store();
        let labels = &store.config().keyboard.labels;
        let held = glimpse_services::keyboard_label_key(labels, &name, &name, &self.languages);
        let key = held.unwrap_or(&name).clone();
        let badge = sanitize(badge.trim(), BADGE_MAX);
        let edited = store.edit(move |document| {
            let label = (!badge.is_empty()).then(|| value(badge.as_str()));
            set_item(document, &["keyboard", "labels", &key], label)
        });
        if let Err(error) = edited {
            tracing::warn!(%error, "the label was not saved");
        }
        store.write();
    }

    fn render(&mut self) {
        let compositor = self.bindings.compositor();
        let fixed = compositor.fixed(KEYBOARD_LAYOUTS);
        self.view
            .layouts
            .set_sensitive(compositor.ready() && !fixed);
        let description = match fixed {
            true => gettext("Set by a keymap file in config.kdl"),
            false => gettext("The first layout is used at login"),
        };
        self.view.layouts.set_description(Some(&description));

        let count = self.layouts.len();
        let items = (0..count)
            .map(|at| {
                let mut menu = Item::reorder(at == 0, at + 1 == count);
                if count > 1 {
                    menu.push((Act::Remove, gettext("Remove")));
                }
                Item {
                    value: self.badge(at),
                    opens: true,
                    menu,
                    drag: Some(0),
                    ..Item::new(xkb::translated(&xkb::layout(&self.layouts[at]).name))
                }
            })
            .collect();
        self.list.show(items);

        let mut found: Vec<Item> = self
            .found
            .iter()
            .map(|layout| Item {
                subtitle: layout.code.clone(),
                activatable: true,
                ..Item::new(xkb::translated(&layout.name))
            })
            .collect();
        if found.is_empty() {
            found.push(Item::empty(gettext("No Results")));
        }
        self.results.show(found);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/keyboard.rs"]
mod tests;
