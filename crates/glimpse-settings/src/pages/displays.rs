mod monitor;
mod night_light;
mod sample;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use glimpse_compositors::contract::Error;
use glimpse_dbus::night_light::{NightLightProviderHandle, NightLightProviderState};
use glimpse_services::{
    Backlight, Brightness, BrightnessDependencies, BrightnessHandle, BrightnessKind,
    BrightnessSource, CompositeBacklight, DdcBacklight, SysfsBacklight,
};
use relm4::prelude::*;

use super::{Output, later, offer, open_filled};
use crate::arrangement::{Arrangement, Move, Tile, snap};
use crate::bind::Bindings;
use crate::compositor::{Compositor, Link, Reading};
use crate::identify;
use crate::item::{Event, Item, List};
use crate::live::{self, Latest, SETTLE, follow, on_first_map};
use crate::ui::ui;
use crate::widgets::DialogRow;
use monitor::{Display, displays, percent, rate, rects};
pub use sample::outputs as sample_outputs;

ui!(View: adw::ToolbarView = "displays" {
    cancel: gtk::Button,
    apply: gtk::Button,
    header: adw::HeaderBar,
    banner: adw::Banner,
    arrange: adw::PreferencesGroup,
    arrangement: adw::Bin,
    identify: gtk::Button,
    displays: adw::PreferencesGroup,
    night_value: DialogRow,
    detail: adw::Dialog,
    enabled: adw::SwitchRow,
    mode: adw::PreferencesGroup,
    light: adw::PreferencesGroup,
    orientation: adw::ComboRow,
    resolution: adw::ComboRow,
    refresh: adw::ComboRow,
    vrr: adw::SwitchRow,
    scale: adw::ComboRow,
    brightness: gtk::Scale,
    connector: adw::ActionRow,
    serial: adw::ActionRow,
    night_light_dialog: adw::Dialog,
    night_schedule: adw::ComboRow,
    night_from: adw::EntryRow,
    night_to: adw::EntryRow,
    night_tone: adw::PreferencesGroup,
    temperature_row: adw::ActionRow,
    temperature: gtk::Scale,
    fade: adw::SpinRow,
    night_preview: adw::ActionRow,
});

ui!(ConfirmDialog: adw::AlertDialog = "displays_confirm" {});

pub struct Displays {
    view: View,
    bindings: Rc<Bindings>,
    live: bool,
    state: Link,
    applied: Vec<Display>,
    draft: Vec<Display>,
    selected: usize,
    applying: bool,
    question: Option<adw::AlertDialog>,
    answered: u64,
    arrangement: Arrangement,
    list: List,
    lit: bool,
    lights: Option<BrightnessHandle>,
    sources: Vec<BrightnessSource>,
    latest: Latest<String, u32>,
    night: Option<NightLightProviderHandle>,
    can_preview: bool,
    preview: Option<relm4::JoinHandle<()>>,
    quiet: Rc<Cell<bool>>,
}

pub enum Input {
    Shown,
    State(Link),
    Moved(Move),
    List(Event),
    Edit(Edit),
    Cancel,
    Apply,
    Applied(Result<(), Error>),
    Tick,
    Answer(bool),
    Answered(bool, Result<(), Error>),
    Identify,
    SetUp,
    Lights(BrightnessHandle, Vec<BrightnessSource>),
    Brightness(f64),
    BrightnessSet(String, bool),
    BrightnessRead,
    NightLight(NightLightProviderHandle, Box<NightLightProviderState>),
    Preview,
    PreviewEnded,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    On(bool),
    Turn(u32),
    Resolution(u32),
    Rate(u32),
    Vrr(bool),
    Scale(u32),
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_millis() as u64
}

fn countdown(left: u32) -> String {
    ngettext(
        "The previous settings return in {seconds} second.",
        "The previous settings return in {seconds} seconds.",
        left,
    )
    .replace("{seconds}", &left.to_string())
}

#[relm4::component(pub)]
impl SimpleComponent for Displays {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            header {
                #[watch]
                set_show_end_title_buttons: !model.dirty(),
                #[watch]
                set_show_start_title_buttons: !model.dirty(),
                #[watch]
                set_show_back_button: !model.dirty(),
            },
            #[template_child]
            cancel {
                #[watch]
                set_visible: model.dirty(),
                connect_clicked => Input::Cancel,
            },
            #[template_child]
            apply {
                #[watch]
                set_visible: model.dirty(),
                #[watch]
                set_sensitive: !model.applying,
                connect_clicked => Input::Apply,
            },
            #[template_child]
            banner {
                #[watch]
                set_title: &model.compositor().outputs_notice().unwrap_or_default(),
                #[watch]
                set_button_label: model.ready().then(|| gettext("Set Up…")).as_deref(),
                #[watch]
                set_revealed: model.compositor().outputs_notice().is_some(),
                connect_button_clicked => Input::SetUp,
            },
            #[template_child]
            arrange {
                #[watch]
                set_visible: model.ready() && model.draft.len() > 1,
            },
            #[template_child]
            displays {
                #[watch]
                set_visible: model.ready(),
            },
            #[template_child]
            identify {
                connect_clicked => Input::Identify,
            },
            #[template_child]
            detail {
                connect_map => Input::Shown,
            },
            #[template_child]
            night_preview {
                #[watch]
                set_sensitive: model.can_preview && model.preview.is_none(),
                connect_activated => Input::Preview,
            },
            #[template_child]
            night_light_dialog {
                connect_closed => Input::PreviewEnded,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let sources = match live {
            true => Vec::new(),
            false => sample::sources(),
        };
        let input = sender.input_sender().clone();
        let arrangement = Arrangement::new(&root.arrangement, move |moved| {
            let _ = input.send(Input::Moved(moved));
        });
        let mut model = Displays {
            view: root.clone(),
            live,
            bindings,
            state: Link::default(),
            applied: Vec::new(),
            draft: Vec::new(),
            selected: 0,
            applying: false,
            question: None,
            answered: 0,
            arrangement,
            list: List::new(&root.displays, sender.input_sender(), Input::List),
            lit: false,
            lights: None,
            sources,
            latest: Latest::default(),
            night: None,
            can_preview: !live,
            preview: None,
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        night_light::bind(&model.bindings, &model.view);
        model.connect(&sender);
        let input = sender.input_sender().clone();
        let compositor = Rc::clone(model.compositor());
        on_first_map(&*root, move || {
            let sent = input.clone();
            compositor.connect_changed(move |compositor| {
                let _ = sent.send(Input::State(compositor.link()));
            });
            if live {
                live::spawn("night light", night_light::follow(input));
            }
        });
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown => {}
            Input::State(state) => {
                self.show(state, &sender);
                if self.live && self.ready() {
                    self.follow_brightness(&sender);
                }
            }
            Input::Moved(moved) => {
                let (at, place) = match moved {
                    Move::Select(at) => (at, None),
                    Move::Place(at, x, y) => (at, Some((x, y))),
                };
                if let Some(display) = self.draft.get_mut(at) {
                    display.position = place.or(display.position);
                    self.selected = at;
                }
            }
            Input::List(Event::Activate(at)) => {
                self.selected = at.min(self.draft.len().saturating_sub(1));
                open_filled(&self.view.detail, &*self.view);
            }
            Input::List(_) => {}
            Input::Edit(edit) => self.edit(edit),
            Input::Cancel => self.draft.clone_from(&self.applied),
            Input::Apply => self.apply(&sender),
            Input::Applied(result) => {
                self.applying = false;
                if let Err(error) = result {
                    tracing::warn!(%error, "the layout was not applied");
                    self.draft.clone_from(&self.applied);
                    toast(&sender, gettext("The display settings were not changed"));
                }
            }
            Input::Tick => self.tick(&sender),
            Input::Answer(keep) => {
                if self.question.take().is_some() {
                    self.answered = self.state.pending_until;
                    self.answer(keep, &sender);
                }
            }
            Input::Answered(keep, result) => match result {
                Ok(()) if keep => self.compositor().refresh(),
                Ok(()) | Err(Error::Refused(_)) => restored(&sender),
                Err(error) => {
                    tracing::warn!(%error, keep, "the layout was not answered");
                    let title =
                        gettext("The display settings were not saved and last until you log out");
                    if keep {
                        toast(&sender, title);
                    }
                }
            },
            Input::Identify => {
                if self.live {
                    let numbers = self.draft.iter().enumerate();
                    let numbers: Vec<_> = numbers
                        .map(|(at, display)| (display.output.connector.clone(), at + 1))
                        .collect();
                    identify::show(&numbers);
                }
            }
            Input::SetUp => self.compositor().set_up(&*self.view),
            Input::Lights(handle, sources) => {
                self.lights = Some(handle);
                self.sources = sources;
            }
            Input::Brightness(to) => self.set_brightness(to, &sender),
            Input::BrightnessSet(id, accepted) => {
                match self.latest.done(&id, accepted, Instant::now()) {
                    Some(value) => self.send_brightness(id, value, &sender),
                    None if accepted => {
                        let settled = SETTLE.as_millis() as u64 + 50;
                        later(settled, sender.input_sender(), Input::BrightnessRead);
                    }
                    None => {}
                }
            }
            Input::BrightnessRead => {
                if let Some(lights) = &self.lights {
                    self.sources = lights.snapshot().sources;
                }
            }
            Input::NightLight(handle, state) => {
                self.can_preview = night_light::can_preview(&state);
                self.night = Some(handle);
            }
            Input::Preview => self.start_preview(&sender),
            Input::PreviewEnded => self.end_preview(),
        }
        self.render();
    }
}

fn toast(sender: &ComponentSender<Displays>, title: String) {
    let _ = sender.output(Output::Toast(title));
}

fn restored(sender: &ComponentSender<Displays>) {
    toast(sender, gettext("Previous display settings restored"));
}

impl Displays {
    fn compositor(&self) -> &Rc<Compositor> {
        self.bindings.compositor()
    }

    fn ready(&self) -> bool {
        self.state.reading(self.state.layout) == Reading::Ready
    }

    fn dirty(&self) -> bool {
        self.draft != self.applied
    }

    fn show(&mut self, state: Link, sender: &ComponentSender<Self>) {
        if state.outputs != self.state.outputs {
            let shown = displays(&state.outputs);
            let selected = self.draft.get(self.selected);
            let selected = selected.map(|display| display.output.connector.clone());
            let kept = shown
                .iter()
                .position(|display| Some(&display.output.connector) == selected.as_ref());
            if kept.is_none() && self.view.detail.is_mapped() {
                self.view.detail.close();
            }
            self.selected = kept.unwrap_or_default();
            self.draft.clone_from(&shown);
            self.applied = shown;
        }
        self.state = state;
        let until = self.state.pending_until;
        if until == 0 {
            if let Some(question) = self.question.take() {
                question.close();
                if self.state.unavailable.is_none() {
                    restored(sender);
                }
            }
        } else if self.question.is_none() && until != self.answered {
            self.ask(sender);
        }
    }

    fn apply(&mut self, sender: &ComponentSender<Self>) {
        let Some(handle) = self.compositor().handle() else {
            self.applied.clone_from(&self.draft);
            return;
        };
        let pairs = self.draft.iter().zip(&self.applied);
        let layout: Vec<_> = pairs
            .filter_map(|(draft, applied)| draft.layout(applied))
            .collect();
        self.applying = true;
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let result = handle.apply_outputs(&layout).await;
            let _ = input.send(Input::Applied(result));
        });
    }

    fn ask(&mut self, sender: &ComponentSender<Self>) {
        let ui = <ConfirmDialog as relm4::WidgetTemplate>::init(());
        ui.set_body(&countdown(self.left()));
        let input = sender.input_sender().clone();
        ui.connect_response(None, move |_, response| {
            let _ = input.send(Input::Answer(response == "keep"));
        });
        ui.present(Some(&*self.view));
        self.question = Some((*ui).clone());
        later(1000, sender.input_sender(), Input::Tick);
    }

    fn left(&self) -> u32 {
        let left = self.state.pending_until.saturating_sub(now());
        left.div_ceil(1000) as u32
    }

    fn tick(&mut self, sender: &ComponentSender<Self>) {
        let Some(question) = &self.question else {
            return;
        };
        question.set_body(&countdown(self.left()));
        later(1000, sender.input_sender(), Input::Tick);
    }

    fn answer(&mut self, keep: bool, sender: &ComponentSender<Self>) {
        let Some(handle) = self.compositor().handle() else {
            return;
        };
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let result = match keep {
                true => handle.confirm_outputs().await,
                false => handle.revert_outputs().await,
            };
            let _ = input.send(Input::Answered(keep, result));
        });
    }

    fn follow_brightness(&mut self, sender: &ComponentSender<Self>) {
        if std::mem::replace(&mut self.lit, true) {
            return;
        }
        let config = (*self.bindings.store().config()).clone();
        let ddc = config.brightness.ddc;
        let input = sender.input_sender().clone();
        follow::<Brightness>(
            config,
            move |buses| {
                let sysfs: Arc<dyn Backlight> = Arc::new(SysfsBacklight::new(buses.clone()));
                let backend = match ddc {
                    true => Arc::new(CompositeBacklight::new(
                        sysfs,
                        Arc::new(DdcBacklight::new()),
                    )),
                    false => sysfs,
                };
                BrightnessDependencies { backend }
            },
            move |handle, state, _| input.send(Input::Lights(handle, state.sources)).is_ok(),
        );
    }

    fn source(&self) -> Option<&BrightnessSource> {
        let output = &self.draft.get(self.selected)?.output;
        let mut sources = self
            .sources
            .iter()
            .filter(|source| source.kind == BrightnessKind::Display && source.max > 0);
        sources.find(|source| match &source.connector {
            Some(name) => *name == output.connector,
            None => output.built_in(),
        })
    }

    fn set_brightness(&mut self, percent: f64, sender: &ComponentSender<Self>) {
        let Some(source) = self.source() else { return };
        let (id, max) = (source.id.clone(), f64::from(source.max));
        let value = (percent * max / 100.0).round() as u32;
        if !self.live {
            let source = self.sources.iter_mut().find(|source| source.id == id);
            source.into_iter().for_each(|it| it.current = value);
        } else if let Some(value) = self.latest.push(id.clone(), value) {
            self.send_brightness(id, value, sender);
        }
    }

    fn send_brightness(&self, id: String, value: u32, sender: &ComponentSender<Self>) {
        let Some(lights) = self.lights.clone() else {
            return;
        };
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let accepted = lights.set_level(id.clone(), value).await;
            if let Err(error) = &accepted {
                tracing::warn!(%error, "the brightness was not changed");
            }
            let _ = input.send(Input::BrightnessSet(id, accepted.is_ok()));
        });
    }

    fn start_preview(&mut self, sender: &ComponentSender<Self>) {
        let store = self.bindings.store();
        store.write();
        let Some(handle) = self.night.clone() else {
            return;
        };
        let kelvin = store.config().night_light.temperature;
        let input = sender.input_sender().clone();
        self.preview = Some(relm4::spawn(async move {
            if let Err(error) = night_light::preview(handle, kelvin).await {
                tracing::warn!("cannot preview night light: {error:#}");
            }
            let _ = input.send(Input::PreviewEnded);
        }));
    }

    fn end_preview(&mut self) {
        let Some(preview) = self.preview.take() else {
            return;
        };
        if let (false, Some(handle)) = (preview.is_finished(), self.night.clone()) {
            preview.abort();
            relm4::spawn(async move {
                if let Err(error) = handle.clear_temperature_override().await {
                    tracing::warn!(%error, "cannot end the night light preview");
                }
            });
        }
    }

    fn connect(&self, sender: &ComponentSender<Self>) {
        let ui = &self.view;
        let send = {
            let (quiet, input) = (Rc::clone(&self.quiet), sender.input_sender().clone());
            move |message: Input| {
                if !quiet.get() {
                    let _ = input.send(message);
                }
            }
        };
        for (row, edit) in [
            (&ui.orientation, Edit::Turn as fn(u32) -> Edit),
            (&ui.resolution, Edit::Resolution),
            (&ui.refresh, Edit::Rate),
            (&ui.scale, Edit::Scale),
        ] {
            let send = send.clone();
            row.connect_selected_notify(move |row| {
                if row.selected() != gtk::INVALID_LIST_POSITION {
                    send(Input::Edit(edit(row.selected())));
                }
            });
        }
        for (row, edit) in [
            (&ui.enabled, Edit::On as fn(bool) -> Edit),
            (&ui.vrr, Edit::Vrr),
        ] {
            let send = send.clone();
            row.connect_active_notify(move |row| send(Input::Edit(edit(row.is_active()))));
        }
        ui.brightness
            .connect_value_changed(move |scale| send(Input::Brightness(scale.value())));
    }

    fn edit(&mut self, edit: Edit) {
        let at = self.selected;
        let Some(display) = self.draft.get_mut(at) else {
            return;
        };
        match edit {
            Edit::On(on) => display.on = on,
            Edit::Turn(to) => {
                if let Some(transform) = display.turns().get(to as usize) {
                    display.transform = *transform;
                }
            }
            Edit::Resolution(to) => display.choose_resolution(to as usize),
            Edit::Rate(to) => display.choose_rate(to as usize),
            Edit::Vrr(on) => display.vrr = Some(on),
            Edit::Scale(to) => {
                if let Some(scale) = display.scales().get(to as usize) {
                    display.scale = Some(*scale);
                }
            }
        }
        if !matches!(edit, Edit::Rate(_) | Edit::Vrr(_)) {
            self.settle(at);
        }
    }

    fn settle(&mut self, kept: usize) {
        let mut placed = Vec::new();
        let mut order: Vec<_> = rects(&self.draft);
        order.sort_by_key(|(at, _)| *at != kept);
        for (at, mut rect) in order {
            if at != kept {
                (rect.x, rect.y) = snap(rect, &placed);
            }
            let display = &mut self.draft[at];
            display.position = display.position.map(|_| (rect.x, rect.y));
            placed.push(rect);
        }
    }

    fn render(&mut self) {
        let tiles = rects(&self.draft)
            .into_iter()
            .map(|(id, rect)| Tile {
                id,
                name: self.draft[id].name.clone(),
                rect,
            })
            .collect();
        self.arrangement.show(tiles, self.selected);
        let items = self.draft.iter().enumerate();
        let items = items.map(|(at, display)| Item {
            subtitle: match (display.on, display.mode) {
                (true, Some(mode)) => format!(
                    "{} × {}, {}",
                    mode.width,
                    mode.height,
                    rate(mode.refresh_mhz)
                ),
                _ => String::new(),
            },
            value: match display.on {
                true => gettext("On"),
                false => gettext("Off"),
            },
            opens: true,
            ..Item::new(format!("{}  {}", at + 1, display.name))
        });
        self.list.show(items.collect());
        self.fill();
    }

    fn fill(&mut self) {
        let Some(display) = self.draft.get(self.selected).cloned() else {
            if self.state.reading(self.state.layout) != Reading::Waiting
                && self.view.detail.is_mapped()
            {
                self.view.detail.close();
            }
            return;
        };
        let level = self.source().map(|it| (it.id.clone(), it.current, it.max));
        let level = level.map(|(id, current, max)| {
            let current = self.latest.shown(&id, current, Instant::now());
            f64::from(current) * 100.0 / f64::from(max)
        });
        let lit = self.draft.iter().filter(|display| display.on).count();
        let ui = &self.view;
        self.quiet.set(true);
        ui.detail.set_title(&display.name);
        ui.enabled.set_active(display.on);
        ui.enabled.set_sensitive(lit > 1 || !display.on);
        ui.mode.set_sensitive(display.on);

        let turns = display.turns();
        let names = [
            gettext("Landscape"),
            gettext("Portrait Right"),
            gettext("Portrait Left"),
            gettext("Landscape Flipped"),
            gettext("Mirrored"),
        ];
        let turned = turns.iter().position(|it| *it == display.transform);
        offer(&ui.orientation, &names[..turns.len()], turned);

        let sizes = display.resolutions();
        let size = display.mode.map(|mode| (mode.width, mode.height));
        let names: Vec<_> = sizes.iter().map(|(w, h)| format!("{w} × {h}")).collect();
        let chosen = sizes.iter().position(|it| Some(*it) == size);
        offer(&ui.resolution, &names, chosen);

        let rates = display.rates();
        let names: Vec<_> = rates.iter().copied().map(rate).collect();
        let present = display.mode.map(|mode| mode.refresh_mhz);
        let chosen = rates.iter().position(|it| Some(*it) == present);
        offer(&ui.refresh, &names, chosen);

        ui.vrr.set_visible(display.vrr.is_some());
        ui.vrr.set_active(display.vrr == Some(true));
        let scales = display.scales();
        let names: Vec<_> = scales.iter().copied().map(percent).collect();
        let chosen = scales.iter().position(|it| Some(*it) == display.scale);
        offer(&ui.scale, &names, chosen);

        ui.light.set_visible(display.on && level.is_some());
        ui.brightness.set_value(level.unwrap_or_default());
        ui.connector.set_subtitle(&display.output.connector);
        let serial = display.output.serial.unwrap_or_default();
        ui.serial.set_visible(!serial.is_empty());
        ui.serial.set_subtitle(&serial);
        self.quiet.set(false);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/displays.rs"]
pub(crate) mod tests;
