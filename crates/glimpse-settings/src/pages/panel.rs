use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;

use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, picker, undo};
use crate::item::{Act, Event, Item, List, reposition, shift};
use crate::ui::ui;

ui!(View: adw::ToolbarView = "panel" {
    preview_start: gtk::Box,
    preview_center: gtk::Box,
    preview_end: gtk::Box,
    add_panel: gtk::Button,
    chooser: adw::PreferencesGroup,
    panel: adw::ComboRow,
    start: adw::PreferencesGroup,
    center: adw::PreferencesGroup,
    end: adw::PreferencesGroup,
    add_start: gtk::Button,
    add_center: gtk::Button,
    add_end: gtk::Button,
    display: adw::ComboRow,
    edge: adw::ComboRow,
    size: adw::SpinRow,
    reveal: adw::SwitchRow,
    delay: adw::SpinRow,
    remove: adw::ButtonRow,
    applet_dialog: adw::Dialog,
    reset_applet: adw::ButtonRow,
});

ui!(AddDialog: adw::Dialog = "panel_add" {
    search: gtk::SearchEntry,
    results: adw::PreferencesGroup,
});

#[derive(Debug, PartialEq)]
struct Applet {
    name: String,
    about: String,
    icon: &'static str,
    options: bool,
}

fn applet(name: String, about: String, icon: &'static str, options: bool) -> Applet {
    Applet {
        name,
        about,
        icon,
        options,
    }
}

static APPLETS: LazyLock<[Applet; 22]> = LazyLock::new(|| {
    [
        applet(
            gettext("Workspace Name"),
            gettext("The name of this workspace"),
            "user-bookmarks-symbolic",
            false,
        ),
        applet(
            gettext("Workspaces"),
            gettext("Switch between workspaces"),
            "view-grid-symbolic",
            false,
        ),
        applet(
            gettext("Places"),
            gettext("Folders and drives"),
            "folder-symbolic",
            true,
        ),
        applet(
            gettext("Media Player"),
            gettext("Controls for the playing app"),
            "audio-x-generic-symbolic",
            true,
        ),
        applet(
            gettext("Clock"),
            gettext("Time, date and calendar"),
            "preferences-system-time-symbolic",
            true,
        ),
        applet(
            gettext("Weather"),
            gettext("Current conditions"),
            "weather-few-clouds-symbolic",
            false,
        ),
        applet(
            gettext("Notifications"),
            gettext("History and Do Not Disturb"),
            "preferences-system-notifications-symbolic",
            true,
        ),
        applet(
            gettext("Privacy"),
            gettext("Camera, microphone and sharing"),
            "preferences-system-privacy-symbolic",
            true,
        ),
        applet(
            gettext("Next Event"),
            gettext("What comes next in your calendar"),
            "x-office-calendar-symbolic",
            false,
        ),
        applet(
            gettext("Tray"),
            gettext("Icons of running apps"),
            "view-more-horizontal-symbolic",
            true,
        ),
        applet(
            gettext("Removable Media"),
            gettext("Drives and cards"),
            "media-removable-symbolic",
            true,
        ),
        applet(
            gettext("Clipboard"),
            gettext("What you copied"),
            "edit-paste-symbolic",
            true,
        ),
        applet(
            gettext("Printing"),
            gettext("Print jobs"),
            "printer-symbolic",
            true,
        ),
        applet(
            gettext("Bluetooth"),
            gettext("Devices and adapters"),
            "bluetooth-active-symbolic",
            true,
        ),
        applet(
            gettext("Network"),
            gettext("Wi-Fi, wired and VPN"),
            "network-wireless-symbolic",
            true,
        ),
        applet(
            gettext("Display"),
            gettext("Brightness and night light"),
            "display-brightness-symbolic",
            true,
        ),
        applet(
            gettext("Sound"),
            gettext("Volume and devices"),
            "audio-volume-high-symbolic",
            true,
        ),
        applet(
            gettext("Idle"),
            gettext("Keep the screen awake"),
            "preferences-desktop-screensaver-symbolic",
            false,
        ),
        applet(
            gettext("Power"),
            gettext("Battery and power mode"),
            "battery-good-symbolic",
            true,
        ),
        applet(
            gettext("Keyboard Layout"),
            gettext("The active layout"),
            "input-keyboard-symbolic",
            false,
        ),
        applet(
            gettext("Session"),
            gettext("Lock, log out and shut down"),
            "system-shutdown-symbolic",
            false,
        ),
        applet(
            gettext("Command"),
            gettext("Shows the output of a command"),
            "utilities-terminal-symbolic",
            true,
        ),
    ]
});

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    display: u32,
    edge: u32,
    size: f64,
    lanes: [Vec<usize>; 3],
}

impl Bar {
    fn name(&self) -> String {
        let edge = match self.edge {
            0 => gettext("Top"),
            1 => gettext("Bottom"),
            2 => gettext("Left"),
            _ => gettext("Right"),
        };
        let display = match self.display {
            0 => gettext("All Displays"),
            1 => "Desk Display".into(),
            _ => gettext("Built-in Display"),
        };
        format!("{edge}, {display}")
    }

    fn lane_names(&self) -> [String; 3] {
        match self.edge {
            0 | 1 => [gettext("Left"), gettext("Center"), gettext("Right")],
            _ => [gettext("Top"), gettext("Middle"), gettext("Bottom")],
        }
    }
}

pub fn change_lane(lanes: &mut [Vec<usize>; 3], from: (usize, usize), to: (usize, usize)) {
    if from.0 == to.0 {
        reposition(&mut lanes[from.0], from.1, to.1);
    } else if from.1 < lanes[from.0].len() {
        let moved = lanes[from.0].remove(from.1);
        let at = to.1.min(lanes[to.0].len());
        lanes[to.0].insert(at, moved);
    }
}

pub struct Panel {
    view: View,
    bars: Vec<Bar>,
    current: usize,
    lists: [List; 3],
    applet: &'static str,
    quiet: Rc<Cell<bool>>,
}

#[derive(Debug, Clone)]
pub enum Input {
    Bar(u32),
    Lane(usize, Event),
    AddDialog(usize),
    Add(usize, usize),
    Display(u32),
    Edge(u32),
    Size(f64),
    NewBar,
    RemoveBar,
    Restore(Vec<Bar>),
    ResetApplet,
}

#[relm4::component(pub)]
impl SimpleComponent for Panel {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            add_panel {
                connect_clicked => Input::NewBar,
            },
            #[template_child]
            add_start {
                connect_clicked => Input::AddDialog(0),
            },
            #[template_child]
            add_center {
                connect_clicked => Input::AddDialog(1),
            },
            #[template_child]
            add_end {
                connect_clicked => Input::AddDialog(2),
            },
            #[template_child]
            remove {
                #[watch]
                set_sensitive: model.bars.len() > 1,
                connect_activated => Input::RemoveBar,
            },
            #[template_child]
            applet_dialog {
                #[watch]
                set_title: model.applet,
            },
            #[template_child]
            reset_applet {
                connect_activated => Input::ResetApplet,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let lane = |at: usize, group: &adw::PreferencesGroup| {
            List::new(group, sender.input_sender(), move |event| {
                Input::Lane(at, event)
            })
        };
        let mut model = Panel {
            view: root.clone(),
            bars: vec![Bar {
                display: 0,
                edge: 0,
                size: 36.0,
                lanes: [vec![0, 1, 2, 3], vec![4, 5, 6, 7], (8..=20).collect()],
            }],
            current: 0,
            lists: [
                lane(0, &root.start),
                lane(1, &root.center),
                lane(2, &root.end),
            ],
            applet: "",
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        for (row, message) in [
            (&root.panel, Input::Bar as fn(u32) -> Input),
            (&root.display, Input::Display),
            (&root.edge, Input::Edge),
        ] {
            let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
            row.connect_selected_notify(move |row| {
                if !quiet.get() {
                    let _ = input.send(message(row.selected()));
                }
            });
        }
        let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
        root.size.connect_value_notify(move |row| {
            if !quiet.get() {
                let _ = input.send(Input::Size(row.value()));
            }
        });
        root.reveal
            .bind_property("active", &root.delay, "sensitive")
            .sync_create()
            .build();
        model.fill();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Bar(at) => {
                self.current = (at as usize).min(self.bars.len() - 1);
                self.fill();
            }
            Input::Lane(lane, Event::Activate(at)) => {
                if let Some(id) = self.bars[self.current].lanes[lane].get(at) {
                    self.applet = &APPLETS[*id].name;
                    self.view.applet_dialog.present(Some(&*self.view));
                }
            }
            Input::Lane(lane, Event::Act(at, act)) => {
                let before = self.bars.clone();
                let lanes = &mut self.bars[self.current].lanes;
                let removed = lanes[lane].get(at).map(|id| &APPLETS[*id].name);
                match act {
                    Act::First => change_lane(lanes, (lane, at), (0, usize::MAX)),
                    Act::Second => change_lane(lanes, (lane, at), (1, usize::MAX)),
                    Act::Third => change_lane(lanes, (lane, at), (2, 0)),
                    _ => shift(&mut lanes[lane], at, act),
                }
                if let (Act::Remove, Some(name)) = (act, removed) {
                    let title = gettext("Removed {name}").replace("{name}", name);
                    let message = Input::Restore(before);
                    let _ = sender.output(undo(title, sender.input_sender(), message));
                }
            }
            Input::Lane(
                _,
                Event::Drop {
                    list,
                    from,
                    onto,
                    to,
                },
            ) => {
                let lanes = &mut self.bars[self.current].lanes;
                change_lane(lanes, (list.into(), from), (onto.into(), to));
            }
            Input::Lane(..) => {}
            Input::AddDialog(lane) => {
                let ui = <AddDialog as relm4::WidgetTemplate>::init(());
                let names = APPLETS
                    .iter()
                    .map(|applet| (applet.name.clone(), applet.about.clone()))
                    .collect();
                let input = sender.input_sender().clone();
                picker(
                    &ui,
                    &*self.view,
                    &ui.search,
                    &ui.results,
                    names,
                    move |id| {
                        let _ = input.send(Input::Add(lane, id));
                    },
                );
            }
            Input::Add(lane, id) => self.bars[self.current].lanes[lane].push(id),
            Input::Display(at) => {
                self.bars[self.current].display = at;
                self.fill();
            }
            Input::Edge(at) => {
                self.bars[self.current].edge = at;
                self.fill();
            }
            Input::Size(size) => self.bars[self.current].size = size,
            Input::NewBar => {
                self.bars.push(Bar {
                    display: 0,
                    edge: 1,
                    size: 36.0,
                    lanes: [Vec::new(), vec![4], Vec::new()],
                });
                self.current = self.bars.len() - 1;
                self.fill();
            }
            Input::RemoveBar if self.bars.len() > 1 => {
                let before = self.bars.clone();
                self.bars.remove(self.current);
                self.current = 0;
                self.fill();
                let message = Input::Restore(before);
                let title = gettext("Panel removed");
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::RemoveBar => {}
            Input::Restore(bars) => {
                self.bars = bars;
                self.current = self.current.min(self.bars.len() - 1);
                self.fill();
            }
            Input::ResetApplet => {
                self.view.applet_dialog.close();
                let title = gettext("{name} reset").replace("{name}", self.applet);
                let _ = sender.output(Output::Toast(title));
            }
        }
        self.render();
    }
}

impl Kept for Panel {
    type State = Vec<Bar>;

    fn title() -> String {
        gettext("Panels")
    }

    fn state(&self) -> Self::State {
        self.bars.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Panel {
    fn fill(&self) {
        self.quiet.set(true);
        let names: Vec<String> = self.bars.iter().map(Bar::name).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (ui, bar) = (&self.view, &self.bars[self.current]);
        super::pick_from(&ui.panel, &names);
        ui.chooser.set_visible(names.len() > 1);
        ui.panel.set_selected(self.current as u32);
        ui.display.set_selected(bar.display);
        ui.edge.set_selected(bar.edge);
        ui.size.set_value(bar.size);
        self.quiet.set(false);
    }

    fn render(&mut self) {
        let bar = &self.bars[self.current];
        let names = bar.lane_names();
        let ui = &self.view;
        for (group, name) in [&ui.start, &ui.center, &ui.end].into_iter().zip(&names) {
            group.set_title(name);
        }
        let boxes = [&ui.preview_start, &ui.preview_center, &ui.preview_end];
        for ((lane, list), icons) in self.lists.iter_mut().enumerate().zip(boxes) {
            let applets = &bar.lanes[lane];
            while let Some(icon) = icons.first_child() {
                icons.remove(&icon);
            }
            for id in applets {
                let icon = gtk::Image::from_icon_name(APPLETS[*id].icon);
                icon.set_tooltip_text(Some(&APPLETS[*id].name));
                icons.append(&icon);
            }
            let mut items: Vec<Item> = applets
                .iter()
                .enumerate()
                .map(|(at, id)| {
                    let mut menu = Item::reorder(at == 0, at + 1 == applets.len());
                    for (to, act) in [Act::First, Act::Second, Act::Third]
                        .into_iter()
                        .enumerate()
                    {
                        if to != lane {
                            let label = gettext("Move to {lane}").replace("{lane}", &names[to]);
                            menu.push((act, label));
                        }
                    }
                    menu.push((Act::Remove, gettext("Remove")));
                    Item {
                        opens: APPLETS[*id].options,
                        menu,
                        drag: Some(lane as u8),
                        ..Item::new(&APPLETS[*id].name)
                    }
                })
                .collect();
            if items.is_empty() {
                items.push(Item {
                    drop: Some(lane as u8),
                    ..Item::new(gettext("No applets"))
                });
            }
            list.show(items);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/panel.rs"]
pub(crate) mod tests;
