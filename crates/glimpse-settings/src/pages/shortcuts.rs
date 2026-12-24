use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_compositors::model::{Run, Shortcut};
use glimpse_compositors::shortcuts::{blocks_typing, canonical, same};
use gtk4::glib::translate::{FromGlib, IntoGlib};
use gtk4::{gdk, glib};
use relm4::prelude::*;

use super::{Lists, Output, Restore, undo};
use crate::bind::Bindings;
use crate::compositor::Compositor;
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;

ui!(View: adw::ToolbarView = "shortcuts" {
    search: gtk::SearchEntry,
    builtin: adw::PreferencesGroup,
    custom: adw::PreferencesGroup,
    add: gtk::Button,
    niri_count: gtk::Label,
    niri: adw::PreferencesGroup,
});

ui!(ShortcutDialog: adw::Dialog = "shortcut" {
    fields: adw::PreferencesGroup,
    name: adw::EntryRow,
    command: adw::EntryRow,
    origin: adw::PreferencesGroup,
    capture: adw::ActionRow,
    keys: adw::ShortcutLabel,
    warning: adw::PreferencesGroup,
    conflict: adw::ActionRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

static KEY_NAMES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let symbols = (0x20..0x7f)
        .chain(0xfe00..0x1_0000)
        .chain(0x1008_fe00..0x1009_0000);
    symbols
        .filter_map(|symbol| xkb_name(unsafe { gdk::Key::from_glib(symbol) }))
        .filter(|name| !name.starts_with("0x"))
        .map(|name| (name.to_lowercase(), name))
        .collect()
});

fn xkb_name(key: gdk::Key) -> Option<String> {
    let name = key.name()?;
    Some(match key.into_glib() >> 16 {
        0x1008 if !name.starts_with("0x") => format!("XF86{name}"),
        _ => name.into(),
    })
}

fn actions() -> [(String, &'static [&'static str]); 5] {
    [
        (gettext("Take a Screenshot"), &["glimpse-shot", "--region"]),
        (
            gettext("Show or Hide the Panel"),
            &["glimpsectl", "panel", "toggle"],
        ),
        (gettext("Lock the Screen"), &["loginctl", "lock-session"]),
        (
            gettext("Pause Night Light"),
            &["glimpsectl", "night-light", "pause"],
        ),
        (gettext("Open Settings"), &["glimpse-settings"]),
    ]
}

fn command(run: &Run) -> String {
    match run {
        Run::Program(words) => words.join(" "),
        Run::Shell(command) => command.clone(),
        Run::Compositor(action) => {
            let action = action.replace('-', " ");
            let mut letters = action.chars();
            let first = letters.next().map(|letter| letter.to_ascii_uppercase());
            first.into_iter().chain(letters).collect()
        }
    }
}

fn runs(shortcut: &Shortcut, action: &[&str]) -> bool {
    !matches!(shortcut.run, Run::Compositor(_)) && command(&shortcut.run) == action.join(" ")
}

fn title(shortcut: &Shortcut) -> String {
    let action = actions().into_iter().find(|(_, it)| runs(shortcut, it));
    let known = action.map(|(name, _)| name);
    let named = shortcut.title.clone().or(known);
    named.unwrap_or_else(|| command(&shortcut.run))
}

fn accelerator(keys: &str) -> Option<String> {
    let (held, key) = keys.rsplit_once('+').unwrap_or(("", keys));
    let mut accelerator = String::new();
    for modifier in held.split('+').filter(|modifier| !modifier.is_empty()) {
        accelerator += match modifier {
            "Ctrl" => "<Control>",
            "Alt" => "<Alt>",
            "Shift" => "<Shift>",
            "Super" => "<Super>",
            _ => return None,
        };
    }
    Some(accelerator + KEY_NAMES.get(&key.to_lowercase())?)
}

fn plain(symbols: &[(gdk::KeymapKey, gdk::Key)], layout: i32) -> Option<gdk::Key> {
    let plain = || symbols.iter().filter(|(at, _)| at.level() == 0);
    let here = plain().find(|(at, _)| at.group() == layout);
    let (_, here) = here.or_else(|| plain().next())?;
    let latin = |key: &gdk::Key| key.to_unicode().map(|letter| letter.is_ascii());
    if latin(here).unwrap_or(true) {
        return Some(*here);
    }
    let elsewhere = plain().find(|(_, key)| latin(key) == Some(true));
    Some(elsewhere.map_or(*here, |(_, key)| *key))
}

fn pressed(key: gdk::Key, state: gdk::ModifierType) -> Option<String> {
    let modifiers = [
        (gdk::ModifierType::CONTROL_MASK, "Ctrl"),
        (gdk::ModifierType::ALT_MASK, "Alt"),
        (gdk::ModifierType::SHIFT_MASK, "Shift"),
        (gdk::ModifierType::SUPER_MASK, "Super"),
    ];
    let held = modifiers.iter().filter(|(mask, _)| state.contains(*mask));
    let mut name = xkb_name(key)?;
    if name.len() == 1 {
        name.make_ascii_uppercase();
    }
    let parts: Vec<&str> = held.map(|(_, name)| *name).chain([&*name]).collect();
    canonical(&parts.join("+"))
}

pub struct Shortcuts {
    view: View,
    bindings: Rc<Bindings>,
    search: String,
    builtin: List,
    custom: List,
    niri: List,
    editing: Option<Rc<ShortcutDialog>>,
}

#[derive(Debug, Clone)]
pub enum Input {
    Changed,
    Builtin(Event),
    Custom(Event),
    Niri,
    Search(String),
    Add,
    Restore(Vec<Shortcut>),
}

enum Edited {
    Builtin(usize),
    Custom(Option<Shortcut>),
}

#[relm4::component(pub)]
impl SimpleComponent for Shortcuts {
    type Init = Rc<Bindings>;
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
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Shortcuts {
            view: root.clone(),
            bindings,
            search: String::new(),
            builtin: List::new(&root.builtin, sender.input_sender(), Input::Builtin),
            custom: List::new(&root.custom, sender.input_sender(), Input::Custom),
            niri: List::new(&root.niri, sender.input_sender(), |_| Input::Niri),
            editing: None,
        };
        let widgets = view_output!();
        let input = sender.input_sender().clone();
        model.bindings.follow_compositor(move |_| {
            let _ = input.send(Input::Changed);
        });
        let compositor = Rc::clone(model.bindings.compositor());
        let (held, back) = (Rc::clone(&compositor), Rc::clone(&compositor));
        model.bindings.keep(Lists {
            title: gettext("Shortcuts"),
            changed: Box::new(move || !saved(&compositor).is_empty()),
            reset: Rc::new(move || back.save_shortcuts(Vec::new(), |_| {})),
            current: Box::new(move || {
                let (compositor, before) = (Rc::clone(&held), saved(&held));
                Rc::new(move || compositor.save_shortcuts(before.clone(), |_| {})) as Restore
            }),
        });
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Changed | Input::Niri => {}
            Input::Builtin(Event::Activate(at)) => {
                let action = self.actions().nth(at).map(|(at, _)| at);
                if let Some(at) = action {
                    self.edit(Edited::Builtin(at));
                }
            }
            Input::Builtin(_) => {}
            Input::Custom(event) => self.act(event, &sender),
            Input::Search(text) => self.search = text,
            Input::Add => self.edit(Edited::Custom(None)),
            Input::Restore(shortcuts) => {
                let compositor = self.bindings.compositor();
                compositor.save_shortcuts(shortcuts, |_| {});
            }
        }
        self.render();
    }
}

fn saved(compositor: &Compositor) -> Vec<Shortcut> {
    let shortcuts = compositor.shortcuts();
    let saved = shortcuts.iter().filter(|shortcut| shortcut.saved);
    saved.cloned().collect()
}

fn bound(compositor: &Compositor, name: &str, action: &[&str]) -> Option<Shortcut> {
    let shortcuts = compositor.shortcuts();
    let bound = shortcuts.iter().filter(|shortcut| runs(shortcut, action));
    let own = |shortcut: &&Shortcut| shortcut.title.as_deref() == Some(name);
    let bound = bound.min_by_key(|shortcut| (!shortcut.saved, !own(shortcut)));
    bound.cloned()
}

fn keyed(keys: &str, item: Item) -> Item {
    let accelerator = accelerator(keys);
    Item {
        value: match accelerator.is_none() {
            true => keys.to_owned(),
            false => String::new(),
        },
        keys: accelerator,
        ..item
    }
}

impl Shortcuts {
    fn found(&self, text: &str) -> bool {
        text.to_lowercase().contains(self.search.trim())
    }

    fn actions(&self) -> impl Iterator<Item = (usize, (String, &'static [&'static str]))> {
        let all = actions().into_iter().enumerate();
        all.filter(|(_, (name, _))| self.found(name))
    }

    fn custom(&self) -> Vec<Shortcut> {
        let compositor = self.bindings.compositor();
        let builtin = actions().map(|(name, action)| bound(compositor, &name, action));
        let mut custom = saved(compositor);
        custom.retain(|shortcut| {
            !builtin.contains(&Some(shortcut.clone()))
                && self.found(&format!("{} {}", title(shortcut), command(&shortcut.run)))
        });
        custom
    }

    fn act(&mut self, event: Event, sender: &ComponentSender<Self>) {
        let (row, act) = match event {
            Event::Activate(at) => (at, Act::Edit),
            Event::Act(at, act) => (at, act),
            _ => return,
        };
        let Some(shortcut) = self.custom().into_iter().nth(row) else {
            return;
        };
        if act != Act::Remove {
            self.edit(Edited::Custom(Some(shortcut)));
            return;
        }
        let compositor = self.bindings.compositor();
        let before = saved(compositor);
        let mut rest = before.clone();
        rest.retain(|held| *held != shortcut);
        compositor.save_shortcuts(rest, |_| {});
        let title = gettext("Shortcut removed");
        let message = Input::Restore(before);
        let _ = sender.output(undo(title, sender.input_sender(), message));
    }

    fn edit(&mut self, edited: Edited) {
        let compositor = Rc::clone(self.bindings.compositor());
        let ui = Rc::new(<ShortcutDialog as relm4::WidgetTemplate>::init(()));
        ui.conflict.set_use_markup(false);
        let action = match &edited {
            Edited::Builtin(at) => actions().into_iter().nth(*at),
            Edited::Custom(_) => None,
        };
        let held = match (&action, edited) {
            (Some((name, action)), _) => bound(&compositor, name, action),
            (None, Edited::Custom(held)) => held,
            _ => None,
        };
        match (&action, &held) {
            (Some((name, _)), _) => {
                ui.set_title(name);
                ui.fields.set_visible(false);
                if held.as_ref().is_some_and(|held| !held.saved) {
                    let origin =
                        gettext("Set in config.kdl. A shortcut chosen here is added to it");
                    ui.origin.set_description(Some(&origin));
                }
            }
            (None, Some(held)) => {
                ui.set_title(&title(held));
                ui.name.set_text(&title(held));
                ui.command.set_text(&command(&held.run));
            }
            (None, None) => ui.set_title(&gettext("Add Shortcut")),
        }

        let builtin = action.is_some();
        let replaces = held.clone().filter(|held| held.saved);
        let theirs = held.clone().filter(|held| !held.saved);
        let theirs = theirs.map(|held| held.keys);
        let keys = Rc::new(RefCell::new(held.map_or(String::new(), |held| held.keys)));
        let review = {
            let (keys, replaces) = (Rc::clone(&keys), replaces.clone());
            let (compositor, ui) = (Rc::clone(&compositor), Rc::downgrade(&ui));
            let action = action.clone();
            move || {
                let Some(ui) = ui.upgrade() else { return };
                let keys = keys.borrow();
                let shortcuts = compositor.shortcuts();
                let taken = shortcuts.iter().find(|held| {
                    let itself = Some(*held) == replaces.as_ref()
                        || action
                            .as_ref()
                            .is_some_and(|(_, action)| runs(held, action));
                    !itself && same(&held.keys, &keys)
                });
                ui.warning.set_visible(taken.is_some());
                if let Some(taken) = taken {
                    let title = title(taken);
                    let name = gettext("Already used by “{name}”").replace("{name}", &title);
                    ui.conflict.set_title(&name);
                    ui.conflict.set_subtitle(&match taken.saved {
                        true => gettext("Saving takes the shortcut away from it"),
                        false => gettext("It is set in config.kdl. Saving replaces it"),
                    });
                }
                let accelerator = accelerator(&keys);
                ui.keys
                    .set_accelerator(accelerator.as_deref().unwrap_or_default());
                ui.keys.set_disabled_text(&match keys.is_empty() {
                    true => gettext("Not Set"),
                    false => keys.clone(),
                });
                let filled = [ui.name.text(), ui.command.text()];
                let filled = filled.iter().all(|text| !text.trim().is_empty());
                ui.accept
                    .set_sensitive(builtin || (filled && !keys.is_empty()));
                ui.accept.set_label(&match taken.is_some() {
                    true => gettext("Replace"),
                    false => gettext("Save"),
                });
                if let Some(child) = ui.child() {
                    let vertical = gtk::Orientation::Vertical;
                    let (_, height, ..) = child.measure(vertical, ui.content_width());
                    ui.set_content_height(height);
                }
            }
        };
        review();
        let review: Rc<dyn Fn()> = Rc::new(review);
        for entry in [&ui.name, &ui.command] {
            let review = Rc::clone(&review);
            entry.connect_changed(move |_| review());
        }
        capture(&ui, &keys, &review);

        let dialog = Rc::downgrade(&ui);
        ui.cancel.connect_clicked(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        let weak = Rc::downgrade(&ui);
        ui.accept.connect_clicked(move |accept| {
            let Some(dialog) = weak.upgrade() else { return };
            let keys = keys.borrow().clone();
            let mut shortcuts = saved(&compositor);
            shortcuts.retain(|held| Some(held) != replaces.as_ref() && !same(&held.keys, &keys));
            let text = dialog.command.text();
            let (title, run) = match (&action, &replaces) {
                (Some((name, action)), _) => (
                    name.clone(),
                    Run::Program(action.iter().map(|word| (*word).to_owned()).collect()),
                ),
                (None, Some(held)) if command(&held.run) == text.as_str() => {
                    (dialog.name.text().into(), held.run.clone())
                }
                _ => (
                    dialog.name.text().into(),
                    Run::Shell(text.trim().to_owned()),
                ),
            };
            if !keys.is_empty() && Some(&keys) != theirs.as_ref() {
                shortcuts.push(Shortcut {
                    keys,
                    title: Some(title),
                    run,
                    saved: true,
                });
            }
            accept.set_child(Some(&adw::Spinner::new()));
            accept.set_sensitive(false);
            let review = Rc::clone(&review);
            compositor.save_shortcuts(shortcuts, move |saved| {
                review();
                if saved {
                    dialog.close();
                }
            });
        });
        ui.set_default_widget(Some(&ui.accept));
        ui.present(Some(&*self.view));
        self.editing = Some(ui);
    }

    fn render(&mut self) {
        let compositor = Rc::clone(self.bindings.compositor());
        self.view.builtin.set_sensitive(compositor.ready());
        self.view.custom.set_sensitive(compositor.ready());

        let mut items: Vec<Item> = self
            .actions()
            .map(|(_, (name, action))| {
                let bound = bound(&compositor, &name, action);
                let item = Item {
                    subtitle: match bound.as_ref().is_some_and(|bound| !bound.saved) {
                        true => gettext("Set in config.kdl"),
                        false => String::new(),
                    },
                    activatable: true,
                    ..Item::new(name)
                };
                match bound {
                    Some(bound) => keyed(&bound.keys, item),
                    None => Item {
                        keys: Some(String::new()),
                        ..item
                    },
                }
            })
            .collect();
        let mut custom: Vec<Item> = self
            .custom()
            .iter()
            .map(|shortcut| {
                let item = Item {
                    subtitle: command(&shortcut.run),
                    activatable: true,
                    menu: vec![
                        (Act::Edit, gettext("Edit…")),
                        (Act::Remove, gettext("Remove")),
                    ],
                    ..Item::new(title(shortcut))
                };
                keyed(&shortcut.keys, item)
            })
            .collect();
        for items in [&mut items, &mut custom] {
            if items.is_empty() {
                items.push(Item::empty(gettext("No shortcuts")));
            }
        }
        self.builtin.show(items);
        self.custom.show(custom);

        let shortcuts = compositor.shortcuts();
        let niri: Vec<_> = shortcuts
            .iter()
            .filter(|shortcut| !shortcut.saved)
            .map(|shortcut| keyed(&shortcut.keys, Item::new(title(shortcut))))
            .collect();
        self.view.niri_count.set_label(&niri.len().to_string());
        self.niri.show(niri);
    }
}

fn toplevel(widget: &impl IsA<gtk::Widget>) -> Option<gdk::Toplevel> {
    widget.native()?.surface()?.downcast().ok()
}

fn capture(ui: &ShortcutDialog, keys: &Rc<RefCell<String>>, review: &Rc<dyn Fn()>) {
    let listening = Rc::new(Cell::new(false));
    let hint = ui.capture.subtitle().unwrap_or_default();
    let end = {
        let (listening, row) = (Rc::clone(&listening), ui.capture.clone());
        move || {
            row.set_subtitle(&hint);
            if listening.replace(false)
                && let Some(toplevel) = toplevel(&row)
            {
                toplevel.restore_system_shortcuts();
            }
        }
    };
    ui.capture.connect_activated({
        let listening = Rc::clone(&listening);
        move |row| {
            row.set_subtitle(&gettext("Press the keys. Esc cancels, Backspace clears"));
            if !listening.replace(true)
                && let Some(toplevel) = toplevel(row)
            {
                toplevel.inhibit_system_shortcuts(None::<&gdk::Event>);
            }
        }
    });
    let closed = end.clone();
    ui.connect_closed(move |_| closed());

    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed({
        let (keys, review) = (Rc::clone(keys), Rc::clone(review));
        let row = ui.capture.downgrade();
        move |controller, key, code, state| {
            if !listening.get() {
                return glib::Propagation::Proceed;
            }
            let event = controller.current_event();
            let event = event.and_then(|event| event.downcast::<gdk::KeyEvent>().ok());
            if event.as_ref().is_some_and(gdk::KeyEvent::is_modifier) {
                return glib::Propagation::Stop;
            }
            let state = state & gtk::accelerator_get_default_mod_mask();
            match key {
                gdk::Key::Escape if state.is_empty() => {}
                gdk::Key::BackSpace if state.is_empty() => keys.borrow_mut().clear(),
                _ => {
                    let display = controller.widget().map(|widget| widget.display());
                    let symbols = display.and_then(|display| display.map_keycode(code));
                    let layout = event.map_or(0, |event| event.layout());
                    let key = plain(&symbols.unwrap_or_default(), layout as i32).unwrap_or(key);
                    let new = pressed(key, state).filter(|keys| !blocks_typing(keys));
                    let Some(new) = new else {
                        if let Some(row) = row.upgrade() {
                            row.set_subtitle(&gettext("Add Super, Ctrl or Alt"));
                        }
                        return glib::Propagation::Stop;
                    };
                    *keys.borrow_mut() = new;
                }
            }
            end();
            review();
            glib::Propagation::Stop
        }
    });
    ui.add_controller(controller);
}

#[cfg(test)]
#[path = "../../tests/unit/pages/shortcuts.rs"]
mod tests;
