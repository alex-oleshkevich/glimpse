use adw::prelude::*;
use chrono::{Offset, Utc};
use chrono_tz::{TZ_VARIANTS, Tz};
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, later, undo};
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;

const SHOWN: usize = 50;

ui!(View: adw::ToolbarView = "datetime" {
    clock: gtk::Label,
    date: gtk::Label,
    auto: adw::SwitchRow,
    hour: adw::SpinRow,
    minute: adw::SpinRow,
    auto_zone: adw::SwitchRow,
    zone_row: adw::ActionRow,
    zone_value: gtk::Label,
    format: adw::ToggleGroup,
    weekday: adw::SwitchRow,
    show_date: adw::SwitchRow,
    seconds: adw::SwitchRow,
    worlds: adw::PreferencesGroup,
    add_world: gtk::Button,
    zone_search: gtk::SearchEntry,
    zones_dialog: adw::Dialog,
    zones: adw::PreferencesGroup,
});

pub fn city(zone: Tz) -> String {
    let name = zone.name();
    name.rsplit('/').next().unwrap_or(name).replace('_', " ")
}

pub fn matches(search: &str) -> Vec<Tz> {
    let wanted = search.trim().to_lowercase();
    TZ_VARIANTS
        .iter()
        .copied()
        .filter(|zone| zone.name().contains('/') && !zone.name().starts_with("Etc/"))
        .filter(|zone| {
            zone.name()
                .to_lowercase()
                .replace('_', " ")
                .contains(&wanted)
        })
        .take(SHOWN)
        .collect()
}

fn offset(zone: Tz) -> String {
    let seconds = Utc::now()
        .with_timezone(&zone)
        .offset()
        .fix()
        .local_minus_utc();
    let sign = if seconds < 0 { '−' } else { '+' };
    let minutes = seconds.abs() / 60;
    format!("UTC{sign}{}:{:02}", minutes / 60, minutes % 60)
}

pub struct Datetime {
    view: View,
    zone: Tz,
    found: Vec<Tz>,
    worlds: Vec<Tz>,
    adding: bool,
    ticking: bool,
    zones: List,
    world_list: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Tick,
    Shown,
    Redraw,
    Search(String),
    Zone(Event),
    World(Event),
    AddWorld,
    ChangeZone,
    Restore(Vec<Tz>),
}

#[relm4::component(pub)]
impl SimpleComponent for Datetime {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            connect_map => Input::Shown,
            #[template_child]
            clock {
                #[watch]
                set_label: &model.now(model.zone),
            },
            #[template_child]
            date {
                #[watch]
                set_label: &Utc::now()
                    .with_timezone(&model.zone)
                    .format("%A, %-d %B %Y")
                    .to_string(),
            },
            #[template_child]
            zone_value {
                #[watch]
                set_label: &city(model.zone),
            },
            #[template_child]
            zone_row {
                connect_activated => Input::ChangeZone,
            },
            #[template_child]
            format {
                connect_active_notify => Input::Redraw,
            },
            #[template_child]
            seconds {
                connect_active_notify => Input::Redraw,
            },
            #[template_child]
            add_world {
                connect_clicked => Input::AddWorld,
            },
            #[template_child]
            zone_search {
                connect_search_changed[sender] => move |entry| {
                    sender.input(Input::Search(entry.text().into()));
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Datetime {
            zone: Tz::Europe__London,
            found: matches(""),
            worlds: vec![Tz::America__New_York, Tz::Asia__Tokyo],
            adding: false,
            ticking: false,
            zones: List::new(&root.zones, sender.input_sender(), Input::Zone),
            world_list: List::new(&root.worlds, sender.input_sender(), Input::World),
            view: root.clone(),
        };
        let widgets = view_output!();
        for row in [
            root.hour.clone().upcast::<gtk::Widget>(),
            root.minute.clone().upcast(),
        ] {
            root.auto
                .bind_property("active", &row, "visible")
                .invert_boolean()
                .sync_create()
                .build();
        }
        root.auto_zone
            .bind_property("active", &root.zone_row, "sensitive")
            .invert_boolean()
            .sync_create()
            .build();
        root.show_date
            .bind_property("active", &root.weekday, "sensitive")
            .sync_create()
            .build();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown if self.ticking => return,
            Input::Shown => {
                self.ticking = true;
                later(1000, sender.input_sender(), Input::Tick);
            }
            Input::Tick => {
                self.ticking = self.view.is_mapped();
                if self.ticking {
                    later(1000, sender.input_sender(), Input::Tick);
                }
            }
            Input::Redraw => {}
            Input::Search(text) => self.found = matches(&text),
            Input::ChangeZone => self.choose(false),
            Input::AddWorld => self.choose(true),
            Input::Zone(Event::Activate(at)) => {
                if let Some(zone) = self.found.get(at).copied() {
                    if !self.adding {
                        self.zone = zone;
                    } else if !self.worlds.contains(&zone) {
                        self.worlds.push(zone);
                    }
                    self.view.zones_dialog.close();
                }
            }
            Input::Zone(_) => {}
            Input::World(Event::Act(at, Act::Remove)) if at < self.worlds.len() => {
                let before = self.worlds.clone();
                let zone = self.worlds.remove(at);
                let title = gettext("Removed {name}").replace("{name}", &city(zone));
                let message = Input::Restore(before);
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::World(_) => {}
            Input::Restore(worlds) => self.worlds = worlds,
        }
        self.render();
    }
}

impl Kept for Datetime {
    type State = Vec<Tz>;

    fn title() -> String {
        gettext("World Clocks")
    }

    fn state(&self) -> Self::State {
        self.worlds.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Datetime {
    fn choose(&mut self, adding: bool) {
        self.adding = adding;
        self.view.zone_search.set_text("");
        self.view.zones_dialog.present(Some(&*self.view));
        self.view.zone_search.grab_focus();
    }

    fn now(&self, zone: Tz) -> String {
        let seconds = self.view.seconds.is_active();
        let format = match (self.view.format.active() == 1, seconds) {
            (false, false) => "%H:%M",
            (false, true) => "%H:%M:%S",
            (true, false) => "%-I:%M %p",
            (true, true) => "%-I:%M:%S %p",
        };
        Utc::now().with_timezone(&zone).format(format).to_string()
    }

    fn render(&mut self) {
        let mut zones: Vec<Item> = self
            .found
            .iter()
            .map(|zone| Item {
                subtitle: zone.name().replace('_', " "),
                value: offset(*zone),
                activatable: true,
                ..Item::new(city(*zone))
            })
            .collect();
        if zones.is_empty() {
            zones.push(Item::empty(gettext("No Results")));
        }
        self.zones.show(zones);
        let mut worlds: Vec<Item> = self
            .worlds
            .iter()
            .map(|zone| Item {
                subtitle: offset(*zone),
                value: self.now(*zone),
                menu: vec![(Act::Remove, gettext("Remove"))],
                ..Item::new(city(*zone))
            })
            .collect();
        if worlds.is_empty() {
            worlds.push(Item::empty(gettext("No world clocks")));
        }
        self.world_list.show(worlds);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/datetime.rs"]
pub(crate) mod tests;
