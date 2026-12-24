use std::cell::{Cell, OnceCell, Ref, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_compositors::client::{CompositorProvider, CompositorState, Handle};
use glimpse_compositors::contract::{Capability, Error, setting};
use glimpse_compositors::model::{
    Output as Monitor, Run, Setting, SettingChanges, Settings, Shortcut,
};
use glimpse_compositors::shortcuts::same;
use glimpse_dbus::PENDING;

use crate::cli;
use crate::live;
use crate::pages::{Output, displays};
use crate::ui::ui;

type Listener = Rc<dyn Fn(&Rc<Compositor>)>;

ui!(IncludeDialog: adw::Dialog = "include" {
    first: adw::ActionRow,
    copy_first: gtk4::Button,
    last: adw::ActionRow,
    copy_last: gtk4::Button,
    recheck: adw::ButtonRow,
});

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Reading {
    #[default]
    Waiting,
    Missing,
    Unsupported(String),
    Broken,
    Ready,
}

#[derive(Default)]
struct State {
    link: Link,
    reading: Reading,
    settings: Settings,
    shortcuts: Vec<Shortcut>,
    saving: usize,
    outputs_included: Option<bool>,
    sent: SettingChanges,
    queued: SettingChanges,
}

pub struct Compositor {
    live: bool,
    handle: RefCell<Option<Handle>>,
    state: RefCell<State>,
    busy: Cell<bool>,
    quiet: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
    dialog: OnceCell<IncludeDialog>,
    output: relm4::Sender<Output>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Link {
    pub name: String,
    pub settings: bool,
    pub layout: bool,
    pub outputs: Vec<Monitor>,
    pub pending_until: u64,
    pub unavailable: Option<String>,
}

impl From<&CompositorState> for Link {
    fn from(state: &CompositorState) -> Self {
        Self {
            name: state.name.clone(),
            settings: state.capabilities.contains(&Capability::Settings),
            layout: state.capabilities.contains(&Capability::OutputLayout),
            outputs: state.outputs.clone(),
            pending_until: state.outputs_pending_until,
            unavailable: state.unavailable.clone(),
        }
    }
}

impl Link {
    pub fn reading(&self, supported: bool) -> Reading {
        match self.unavailable.as_deref() {
            Some(PENDING) => Reading::Waiting,
            Some(_) => Reading::Missing,
            None if self.name.is_empty() => Reading::Waiting,
            None if supported => Reading::Ready,
            None => Reading::Unsupported(self.name.clone()),
        }
    }
}

fn outdated() -> String {
    gettext("The compositor service is older than this app. Log out and in again to update it")
}

async fn follow(links: relm4::Sender<(Handle, Link)>) -> zbus::Result<()> {
    let provider = CompositorProvider::start(live::session().await?);
    let handle = Handle(provider.handle());
    let mut sent = None;
    live::each(handle.subscribe(), |state| {
        let link = Link::from(state);
        if sent.as_ref() == Some(&link) {
            return true;
        }
        sent = Some(link.clone());
        links.send((handle.clone(), link)).is_ok()
    })
    .await;
    Ok(())
}

impl Compositor {
    pub fn open(output: &relm4::Sender<Output>) -> Rc<Self> {
        Self::new(true, State::default(), output)
    }

    pub fn sample(compositor: cli::Compositor, output: &relm4::Sender<Output>) -> Rc<Self> {
        let name = match compositor {
            cli::Compositor::Niri => "niri",
            cli::Compositor::Hyprland => "hyprland",
        };
        let link = Link {
            name: name.to_owned(),
            settings: name == "niri",
            layout: name == "niri",
            outputs: displays::sample_outputs(),
            ..Link::default()
        };
        let state = State {
            reading: link.reading(link.settings),
            link,
            settings: sample(),
            shortcuts: sample_shortcuts(),
            outputs_included: Some(false),
            ..State::default()
        };
        Self::new(false, state, output)
    }

    fn new(live: bool, state: State, output: &relm4::Sender<Output>) -> Rc<Self> {
        Rc::new(Self {
            live,
            handle: RefCell::default(),
            state: RefCell::new(state),
            busy: Cell::default(),
            quiet: Cell::default(),
            listeners: RefCell::default(),
            dialog: OnceCell::new(),
            output: output.clone(),
        })
    }

    pub fn start(self: &Rc<Self>) {
        let (links, received) = relm4::channel();
        live::spawn("the compositor", follow(links));
        let this = Rc::clone(self);
        relm4::spawn_local(async move {
            while let Some((handle, link)) = received.recv().await {
                this.linked(Some(handle), link);
            }
            let unavailable = Some("the provider cannot be followed".to_owned());
            this.linked(
                None,
                Link {
                    unavailable,
                    ..Link::default()
                },
            );
        });
    }

    pub fn linked(self: &Rc<Self>, handle: Option<Handle>, link: Link) {
        self.handle.replace(handle);
        let reading = link.reading(link.settings);
        let before = std::mem::replace(&mut self.state.borrow_mut().link, link);
        let ready = reading == Reading::Ready;
        if !ready {
            self.state.borrow_mut().reading = reading;
        }
        self.show();
        if ready && before.reading(before.settings) != Reading::Ready {
            self.refresh();
        }
    }

    pub fn handle(&self) -> Option<Handle> {
        self.handle.borrow().clone()
    }

    pub fn link(&self) -> Link {
        self.state.borrow().link.clone()
    }

    pub fn refresh(self: &Rc<Self>) {
        let this = Rc::clone(self);
        relm4::spawn_local(async move {
            this.ask().await;
            this.show();
        });
    }

    async fn ask(&self) {
        let (Some(handle), link) = (self.handle(), self.link()) else {
            return;
        };
        if link.reading(link.settings) != Reading::Ready {
            return;
        }
        let answers = relm4::spawn(async move {
            (
                handle.settings().await,
                handle.shortcuts().await,
                handle.outputs_included().await,
            )
        });
        let Ok((settings, shortcuts, outputs)) = answers.await else {
            return;
        };
        let state = &mut *self.state.borrow_mut();
        match settings {
            Ok(settings) => {
                state.settings = settings;
                state.reading = Reading::Ready;
            }
            Err(error) => {
                tracing::warn!(%error, "cannot read the compositor's settings");
                state.reading = match error {
                    Error::Failed(_) => Reading::Broken,
                    _ => Reading::Missing,
                };
            }
        }
        if state.saving == 0
            && let Ok(shortcuts) = shortcuts
        {
            state.shortcuts = shortcuts;
        }
        state.outputs_included = outputs.ok();
    }

    pub fn connect_changed(self: &Rc<Self>, changed: impl Fn(&Rc<Self>) + 'static) {
        self.quietly(|| changed(self));
        self.listeners.borrow_mut().push(Rc::new(changed));
    }

    fn quietly(&self, show: impl FnOnce()) {
        let before = self.quiet.replace(true);
        show();
        self.quiet.set(before);
    }

    fn show(self: &Rc<Self>) {
        let listeners = self.listeners.borrow().clone();
        self.quietly(|| {
            for listener in listeners {
                listener(self);
            }
        });
    }

    pub fn shortcuts(&self) -> Ref<'_, Vec<Shortcut>> {
        Ref::map(self.state.borrow(), |state| &state.shortcuts)
    }

    pub fn ready(&self) -> bool {
        let state = self.state.borrow();
        state.reading == Reading::Ready && state.settings.included
    }

    pub fn fixed(&self, name: &str) -> bool {
        let state = self.state.borrow();
        state.settings.fixed.iter().any(|fixed| fixed == name)
    }

    pub fn changed(&self, name: &str) -> bool {
        let state = self.state.borrow();
        state.settings.changed.iter().any(|changed| changed == name)
    }

    pub fn value(&self, name: &str) -> Option<Setting> {
        let state = self.state.borrow();
        let asked = state.queued.get(name).or_else(|| state.sent.get(name));
        let asked = asked.cloned().flatten();
        asked.or_else(|| state.settings.values.get(name).cloned())
    }

    pub fn text(&self, name: &str) -> String {
        match self.value(name) {
            Some(Setting::Text(text)) => text,
            _ => String::new(),
        }
    }

    pub fn set(self: &Rc<Self>, name: &str, value: Option<Setting>) {
        if self.quiet.get() || !self.ready() || self.asked(name, &value) {
            return;
        }
        if !self.live {
            self.pretend(name, value);
            return;
        }
        let queued = (name.to_owned(), value);
        self.state.borrow_mut().queued.extend([queued]);
        if self.busy.replace(true) {
            return;
        }
        let this = Rc::clone(self);
        relm4::spawn_local(async move {
            while this.send().await {}
            this.busy.set(false);
            this.show();
        });
    }

    fn asked(&self, name: &str, value: &Option<Setting>) -> bool {
        let state = self.state.borrow();
        match state.queued.get(name).or_else(|| state.sent.get(name)) {
            Some(asked) => asked == value,
            None => value.is_some() && state.settings.values.get(name) == value.as_ref(),
        }
    }

    async fn send(&self) -> bool {
        let handle = self.handle.borrow().clone();
        let changes = std::mem::take(&mut self.state.borrow_mut().queued);
        let (Some(handle), false) = (handle, changes.is_empty()) else {
            return false;
        };
        self.state.borrow_mut().sent = changes.clone();
        let saved = relm4::spawn(async move { handle.set_settings(changes).await });
        if let Ok(Err(error)) = saved.await {
            tracing::warn!(%error, "the setting was not saved");
            self.state.borrow_mut().queued.clear();
            self.fail();
        }
        self.ask().await;
        self.state.borrow_mut().sent.clear();
        true
    }

    fn fail(&self) {
        let title = gettext("The setting was not saved");
        let _ = self.output.send(Output::Toast(title));
    }

    fn pretend(self: &Rc<Self>, name: &str, value: Option<Setting>) {
        {
            let settings = &mut self.state.borrow_mut().settings;
            settings.changed.retain(|changed| changed != name);
            let default = sample().values.remove(name);
            if value.is_some() && value != default {
                settings.changed.push(name.to_owned());
            }
            if let Some(value) = value.or(default) {
                settings.values.insert(name.to_owned(), value);
            }
        }
        self.show();
    }

    pub fn save_shortcuts(
        self: &Rc<Self>,
        shortcuts: Vec<Shortcut>,
        done: impl FnOnce(bool) + 'static,
    ) {
        {
            let state = &mut *self.state.borrow_mut();
            if !self.live {
                state.shortcuts = sample_shortcuts();
            }
            let new = |held: &Shortcut| shortcuts.iter().any(|new| same(&new.keys, &held.keys));
            state.shortcuts.retain(|held| !held.saved && !new(held));
            state.shortcuts.extend(shortcuts.iter().cloned());
        }
        self.show();
        let handle = self.handle.borrow().clone();
        let Some(handle) = handle else {
            return done(!self.live);
        };
        self.state.borrow_mut().saving += 1;
        let this = Rc::clone(self);
        relm4::spawn_local(async move {
            let saved = relm4::spawn(async move { handle.set_shortcuts(&shortcuts).await });
            let saved = saved.await.is_ok_and(|saved| {
                saved
                    .inspect_err(|error| tracing::warn!(%error, "the shortcuts were not saved"))
                    .is_ok()
            });
            this.state.borrow_mut().saving -= 1;
            if !saved {
                this.fail();
            }
            this.ask().await;
            this.show();
            done(saved);
        });
    }

    pub fn notice(&self) -> Option<(String, bool)> {
        let state = self.state.borrow();
        let text = match &state.reading {
            Reading::Waiting => return None,
            Reading::Missing => gettext("The compositor service is not running"),
            Reading::Unsupported(name) if name == "hyprland" => {
                gettext("Not available on Hyprland yet")
            }
            Reading::Unsupported(name) if name == "niri" => outdated(),
            Reading::Unsupported(_) => gettext("Not available with this compositor"),
            Reading::Broken => gettext("niri’s configuration has an error"),
            Reading::Ready if state.settings.included => return None,
            Reading::Ready => gettext("Add a line to config.kdl to change these settings"),
        };
        Some((text, state.reading == Reading::Ready))
    }

    pub fn outputs_notice(&self) -> Option<String> {
        let state = self.state.borrow();
        match state.link.reading(state.link.layout) {
            Reading::Missing => Some(gettext("The display service is not running")),
            Reading::Unsupported(name) if name == "hyprland" => Some(gettext(
                "Display settings are not available on Hyprland yet",
            )),
            Reading::Unsupported(name) if name == "niri" => Some(outdated()),
            Reading::Ready if state.outputs_included == Some(false) => {
                Some(gettext("Display changes last until you log out"))
            }
            _ => None,
        }
    }

    pub fn banner(self: &Rc<Self>) -> adw::Banner {
        let banner = adw::Banner::new("");
        let this = Rc::clone(self);
        banner.connect_button_clicked(move |banner| this.set_up(banner));
        let shown = banner.clone();
        self.connect_changed(move |compositor| {
            let notice = compositor.notice();
            shown.set_revealed(notice.is_some());
            if let Some((title, setup)) = notice {
                shown.set_title(&title);
                shown.set_button_label(setup.then(|| gettext("Set Up…")).as_deref());
            }
        });
        banner
    }

    pub fn set_up(self: &Rc<Self>, parent: &impl IsA<gtk4::Widget>) {
        let dialog = self.dialog.get_or_init(|| self.include_dialog());
        dialog.present(Some(parent));
    }

    fn include_dialog(self: &Rc<Self>) -> IncludeDialog {
        let ui = <IncludeDialog as relm4::WidgetTemplate>::init(());
        for (row, copy) in [(&ui.first, &ui.copy_first), (&ui.last, &ui.copy_last)] {
            let (line, output) = (row.title(), self.output.clone());
            copy.connect_clicked(move |copy| {
                copy.clipboard().set_text(&line);
                let _ = output.send(Output::Toast(gettext("Copied")));
            });
        }
        let this = Rc::clone(self);
        ui.recheck.connect_activated(move |_| match this.live {
            true => this.refresh(),
            false => {
                this.state.borrow_mut().outputs_included = Some(true);
                this.show();
            }
        });
        let (first, last) = (ui.first.clone(), ui.last.clone());
        self.connect_changed(move |compositor| {
            let state = compositor.state.borrow();
            first.set_subtitle(&match state.outputs_included {
                Some(true) => gettext("Found"),
                _ => gettext("Not found at the start of the file"),
            });
            last.set_subtitle(&match state.settings.included {
                true => gettext("Found"),
                false => gettext("Not found at the end of the file"),
            });
        });
        ui
    }
}

fn sample_shortcuts() -> Vec<Shortcut> {
    let shortcut = |keys: &str, title: Option<&str>, run, saved| Shortcut {
        keys: keys.to_owned(),
        title: title.map(str::to_owned),
        run,
        saved,
    };
    let action = |keys, action: &str| shortcut(keys, None, Run::Compositor(action.into()), false);
    let program = |keys, words: &str, saved| {
        let words = words.split(' ').map(str::to_owned).collect();
        shortcut(keys, None, Run::Program(words), saved)
    };
    vec![
        action("Super+BackSpace", "close-window"),
        action("Super+O", "toggle-overview"),
        action("Super+Left", "focus-column-left"),
        action("Super+Right", "focus-column-right"),
        action("Shift+Super+Left", "move-column-left"),
        action("Shift+Super+Right", "move-column-right"),
        action("Super+WheelScrollDown", "focus-workspace-down"),
        program("Super+E", "nautilus", false),
        program("Super+Escape", "loginctl lock-session", false),
        program("Shift+Super+S", "glimpse-shot --region", true),
        program("Super+F10", "glimpsectl panel toggle", true),
        shortcut(
            "Super+Return",
            Some("Terminal"),
            Run::Shell("ghostty".to_owned()),
            true,
        ),
    ]
}

fn sample() -> Settings {
    let flag = |name: &str, on| (name.to_owned(), Setting::Flag(on));
    let number = |name: &str, number| (name.to_owned(), Setting::Number(number));
    let text = |name: &str, text: &str| (name.to_owned(), Setting::Text(text.to_owned()));
    Settings {
        values: [
            text(setting::KEYBOARD_LAYOUTS, "us,pl"),
            text(setting::KEYBOARD_OPTIONS, "grp:win_space_toggle"),
            number(setting::KEYBOARD_REPEAT_DELAY, 600.0),
            number(setting::KEYBOARD_REPEAT_RATE, 25.0),
            flag(setting::KEYBOARD_NUM_LOCK, true),
            flag(setting::MOUSE_LEFT_HANDED, false),
            number(setting::MOUSE_SPEED, 0.0),
            flag(setting::MOUSE_ACCELERATION, true),
            flag(setting::MOUSE_NATURAL_SCROLL, false),
            number(setting::MOUSE_SCROLL_SPEED, 1.0),
            flag(setting::TOUCHPAD_ENABLED, true),
            flag(setting::TOUCHPAD_OFF_WHILE_TYPING, true),
            flag(setting::TOUCHPAD_OFF_WITH_MOUSE, false),
            number(setting::TOUCHPAD_SPEED, 0.0),
            flag(setting::TOUCHPAD_TAP, true),
            flag(setting::TOUCHPAD_TAP_DRAG, true),
            text(setting::TOUCHPAD_CLICK, ""),
            text(setting::TOUCHPAD_SCROLL, ""),
            flag(setting::TOUCHPAD_NATURAL_SCROLL, true),
            flag(setting::POINTER_FOCUS_FOLLOWS, false),
            flag(setting::POINTER_FOLLOWS_FOCUS, false),
            number(setting::POINTER_HIDE_AFTER, 0.0),
            flag(setting::POINTER_HIDE_WHILE_TYPING, false),
            text(setting::POINTER_THEME, "Adwaita"),
            number(setting::POINTER_SIZE, 24.0),
        ]
        .into(),
        included: true,
        ..Settings::default()
    }
}

#[cfg(test)]
impl Compositor {
    pub fn pretend_ready(self: &Rc<Self>) {
        self.state.borrow_mut().settings = sample();
        self.state.borrow_mut().reading = Reading::Ready;
        self.show();
    }
}

#[cfg(test)]
#[path = "../tests/unit/compositor.rs"]
mod tests;
