use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_services::{
    Audio, AudioApp, AudioAppId, AudioCard, AudioCardProfile, AudioDevice, AudioDeviceId,
    AudioDirection, AudioError, AudioHandle, AudioRole, AudioSide, AudioState, ServiceState,
};
use gtk4::gio;
use relm4::prelude::*;

use super::{Output, later, offer};
use crate::bind::Bindings;
use crate::item::{Event, Item, List, NORMAL, Port, speaker};
use crate::live::{Latest, SETTLE, follow};
use crate::ui::ui;

const BOOSTED: f64 = 150.0;
const SCHEMA: &str = "org.gnome.desktop.sound";
const BOOST: &str = "allow-volume-above-100-percent";

ui!(View: adw::ToolbarView = "sound" {
    unavailable: adw::Banner,
    content: adw::PreferencesPage,
    no_output: adw::ActionRow,
    output: adw::ComboRow,
    profile: adw::ComboRow,
    volume_row: adw::ActionRow,
    volume: gtk::Scale,
    mute: gtk::ToggleButton,
    balance_row: adw::ActionRow,
    balance: gtk::Scale,
    test: adw::ActionRow,
    no_input: adw::ActionRow,
    input: adw::ComboRow,
    gain_row: adw::ActionRow,
    gain: gtk::Scale,
    input_mute: gtk::ToggleButton,
    level_row: adw::ActionRow,
    level: gtk::LevelBar,
    apps_count: gtk::Label,
    boost: adw::SwitchRow,
    apps: adw::PreferencesGroup,
});

ui!(TestDialog: adw::Dialog = "sound_test" { left: gtk::Button, right: gtk::Button });

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Volume(AudioDirection, AudioDeviceId),
    Balance(AudioDeviceId),
    App(AudioAppId),
}

pub struct Sound {
    view: View,
    live: bool,
    shown: bool,
    started: bool,
    handle: Option<AudioHandle>,
    health: ServiceState,
    state: AudioState,
    card: Option<u32>,
    latest: Latest<Target, i32>,
    meter: Option<(AudioDeviceId, relm4::JoinHandle<()>)>,
    settings: Option<gio::Settings>,
    boost: bool,
    list: List,
    quiet: Rc<Cell<bool>>,
}

pub enum Input {
    Shown(bool),
    State(AudioHandle, AudioState, ServiceState),
    Refresh,
    Default(AudioDirection, u32),
    Profile(u32),
    Volume(AudioDirection, f64),
    Balance(f64),
    Mute(AudioDirection, bool),
    Level(f32),
    Boost(bool),
    App(Event),
    Done(Target, bool),
    Test,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

fn boost_setting() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    schema
        .has_key(BOOST)
        .then(|| gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
}

fn sample() -> AudioState {
    let device = |name: &str, volume, default| AudioDevice {
        id: AudioDeviceId::new(name),
        index: 0,
        name: name.to_owned(),
        port: None,
        icon_name: None,
        form_factor: None,
        volume,
        muted: false,
        default,
        card: Some(0),
        balance: Some(0),
    };
    let app = |name: &str, volume, muted| AudioApp {
        id: AudioAppId::new(name),
        name: name.to_owned(),
        icon_name: None,
        app_id: None,
        binary: None,
        playback: Some(AudioRole {
            volume,
            muted,
            adjustable: true,
            device: AudioDeviceId::new("Speakers"),
            corked: false,
            streams: Vec::new(),
        }),
        capture: None,
    };
    let profile = |name: String| AudioCardProfile {
        id: name.clone(),
        name,
    };
    AudioState {
        outputs: vec![
            device("Speakers", 62, true),
            device("Headphones", 35, false),
            device("Desk Display", 50, false),
        ],
        inputs: vec![
            device("Internal Microphone", 48, true),
            device("Headset", 70, false),
        ],
        apps: vec![app("Firefox", 80, false), app("Spotify", 55, true)],
        cards: vec![AudioCard {
            index: 0,
            active: Some(gettext("Analog Stereo")),
            profiles: vec![
                profile(gettext("Analog Stereo")),
                profile(gettext("Digital Stereo (HDMI)")),
            ],
        }],
    }
}

#[relm4::component(pub)]
impl SimpleComponent for Sound {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            connect_map => Input::Shown(true),
            connect_unmap => Input::Shown(false),
            #[template_child]
            unavailable {
                #[watch]
                set_revealed: matches!(
                    model.health,
                    ServiceState::Degraded { .. } | ServiceState::Stopped { .. }
                ),
            },
            #[template_child]
            content {
                #[watch]
                set_sensitive: model.health == ServiceState::Running,
            },
            #[template_child]
            test {
                connect_activated => Input::Test,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let mut model = Sound {
            view: root.clone(),
            live,
            shown: false,
            started: false,
            handle: None,
            health: match live {
                true => ServiceState::Starting,
                false => ServiceState::Running,
            },
            state: match live {
                true => AudioState::default(),
                false => sample(),
            },
            card: None,
            latest: Latest::default(),
            meter: None,
            settings: live.then(boost_setting).flatten(),
            boost: !live,
            list: List::new(&root.apps, sender.input_sender(), Input::App),
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        model.connect(&sender);
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        let listen = matches!(
            message,
            Input::Shown(_) | Input::State(..) | Input::Default(..)
        );
        match message {
            Input::Level(level) => {
                self.view.level.set_value(level.into());
                return;
            }
            Input::Shown(shown) => {
                self.shown = shown;
                if shown && self.live && !self.started {
                    self.started = true;
                    let input = sender.input_sender().clone();
                    follow::<Audio>(
                        glimpse_config::Config::default(),
                        |_| (),
                        move |handle, state, health| {
                            input.send(Input::State(handle, state, health)).is_ok()
                        },
                    );
                }
            }
            Input::State(handle, state, health) => {
                self.handle = Some(handle);
                self.state = state;
                self.health = health;
            }
            Input::Refresh => {
                if let Some(handle) = &self.handle {
                    self.state = handle.snapshot();
                }
            }
            Input::Default(direction, at) => {
                if let Some(device) = self.state.devices(direction).get(at as usize) {
                    self.choose(direction, device.id.clone(), &sender);
                }
            }
            Input::Profile(at) => self.configure(at as usize, &sender),
            Input::Volume(direction, volume) => {
                if let Some(id) = self.current(direction) {
                    self.slide(Target::Volume(direction, id), volume, &sender);
                }
            }
            Input::Balance(balance) => {
                if let Some(id) = self.current(AudioDirection::Output) {
                    self.slide(Target::Balance(id), balance * 100.0, &sender);
                }
            }
            Input::App(Event::Volume(at, volume)) => {
                if let Some(id) = self.playing().get(at).map(|(id, _, _)| id.clone()) {
                    self.slide(Target::App(id), volume, &sender);
                }
            }
            Input::Mute(direction, muted) => self.mute(direction, muted, &sender),
            Input::App(Event::Mute(at, muted)) => {
                if let Some(id) = self.playing().get(at).map(|(id, _, _)| id.clone()) {
                    self.mute_app(id, muted, &sender);
                }
            }
            Input::App(_) => {}
            Input::Boost(on) => match &self.settings {
                Some(settings) => {
                    let _ = settings.set_boolean(BOOST, on);
                }
                None => self.boost = on,
            },
            Input::Done(target, accepted) => {
                match self.latest.done(&target, accepted, Instant::now()) {
                    Some(value) => self.send(target, value, &sender),
                    None if accepted => {
                        later(
                            SETTLE.as_millis() as u64 + 50,
                            sender.input_sender(),
                            Input::Refresh,
                        );
                    }
                    None => {}
                }
            }
            Input::Test => self.test(&sender),
        }
        self.render();
        if listen {
            self.listen(&sender);
        }
    }
}

impl Sound {
    fn connect(&self, sender: &ComponentSender<Self>) {
        use AudioDirection::{Input as Source, Output as Sink};
        let view = &self.view;
        let send = {
            let (quiet, input) = (Rc::clone(&self.quiet), sender.input_sender().clone());
            move |message: Input| {
                if !quiet.get() {
                    let _ = input.send(message);
                }
            }
        };
        for (row, direction) in [(&view.output, Sink), (&view.input, Source)] {
            let send = send.clone();
            row.connect_selected_notify(move |row| {
                send(Input::Default(direction, row.selected()));
            });
        }
        for (scale, direction) in [(&view.volume, Sink), (&view.gain, Source)] {
            let send = send.clone();
            scale.connect_value_changed(move |scale| {
                send(Input::Volume(direction, scale.value()));
            });
        }
        for (button, direction) in [(&view.mute, Sink), (&view.input_mute, Source)] {
            let send = send.clone();
            button.connect_toggled(move |button| {
                send(Input::Mute(direction, button.is_active()));
            });
        }
        let changed = send.clone();
        view.profile.connect_selected_notify(move |row| {
            changed(Input::Profile(row.selected()));
        });
        let changed = send.clone();
        view.balance.connect_value_changed(move |scale| {
            changed(Input::Balance(scale.value()));
        });
        view.boost.connect_active_notify(move |row| {
            send(Input::Boost(row.is_active()));
        });
        view.boost
            .set_visible(!self.live || self.settings.is_some());
        if let Some(settings) = &self.settings {
            view.boost.set_sensitive(settings.is_writable(BOOST));
            let input = sender.input_sender().clone();
            settings.connect_changed(Some(BOOST), move |_, _| {
                let _ = input.send(Input::Refresh);
            });
        }
    }

    fn device(&self, direction: AudioDirection) -> Option<&AudioDevice> {
        self.state
            .devices(direction)
            .iter()
            .find(|device| device.default)
    }

    fn current(&self, direction: AudioDirection) -> Option<AudioDeviceId> {
        self.device(direction).map(|device| device.id.clone())
    }

    fn playing(&self) -> Vec<(AudioAppId, String, AudioRole)> {
        self.state
            .apps
            .iter()
            .filter_map(|app| {
                let role = app.playback.clone()?;
                Some((app.id.clone(), app.name.clone(), role))
            })
            .collect()
    }

    fn ask(
        &self,
        sender: &ComponentSender<Self>,
        failed: String,
        work: impl Future<Output = Result<(), AudioError>> + Send + 'static,
    ) {
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        relm4::spawn(async move {
            match work.await {
                Ok(()) => tokio::time::sleep(SETTLE).await,
                Err(error) => {
                    tracing::warn!(%error, "the sound setting was refused");
                    let _ = output.send(Output::Toast(failed));
                }
            }
            let _ = input.send(Input::Refresh);
        });
    }

    fn choose(
        &mut self,
        direction: AudioDirection,
        id: AudioDeviceId,
        sender: &ComponentSender<Self>,
    ) {
        let devices = match direction {
            AudioDirection::Output => &mut self.state.outputs,
            AudioDirection::Input => &mut self.state.inputs,
        };
        for device in devices {
            device.default = device.id == id;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let failed = match direction {
            AudioDirection::Output => gettext("The output device was not changed"),
            AudioDirection::Input => gettext("The input device was not changed"),
        };
        self.ask(sender, failed, async move {
            handle.set_default(direction, id).await
        });
    }

    fn configure(&mut self, at: usize, sender: &ComponentSender<Self>) {
        let card = self.card;
        let Some(card) = self
            .state
            .cards
            .iter_mut()
            .find(|held| Some(held.index) == card)
        else {
            return;
        };
        let Some(profile) = card.profiles.get(at).map(|profile| profile.id.clone()) else {
            return;
        };
        card.active = Some(profile.clone());
        let index = card.index;
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let failed = gettext("The configuration was not changed");
        self.ask(sender, failed, async move {
            handle.set_card_profile(index, profile).await
        });
    }

    fn mute(&mut self, direction: AudioDirection, muted: bool, sender: &ComponentSender<Self>) {
        let Some(id) = self.current(direction) else {
            return;
        };
        let target = Target::Volume(direction, id.clone());
        self.pretend(&target, |_, held| *held = muted);
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let failed = gettext("The sound was not muted or unmuted");
        self.ask(sender, failed, async move {
            handle.set_device_muted(direction, id, muted).await
        });
    }

    fn mute_app(&mut self, id: AudioAppId, muted: bool, sender: &ComponentSender<Self>) {
        self.pretend(&Target::App(id.clone()), |_, held| *held = muted);
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let failed = gettext("The sound was not muted or unmuted");
        self.ask(sender, failed, async move {
            handle
                .set_app_muted(AudioDirection::Output, id, muted)
                .await
        });
    }

    fn pretend(&mut self, target: &Target, change: impl FnOnce(&mut u32, &mut bool)) {
        let devices = match target {
            Target::Volume(AudioDirection::Input, _) => &mut self.state.inputs,
            _ => &mut self.state.outputs,
        };
        match target {
            Target::Volume(_, id) | Target::Balance(id) => {
                if let Some(device) = devices.iter_mut().find(|device| device.id == *id) {
                    change(&mut device.volume, &mut device.muted);
                }
            }
            Target::App(id) => {
                let app = self.state.apps.iter_mut().find(|app| app.id == *id);
                if let Some(role) = app.and_then(|app| app.playback.as_mut()) {
                    change(&mut role.volume, &mut role.muted);
                }
            }
        }
    }

    fn slide(&mut self, target: Target, value: f64, sender: &ComponentSender<Self>) {
        let value = value.round() as i32;
        if let Some(value) = self.latest.push(target.clone(), value) {
            self.send(target, value, sender);
        }
    }

    fn send(&mut self, target: Target, value: i32, sender: &ComponentSender<Self>) {
        let input = sender.input_sender().clone();
        let Some(handle) = self.handle.clone() else {
            match &target {
                Target::Balance(id) => {
                    let device = self.state.outputs.iter_mut().find(|held| held.id == *id);
                    if let Some(device) = device {
                        device.balance = Some(value as i8);
                    }
                }
                _ => self.pretend(&target, |volume, muted| {
                    (*volume, *muted) = (value.unsigned_abs(), false);
                }),
            }
            let _ = input.send(Input::Done(target, true));
            return;
        };
        let muted = match &target {
            Target::Volume(direction, _) => {
                self.device(*direction).is_some_and(|device| device.muted)
            }
            Target::App(id) => self
                .playing()
                .iter()
                .any(|(held, _, role)| held == id && role.muted),
            Target::Balance(_) => false,
        };
        let output = sender.output_sender().clone();
        relm4::spawn(async move {
            let percent = value.unsigned_abs();
            let answer = match target.clone() {
                Target::Volume(direction, id) => {
                    let moved = handle.set_device_volume(direction, id.clone(), percent);
                    match moved.await {
                        Ok(()) if muted => handle.set_device_muted(direction, id, false).await,
                        answer => answer,
                    }
                }
                Target::App(id) => {
                    let direction = AudioDirection::Output;
                    let moved = handle.set_app_volume(direction, id.clone(), percent);
                    match moved.await {
                        Ok(()) if muted => handle.set_app_muted(direction, id, false).await,
                        answer => answer,
                    }
                }
                Target::Balance(id) => handle.set_balance(id, value as i8).await,
            };
            if let Err(error) = &answer {
                tracing::warn!(%error, "the sound setting was refused");
                let failed = match target {
                    Target::Balance(_) => gettext("The balance was not changed"),
                    _ => gettext("The volume was not changed"),
                };
                let _ = output.send(Output::Toast(failed));
            }
            let _ = input.send(Input::Done(target, answer.is_ok()));
        });
    }

    fn listen(&mut self, sender: &ComponentSender<Self>) {
        let running = self.shown && self.health == ServiceState::Running;
        let wanted = running
            .then(|| self.current(AudioDirection::Input))
            .flatten();
        let held = self.meter.as_ref().filter(|(_, task)| !task.is_finished());
        if held.map(|(id, _)| id) == wanted.as_ref() {
            return;
        }
        if let Some((_, task)) = self.meter.take() {
            task.abort();
            self.view.level.set_value(0.0);
        }
        let (Some(id), Some(handle)) = (wanted, self.handle.clone()) else {
            return;
        };
        let (source, input) = (id.clone(), sender.input_sender().clone());
        let task = relm4::spawn(async move {
            let mut levels = match handle.meter(source).await {
                Ok(levels) => levels,
                Err(error) => {
                    tracing::warn!(%error, "cannot read the input level");
                    return;
                }
            };
            while levels.changed().await.is_ok() {
                let level = *levels.borrow_and_update();
                if input.send(Input::Level(level)).is_err() {
                    return;
                }
            }
            let _ = input.send(Input::Level(0.0));
        });
        self.meter = Some((id, task));
    }

    fn port(&mut self, direction: AudioDirection) -> Option<Port> {
        let device = self.device(direction)?.clone();
        let target = Target::Volume(direction, device.id);
        let volume = self
            .latest
            .shown(&target, device.volume as i32, Instant::now());
        Some(Port {
            volume: volume.into(),
            muted: device.muted,
        })
    }

    fn render(&mut self) {
        self.quiet.set(true);
        let view = self.view.clone();
        let starting = self.health == ServiceState::Starting;
        if let Some(settings) = &self.settings {
            self.boost = settings.boolean(BOOST);
        }
        view.boost.set_active(self.boost);
        for (row, none, direction) in [
            (&view.output, &view.no_output, AudioDirection::Output),
            (&view.input, &view.no_input, AudioDirection::Input),
        ] {
            let devices = self.state.devices(direction);
            let names: Vec<String> = devices
                .iter()
                .map(|device| match &device.port {
                    Some(port) => format!("{port} – {}", device.name),
                    None => device.name.clone(),
                })
                .map(|name| glimpse_utils::clean(&name, 120))
                .collect();
            offer(row, &names, devices.iter().position(|held| held.default));
            row.set_visible(starting || names.len() > 1);
            none.set_visible(names.is_empty() && self.health == ServiceState::Running);
        }

        let output = self.port(AudioDirection::Output);
        view.volume_row.set_visible(starting || output.is_some());
        if let Some(port) = output {
            let top = if self.boost { BOOSTED } else { NORMAL };
            view.volume.adjustment().set_upper(top.max(port.volume));
            view.volume.set_value(port.volume);
            view.mute.set_active(port.muted);
            view.mute.set_icon_name(speaker(port));
        }
        let balance = self.device(AudioDirection::Output).and_then(|device| {
            let balance = device.balance?;
            Some((Target::Balance(device.id.clone()), i32::from(balance)))
        });
        view.balance_row.set_visible(starting || balance.is_some());
        view.test.set_visible(starting || balance.is_some());
        if let Some((target, balance)) = balance {
            let balance = self.latest.shown(&target, balance, Instant::now());
            view.balance.set_value(f64::from(balance) / 100.0);
        }
        self.card = self
            .device(AudioDirection::Output)
            .map_or(self.card, |device| device.card);
        let card = self
            .state
            .cards
            .iter()
            .find(|card| Some(card.index) == self.card);
        let profiles = card.map_or(&[][..], |card| &card.profiles[..]);
        let names: Vec<String> = profiles
            .iter()
            .map(|profile| glimpse_utils::clean(&profile.name, 80))
            .collect();
        let active = card.and_then(|card| card.active.as_ref());
        let at = profiles
            .iter()
            .position(|profile| Some(&profile.id) == active);
        offer(&view.profile, &names, at);
        view.profile.set_visible(starting || names.len() > 1);

        let input = self.port(AudioDirection::Input);
        view.gain_row.set_visible(starting || input.is_some());
        view.level_row.set_visible(starting || input.is_some());
        if let Some(port) = input {
            view.gain.adjustment().set_upper(port.volume.max(NORMAL));
            view.gain.set_value(port.volume);
            view.input_mute.set_active(port.muted);
            view.input_mute.set_icon_name(match port.muted {
                true => "microphone-sensitivity-muted-symbolic",
                false => "audio-input-microphone-symbolic",
            });
            if !self.live {
                let level = if port.muted { 0.0 } else { port.volume };
                view.level.set_value(level / NORMAL * 0.7);
            }
        }
        self.quiet.set(false);

        let now = Instant::now();
        let items: Vec<Item> = self
            .playing()
            .into_iter()
            .map(|(id, name, role)| {
                let target = Target::App(id);
                let volume = self.latest.shown(&target, role.volume as i32, now);
                Item {
                    port: Some(Port {
                        volume: volume.into(),
                        muted: role.muted,
                    }),
                    sensitive: role.adjustable,
                    ..Item::new(glimpse_utils::clean(&name, 80))
                }
            })
            .collect();
        view.apps_count.set_label(&items.len().to_string());
        self.list.show(items);
    }

    fn test(&self, sender: &ComponentSender<Self>) {
        let ui = <TestDialog as relm4::WidgetTemplate>::init(());
        let buttons = [ui.left.downgrade(), ui.right.downgrade()];
        for (button, side, title) in [
            (
                &ui.left,
                AudioSide::Left,
                gettext("Playing on the left speaker"),
            ),
            (
                &ui.right,
                AudioSide::Right,
                gettext("Playing on the right speaker"),
            ),
        ] {
            let output = sender.output_sender().clone();
            let handle = self.handle.clone();
            let buttons = buttons.clone();
            button.connect_clicked(move |_| {
                let Some(handle) = handle.clone() else {
                    let _ = output.send(Output::Toast(title.clone()));
                    return;
                };
                let outputs = handle.snapshot().outputs;
                let Some(device) = outputs.into_iter().find(|device| device.default) else {
                    return;
                };
                let (output, buttons) = (output.clone(), buttons.clone());
                relm4::spawn_local(async move {
                    for button in buttons.iter().filter_map(|button| button.upgrade()) {
                        button.set_sensitive(false);
                    }
                    if let Err(error) = handle.play_test(device.id, side).await {
                        tracing::warn!(%error, "the test sound was not played");
                        let failed = gettext("The test sound was not played");
                        let _ = output.send(Output::Toast(failed));
                    }
                    for button in buttons.iter().filter_map(|button| button.upgrade()) {
                        button.set_sensitive(true);
                    }
                });
            });
        }
        ui.present(Some(&*self.view));
    }
}
