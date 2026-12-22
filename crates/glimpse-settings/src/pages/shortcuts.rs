use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk4::{gdk, glib};
use relm4::prelude::*;

use super::{Kept, Output, prompt, undo};
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;

const NIRI: [(&str, &str); 8] = [
    ("Close Window", "<Super>BackSpace"),
    ("Open the Overview", "<Super>o"),
    ("Focus Column Left", "<Super>Left"),
    ("Focus Column Right", "<Super>Right"),
    ("Move Column Left", "<Shift><Super>Left"),
    ("Move Column Right", "<Shift><Super>Right"),
    ("nautilus", "<Super>e"),
    ("firefox", "<Super>b"),
];

ui!(View: adw::ToolbarView = "shortcuts" {
    search: gtk::SearchEntry,
    builtin: adw::PreferencesGroup,
    custom: adw::PreferencesGroup,
    add: gtk::Button,
    niri_count: gtk::Label,
    reset: adw::ButtonRow,
    niri: adw::PreferencesGroup,
});

ui!(ShortcutDialog: adw::Dialog = "shortcut" {
    fields: adw::PreferencesGroup,
    name: adw::EntryRow,
    command: adw::EntryRow,
    capture: adw::ActionRow,
    keys: adw::ShortcutLabel,
    warning: adw::PreferencesGroup,
    conflict: adw::ActionRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    name: String,
    command: String,
    keys: String,
    builtin: bool,
}

fn defaults() -> Vec<Shortcut> {
    let shortcut = |name: String, command: &str, keys: &str, builtin| Shortcut {
        name,
        command: command.into(),
        keys: keys.into(),
        builtin,
    };
    vec![
        shortcut(gettext("Take a Screenshot"), "", "<Shift><Super>s", true),
        shortcut(gettext("Show or Hide the Panel"), "", "<Super>F10", true),
        shortcut(gettext("Lock the Screen"), "", "<Super>Escape", true),
        shortcut(gettext("Pause Night Light"), "", "", true),
        shortcut(gettext("Open Settings"), "", "", true),
        shortcut("Terminal".into(), "ghostty", "<Super>Return", false),
    ]
}

pub fn taken<'a>(shortcuts: &'a [Shortcut], at: Option<usize>, keys: &str) -> Option<&'a str> {
    if keys.is_empty() {
        return None;
    }
    shortcuts
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != at)
        .find(|(_, shortcut)| shortcut.keys == keys)
        .map(|(_, shortcut)| shortcut.name.as_str())
}

fn taken_by_niri(keys: &str) -> Option<&'static str> {
    NIRI.iter()
        .find(|(_, bound)| *bound == keys)
        .map(|(name, _)| *name)
}

pub struct Shortcuts {
    view: View,
    shortcuts: Vec<Shortcut>,
    search: String,
    builtin: List,
    custom: List,
    niri: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Builtin(Event),
    Custom(Event),
    Niri,
    Search(String),
    Add,
    Save(Option<usize>, Shortcut),
    Reset,
    Restore(Vec<Shortcut>),
}

#[relm4::component(pub)]
impl SimpleComponent for Shortcuts {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            search {
                connect_search_changed[sender] => move |entry| {
                    sender.input(Input::Search(entry.text().to_lowercase()));
                },
            },
            #[template_child]
            add {
                connect_clicked => Input::Add,
            },
            #[template_child]
            niri_count {
                set_label: &NIRI.len().to_string(),
            },
            #[template_child]
            reset {
                connect_activated => Input::Reset,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Shortcuts {
            view: root.clone(),
            shortcuts: defaults(),
            search: String::new(),
            builtin: List::new(&root.builtin, sender.input_sender(), Input::Builtin),
            custom: List::new(&root.custom, sender.input_sender(), Input::Custom),
            niri: List::new(&root.niri, sender.input_sender(), |_| Input::Niri),
        };
        let widgets = view_output!();
        let niri = NIRI
            .iter()
            .map(|(name, keys)| Item {
                keys: Some((*keys).into()),
                ..Item::new(*name)
            })
            .collect();
        model.niri.show(niri);
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Builtin(event) => self.act(true, event, &sender),
            Input::Custom(event) => self.act(false, event, &sender),
            Input::Niri => {}
            Input::Search(text) => self.search = text,
            Input::Add => self.edit(None, &sender),
            Input::Save(at, shortcut) => {
                for (index, held) in self.shortcuts.iter_mut().enumerate() {
                    if Some(index) != at && !shortcut.keys.is_empty() && held.keys == shortcut.keys
                    {
                        held.keys.clear();
                    }
                }
                match at.and_then(|at| self.shortcuts.get_mut(at)) {
                    Some(held) => *held = shortcut,
                    None => self.shortcuts.push(shortcut),
                }
            }
            Input::Reset => {
                let before = std::mem::replace(&mut self.shortcuts, defaults());
                let message = Input::Restore(before);
                let title = gettext("Shortcuts reset");
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Restore(shortcuts) => self.shortcuts = shortcuts,
        }
        self.render();
    }
}

impl Kept for Shortcuts {
    type State = Vec<Shortcut>;

    fn title() -> String {
        gettext("Shortcuts")
    }

    fn state(&self) -> Self::State {
        self.shortcuts.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Shortcuts {
    fn shown(&self, builtin: bool) -> impl Iterator<Item = (usize, &Shortcut)> {
        self.shortcuts
            .iter()
            .enumerate()
            .filter(move |(_, shortcut)| shortcut.builtin == builtin)
            .filter(|(_, shortcut)| {
                format!("{} {}", shortcut.name, shortcut.command)
                    .to_lowercase()
                    .contains(self.search.trim())
            })
    }

    fn act(&mut self, builtin: bool, event: Event, sender: &ComponentSender<Self>) {
        let (row, act) = match event {
            Event::Activate(at) => (at, Act::Edit),
            Event::Act(at, act) => (at, act),
            _ => return,
        };
        let Some(at) = self.shown(builtin).nth(row).map(|(at, _)| at) else {
            return;
        };
        if act == Act::Remove {
            let before = self.shortcuts.clone();
            self.shortcuts.remove(at);
            let title = gettext("Shortcut removed");
            let message = Input::Restore(before);
            let _ = sender.output(undo(title, sender.input_sender(), message));
        } else {
            self.edit(Some(at), sender);
        }
    }

    fn edit(&self, at: Option<usize>, sender: &ComponentSender<Self>) {
        let ui = <ShortcutDialog as relm4::WidgetTemplate>::init(());
        let held = at.and_then(|at| self.shortcuts.get(at)).cloned();
        let builtin = held.as_ref().is_some_and(|held| held.builtin);
        match &held {
            Some(held) => {
                ui.set_title(&held.name);
                ui.name.set_text(&held.name);
                ui.command.set_text(&held.command);
                ui.keys.set_accelerator(&held.keys);
            }
            None => ui.set_title(&gettext("Add Shortcut")),
        }
        ui.conflict.set_use_markup(false);
        ui.fields.set_visible(!builtin);

        let keys = Rc::new(RefCell::new(held.map(|held| held.keys).unwrap_or_default()));
        let review = {
            let (keys, all) = (Rc::clone(&keys), self.shortcuts.clone());
            let (warning, conflict) = (ui.warning.downgrade(), ui.conflict.downgrade());
            let (label, accept) = (ui.keys.downgrade(), ui.accept.downgrade());
            let (name, command) = (ui.name.downgrade(), ui.command.downgrade());
            Rc::new(move || {
                let keys = keys.borrow();
                let ours = taken(&all, at, &keys);
                let theirs = taken_by_niri(&keys);
                if let (Some(warning), Some(conflict)) = (warning.upgrade(), conflict.upgrade()) {
                    warning.set_visible(ours.or(theirs).is_some());
                    conflict.set_title(
                        &gettext("Already used by “{name}”")
                            .replace("{name}", ours.or(theirs).unwrap_or_default()),
                    );
                    conflict.set_subtitle(&match ours.is_some() {
                        true => gettext("Saving takes the shortcut away from it"),
                        false => gettext("It is set in config.kdl. Saving replaces it"),
                    });
                }
                if let Some(label) = label.upgrade() {
                    label.set_accelerator(&keys);
                }
                if let (Some(accept), Some(name), Some(command)) =
                    (accept.upgrade(), name.upgrade(), command.upgrade())
                {
                    let filled =
                        !name.text().trim().is_empty() && !command.text().trim().is_empty();
                    accept.set_sensitive(builtin || filled);
                    accept.set_label(&match ours.or(theirs).is_some() {
                        true => gettext("Replace"),
                        false => gettext("Save"),
                    });
                }
            })
        };
        review();
        for entry in [&ui.name, &ui.command] {
            let review = Rc::clone(&review);
            entry.connect_changed(move |_| review());
        }
        capture(&ui, &keys, &review);

        let (name, command) = (ui.name.clone(), ui.command.clone());
        let input = sender.input_sender().clone();
        prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
            let shortcut = Shortcut {
                name: name.text().into(),
                command: command.text().into(),
                keys: keys.borrow().clone(),
                builtin,
            };
            let _ = input.send(Input::Save(at, shortcut));
        });
    }

    fn render(&mut self) {
        for builtin in [true, false] {
            let mut items: Vec<Item> = self
                .shown(builtin)
                .map(|(_, shortcut)| Item {
                    subtitle: shortcut.command.clone(),
                    keys: Some(shortcut.keys.clone()),
                    activatable: true,
                    menu: match builtin {
                        true => Vec::new(),
                        false => vec![
                            (Act::Edit, gettext("Edit…")),
                            (Act::Remove, gettext("Remove")),
                        ],
                    },
                    ..Item::new(&shortcut.name)
                })
                .collect();
            if items.is_empty() {
                items.push(Item::empty(gettext("No shortcuts")));
            }
            match builtin {
                true => self.builtin.show(items),
                false => self.custom.show(items),
            }
        }
    }
}

fn toplevel(widget: &impl IsA<gtk::Widget>) -> Option<gdk::Toplevel> {
    widget.native()?.surface()?.downcast().ok()
}

fn capture(ui: &ShortcutDialog, keys: &Rc<RefCell<String>>, review: &Rc<impl Fn() + 'static>) {
    let listening = Rc::new(Cell::new(false));
    let hint = ui.capture.subtitle().unwrap_or_default();
    ui.capture.connect_activated({
        let listening = Rc::clone(&listening);
        move |row| {
            listening.set(true);
            row.set_subtitle(&gettext("Press the keys. Esc cancels, Backspace clears"));
            if let Some(toplevel) = toplevel(row) {
                toplevel.inhibit_system_shortcuts(None::<&gdk::Event>);
            }
        }
    });

    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed({
        let (keys, review) = (Rc::clone(keys), Rc::clone(review));
        let row = ui.capture.downgrade();
        move |controller, key, _, state| {
            if !listening.get() {
                return glib::Propagation::Proceed;
            }
            let modifier = controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
                .is_some_and(|event| event.is_modifier());
            if modifier {
                return glib::Propagation::Stop;
            }
            let state = state & gtk::accelerator_get_default_mod_mask();
            match key {
                gdk::Key::Escape if state.is_empty() => {}
                gdk::Key::BackSpace if state.is_empty() => keys.borrow_mut().clear(),
                _ => *keys.borrow_mut() = gtk::accelerator_name(key.to_lower(), state).into(),
            }
            listening.set(false);
            if let Some(row) = row.upgrade() {
                row.set_subtitle(&hint);
                if let Some(toplevel) = toplevel(&row) {
                    toplevel.restore_system_shortcuts();
                }
            }
            review();
            glib::Propagation::Stop
        }
    });
    ui.add_controller(controller);
}

#[cfg(test)]
#[path = "../../tests/unit/pages/shortcuts.rs"]
pub(crate) mod tests;
