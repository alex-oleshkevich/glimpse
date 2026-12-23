use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use relm4::prelude::*;

use super::{Output, later};
use crate::arrangement::{Arrangement, Move, Rect, Tile, snap};
use crate::item::{Event, Item, List};
use crate::ui::ui;

const REVERT_SECONDS: u32 = 20;
const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const FIRST_LINE: &str = "include optional=true \"glimpse/outputs.kdl\"";
const LAST_LINE: &str = "include optional=true \"glimpse/settings.kdl\"";

ui!(View: adw::ToolbarView = "displays" {
    cancel: gtk::Button,
    apply: gtk::Button,
    header: adw::HeaderBar,
    banner: adw::Banner,
    setup: adw::Dialog,
    arrangement: adw::Bin,
    identify: gtk::Button,
    displays: adw::PreferencesGroup,
    night_value: gtk::Label,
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
    night_schedule: adw::ComboRow,
    night_from: adw::SpinRow,
    night_to: adw::SpinRow,
    night_tone: adw::PreferencesGroup,
    night_preview: adw::ActionRow,
    line_first: adw::ActionRow,
    copy_first: gtk::Button,
    line_last: adw::ActionRow,
    copy_last: gtk::Button,
    recheck: adw::ButtonRow,
});

ui!(ConfirmDialog: adw::AlertDialog = "displays_confirm" {});

#[derive(Debug, Clone, PartialEq)]
struct Mode {
    width: i32,
    height: i32,
    rates: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq)]
struct Display {
    name: &'static str,
    connector: &'static str,
    serial: &'static str,
    modes: Vec<Mode>,
    mode: usize,
    rate: usize,
    scale: usize,
    orientation: u32,
    vrr: bool,
    on: bool,
    brightness: f64,
    x: i32,
    y: i32,
}

impl Display {
    fn mode(&self) -> &Mode {
        &self.modes[self.mode]
    }

    fn rect(&self) -> Rect {
        let mode = self.mode();
        let (w, h) = match self.orientation {
            1 | 2 => (mode.height, mode.width),
            _ => (mode.width, mode.height),
        };
        let scale = SCALES[self.scale];
        Rect {
            x: self.x,
            y: self.y,
            w: (f64::from(w) / scale).round() as i32,
            h: (f64::from(h) / scale).round() as i32,
        }
    }
}

pub struct Displays {
    view: View,
    applied: Vec<Display>,
    draft: Vec<Display>,
    selected: usize,
    included: bool,
    countdown: Option<(u32, adw::AlertDialog)>,
    arrangement: Arrangement,
    list: List,
    quiet: Rc<Cell<bool>>,
}

#[derive(Debug, Clone)]
pub enum Input {
    Moved(Move),
    List(Event),
    Edit(Edit),
    Brightness(f64),
    Cancel,
    Apply,
    Tick,
    Answer(bool),
    Identify,
    SetUp,
    Copy(&'static str),
    Recheck,
    Preview,
}

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    On(bool),
    Orientation(u32),
    Mode(u32),
    Rate(u32),
    Vrr(bool),
    Scale(u32),
}

#[relm4::component(pub)]
impl SimpleComponent for Displays {
    type Init = ();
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
                connect_clicked => Input::Apply,
            },
            #[template_child]
            banner {
                #[watch]
                set_revealed: !model.included,
                connect_button_clicked => Input::SetUp,
            },
            #[template_child]
            identify {
                connect_clicked => Input::Identify,
            },
            #[template_child]
            detail {
                #[watch]
                set_title: model.current().name,
            },
            #[template_child]
            enabled {
                #[watch]
                set_sensitive: model.enabled() > 1 || !model.current().on,
            },
            #[template_child]
            mode {
                #[watch]
                set_sensitive: model.current().on,
            },
            #[template_child]
            light {
                #[watch]
                set_sensitive: model.current().on,
            },
            #[template_child]
            connector {
                #[watch]
                set_subtitle: model.current().connector,
            },
            #[template_child]
            serial {
                #[watch]
                set_visible: !model.current().serial.is_empty(),
                #[watch]
                set_subtitle: model.current().serial,
            },
            #[template_child]
            night_preview {
                connect_activated => Input::Preview,
            },
            #[template_child]
            line_first {
                #[watch]
                set_subtitle: &model.found(),
            },
            #[template_child]
            line_last {
                #[watch]
                set_subtitle: &model.found(),
            },
            #[template_child]
            copy_first {
                connect_clicked => Input::Copy(FIRST_LINE),
            },
            #[template_child]
            copy_last {
                connect_clicked => Input::Copy(LAST_LINE),
            },
            #[template_child]
            recheck {
                connect_activated => Input::Recheck,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let displays = vec![
            Display {
                name: "Desk Display",
                connector: "DP-2",
                serial: "SAMPLE1",
                modes: vec![
                    Mode {
                        width: 3840,
                        height: 2160,
                        rates: &["240 Hz", "144 Hz", "120 Hz", "60 Hz"],
                    },
                    Mode {
                        width: 2560,
                        height: 1440,
                        rates: &["240 Hz", "120 Hz", "60 Hz"],
                    },
                    Mode {
                        width: 1920,
                        height: 1080,
                        rates: &["240 Hz", "60 Hz"],
                    },
                ],
                mode: 0,
                rate: 0,
                scale: 1,
                orientation: 0,
                vrr: false,
                on: true,
                brightness: 70.0,
                x: 0,
                y: 0,
            },
            Display {
                name: "Built-in Display",
                connector: "eDP-1",
                serial: "",
                modes: vec![
                    Mode {
                        width: 2880,
                        height: 1800,
                        rates: &["120 Hz", "60 Hz"],
                    },
                    Mode {
                        width: 1920,
                        height: 1200,
                        rates: &["120 Hz"],
                    },
                ],
                mode: 0,
                rate: 0,
                scale: 2,
                orientation: 0,
                vrr: false,
                on: true,
                brightness: 45.0,
                x: 3072,
                y: 0,
            },
        ];
        let input = sender.input_sender().clone();
        let arrangement = Arrangement::new(&root.arrangement, move |moved| {
            let _ = input.send(Input::Moved(moved));
        });
        let mut model = Displays {
            view: root.clone(),
            applied: displays.clone(),
            draft: displays,
            selected: 0,
            included: false,
            countdown: None,
            arrangement,
            list: List::new(&root.displays, sender.input_sender(), Input::List),
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        model.fill();
        model.connect_edits(&sender);
        model.connect_brightness(&sender);
        model.connect_night_light();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Moved(Move::Select(at)) => {
                self.selected = at;
                self.fill();
            }
            Input::Moved(Move::Place(at, x, y)) => {
                self.selected = at;
                (self.draft[at].x, self.draft[at].y) = (x, y);
                self.fill();
            }
            Input::List(Event::Activate(at)) => {
                self.selected = at.min(self.draft.len() - 1);
                self.fill();
                self.view.detail.present(Some(&*self.view));
            }
            Input::List(_) => {}
            Input::Edit(edit) => self.edit(edit),
            Input::Brightness(to) => {
                for displays in [&mut self.draft, &mut self.applied] {
                    displays[self.selected].brightness = to;
                }
            }
            Input::Cancel => {
                self.draft.clone_from(&self.applied);
                self.fill();
            }
            Input::Apply => self.confirm(&sender),
            Input::Tick => {
                if let Some((left, dialog)) = &mut self.countdown {
                    *left -= 1;
                    if *left == 0 {
                        dialog.close();
                    } else {
                        dialog.set_body(&countdown(*left));
                        later(1000, sender.input_sender(), Input::Tick);
                    }
                }
            }
            Input::Answer(keep) => {
                if self.countdown.take().is_some() {
                    if keep {
                        self.applied.clone_from(&self.draft);
                    } else {
                        self.draft.clone_from(&self.applied);
                        self.fill();
                        let title = gettext("Previous display settings restored");
                        let _ = sender.output(Output::Toast(title));
                    }
                }
            }
            Input::Identify => {
                let title = gettext("Each display shows its number for a few seconds");
                let _ = sender.output(Output::Toast(title));
            }
            Input::SetUp => {
                self.view.setup.present(Some(&*self.view));
            }
            Input::Copy(line) => {
                self.view.clipboard().set_text(line);
                let _ = sender.output(Output::Toast(gettext("Copied")));
            }
            Input::Recheck => self.included = true,
            Input::Preview => {
                let title = gettext("Showing the night color for 10 seconds");
                let _ = sender.output(Output::Toast(title));
            }
        }
        self.render();
    }
}

fn countdown(left: u32) -> String {
    ngettext(
        "The previous settings return in {seconds} second.",
        "The previous settings return in {seconds} seconds.",
        left,
    )
    .replace("{seconds}", &left.to_string())
}

impl Displays {
    fn current(&self) -> &Display {
        &self.draft[self.selected]
    }

    fn enabled(&self) -> usize {
        self.draft.iter().filter(|display| display.on).count()
    }

    fn dirty(&self) -> bool {
        self.draft != self.applied
    }

    fn found(&self) -> String {
        match self.included {
            true => gettext("Found"),
            false => gettext("Not found"),
        }
    }

    fn fill(&self) {
        self.quiet.set(true);
        let display = self.current();
        let resolutions: Vec<String> = display
            .modes
            .iter()
            .map(|mode| format!("{} × {}", mode.width, mode.height))
            .collect();
        let resolutions: Vec<&str> = resolutions.iter().map(String::as_str).collect();
        let ui = &self.view;
        ui.enabled.set_active(display.on);
        ui.orientation.set_selected(display.orientation);
        ui.resolution.set_model(Some(&super::choices(&resolutions)));
        ui.resolution.set_selected(display.mode as u32);
        ui.refresh
            .set_model(Some(&super::choices(display.mode().rates)));
        ui.refresh.set_selected(display.rate as u32);
        ui.vrr.set_active(display.vrr);
        ui.scale.set_selected(display.scale as u32);
        ui.brightness.set_value(display.brightness);
        self.quiet.set(false);
    }

    fn connect_edits(&self, sender: &ComponentSender<Self>) {
        let ui = &self.view;
        for (row, edit) in [
            (&ui.orientation, Edit::Orientation as fn(u32) -> Edit),
            (&ui.resolution, Edit::Mode),
            (&ui.refresh, Edit::Rate),
            (&ui.scale, Edit::Scale),
        ] {
            let (quiet, input) = (Rc::clone(&self.quiet), sender.input_sender().clone());
            row.connect_selected_notify(move |row| {
                if !quiet.get() {
                    let _ = input.send(Input::Edit(edit(row.selected())));
                }
            });
        }
        for (row, edit) in [
            (&ui.enabled, Edit::On as fn(bool) -> Edit),
            (&ui.vrr, Edit::Vrr),
        ] {
            let (quiet, input) = (Rc::clone(&self.quiet), sender.input_sender().clone());
            row.connect_active_notify(move |row| {
                if !quiet.get() {
                    let _ = input.send(Input::Edit(edit(row.is_active())));
                }
            });
        }
    }

    fn connect_brightness(&self, sender: &ComponentSender<Self>) {
        let (quiet, input) = (Rc::clone(&self.quiet), sender.input_sender().clone());
        self.view.brightness.connect_value_changed(move |scale| {
            if !quiet.get() {
                let _ = input.send(Input::Brightness(scale.value()));
            }
        });
    }

    fn connect_night_light(&self) {
        let ui = &self.view;
        super::reveal(&ui.night_schedule, &ui.night_from, |at| at == 2);
        super::reveal(&ui.night_schedule, &ui.night_to, |at| at == 2);
        super::reveal(&ui.night_schedule, &ui.night_tone, |at| at != 0);
        super::reveal(&ui.night_schedule, &ui.night_preview, |at| at != 0);
        let value = ui.night_value.clone();
        ui.night_schedule.connect_selected_item_notify(move |row| {
            if let Some(name) = row.selected_item().and_downcast::<gtk::StringObject>() {
                value.set_label(&name.string());
            }
        });
    }

    fn edit(&mut self, edit: Edit) {
        let at = self.selected;
        let display = &mut self.draft[at];
        match edit {
            Edit::On(on) => display.on = on,
            Edit::Orientation(to) => display.orientation = to,
            Edit::Mode(mode) => {
                display.mode = (mode as usize).min(display.modes.len() - 1);
                display.rate = 0;
            }
            Edit::Rate(rate) => display.rate = (rate as usize).min(display.mode().rates.len() - 1),
            Edit::Vrr(on) => display.vrr = on,
            Edit::Scale(scale) => display.scale = (scale as usize).min(SCALES.len() - 1),
        }
        if matches!(
            edit,
            Edit::On(_) | Edit::Orientation(_) | Edit::Mode(_) | Edit::Scale(_)
        ) {
            self.settle(at);
        }
        if matches!(edit, Edit::Mode(_)) {
            self.fill();
        }
    }

    fn settle(&mut self, kept: usize) {
        let mut placed = Vec::new();
        if self.draft[kept].on {
            placed.push(self.draft[kept].rect());
        }
        for at in (0..self.draft.len()).filter(|at| *at != kept) {
            if !self.draft[at].on {
                continue;
            }
            let (x, y) = snap(self.draft[at].rect(), &placed);
            (self.draft[at].x, self.draft[at].y) = (x, y);
            placed.push(self.draft[at].rect());
        }
    }

    fn confirm(&mut self, sender: &ComponentSender<Self>) {
        let ui = <ConfirmDialog as relm4::WidgetTemplate>::init(());
        ui.set_body(&countdown(REVERT_SECONDS));
        let input = sender.input_sender().clone();
        ui.connect_response(None, move |_, response| {
            let _ = input.send(Input::Answer(response == "keep"));
        });
        ui.present(Some(&*self.view));
        self.countdown = Some((REVERT_SECONDS, (*ui).clone()));
        later(1000, sender.input_sender(), Input::Tick);
    }

    fn render(&mut self) {
        let tiles = self
            .draft
            .iter()
            .enumerate()
            .filter(|(_, display)| display.on)
            .map(|(id, display)| Tile {
                id,
                name: display.name.into(),
                rect: display.rect(),
            })
            .collect();
        self.arrangement.show(tiles, self.selected);
        let items = self
            .draft
            .iter()
            .enumerate()
            .map(|(at, display)| {
                let mode = display.mode();
                Item {
                    subtitle: match display.on {
                        true => format!(
                            "{} × {}, {}",
                            mode.width, mode.height, mode.rates[display.rate]
                        ),
                        false => String::new(),
                    },
                    value: match display.on {
                        true => gettext("On"),
                        false => gettext("Off"),
                    },
                    opens: true,
                    ..Item::new(format!("{}  {}", at + 1, display.name))
                }
            })
            .collect();
        self.list.show(items);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/displays.rs"]
pub(crate) mod tests;
