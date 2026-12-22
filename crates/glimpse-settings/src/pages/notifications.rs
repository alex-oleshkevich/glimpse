use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output};
use crate::item::{Event, Item, List};
use crate::ui::ui;

ui!(View: adw::ToolbarView = "notifications" {
    quiet_value: gtk::Label,
    popup_top_right: gtk::ToggleButton,
    osd_bottom_center: gtk::ToggleButton,
    test: adw::ActionRow,
    clear: adw::ActionRow,
    apps: adw::PreferencesGroup,
    quiet: adw::SwitchRow,
    quiet_from: adw::SpinRow,
    quiet_to: adw::SpinRow,
    app_dialog: adw::Dialog,
    app_popups: adw::SwitchRow,
    app_history: adw::SwitchRow,
    app_sound: adw::SwitchRow,
    app_urgent: adw::SwitchRow,
    app_lock: adw::SwitchRow,
    osd: adw::SwitchRow,
    osd_kinds: adw::PreferencesGroup,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Popups,
    History,
    Sound,
    Urgent,
    Lock,
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    name: &'static str,
    rules: [bool; 5],
}

pub struct Notifications {
    view: View,
    apps: Vec<App>,
    selected: usize,
    quiet: Option<(u32, u32)>,
    list: List,
}

#[derive(Debug)]
pub enum Input {
    App(Event),
    Rule(Rule, bool),
    Quiet,
    Test,
    Clear,
    Osd(bool),
    Restore(Vec<App>),
}

#[relm4::component(pub)]
impl SimpleComponent for Notifications {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            quiet_value {
                #[watch]
                set_label: &match model.quiet {
                    Some((from, to)) => format!("{from:02}:00 – {to:02}:00"),
                    None => gettext("Off"),
                },
            },
            #[template_child]
            popup_top_right {
                set_active: true,
            },
            #[template_child]
            osd_bottom_center {
                set_active: true,
            },
            #[template_child]
            test {
                connect_activated => Input::Test,
            },
            #[template_child]
            clear {
                connect_activated => Input::Clear,
            },
            #[template_child]
            quiet {
                connect_active_notify => Input::Quiet,
            },
            #[template_child]
            quiet_from {
                #[watch]
                set_sensitive: model.quiet.is_some(),
                connect_value_notify => Input::Quiet,
            },
            #[template_child]
            quiet_to {
                #[watch]
                set_sensitive: model.quiet.is_some(),
                connect_value_notify => Input::Quiet,
            },
            #[template_child]
            app_dialog {
                #[watch]
                set_title: model.apps[model.selected].name,
            },
            #[template_child]
            osd {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Osd(row.is_active()));
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let app = |name, popups| App {
            name,
            rules: [popups, true, false, false, false],
        };
        let mut model = Notifications {
            view: root.clone(),
            apps: vec![
                app("Calendar", true),
                app("Chat", true),
                app("Mail", true),
                app("Software Updates", false),
            ],
            selected: 0,
            quiet: None,
            list: List::new(&root.apps, sender.input_sender(), Input::App),
        };
        let widgets = view_output!();
        for (row, rule) in model.switches() {
            let input = sender.input_sender().clone();
            row.connect_active_notify(move |row| {
                let _ = input.send(Input::Rule(rule, row.is_active()));
            });
        }
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::App(Event::Activate(at)) => {
                self.selected = at.min(self.apps.len() - 1);
                for (row, rule) in self.switches() {
                    row.set_active(self.apps[self.selected].rules[rule as usize]);
                }
                self.view.app_dialog.present(Some(&*self.view));
            }
            Input::App(_) => {}
            Input::Rule(rule, on) => self.apps[self.selected].rules[rule as usize] = on,
            Input::Quiet => {
                let ui = &self.view;
                self.quiet = ui
                    .quiet
                    .is_active()
                    .then(|| (ui.quiet_from.value() as u32, ui.quiet_to.value() as u32));
            }
            Input::Test => {
                let title = gettext("This is how a notification reads");
                let _ = sender.output(Output::Toast(title));
            }
            Input::Clear => {
                let _ = sender.output(Output::Toast(gettext("History cleared")));
            }
            Input::Restore(apps) => self.apps = apps,
            Input::Osd(on) => self.view.osd_kinds.set_sensitive(on),
        }
        self.render();
    }
}

impl Kept for Notifications {
    type State = Vec<App>;

    fn title() -> String {
        gettext("Apps")
    }

    fn state(&self) -> Self::State {
        self.apps.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Notifications {
    fn switches(&self) -> [(adw::SwitchRow, Rule); 5] {
        let ui = &self.view;
        [
            (ui.app_popups.clone(), Rule::Popups),
            (ui.app_history.clone(), Rule::History),
            (ui.app_sound.clone(), Rule::Sound),
            (ui.app_urgent.clone(), Rule::Urgent),
            (ui.app_lock.clone(), Rule::Lock),
        ]
    }

    fn render(&mut self) {
        let items = self
            .apps
            .iter()
            .map(|app| Item {
                value: match (app.rules[0], app.rules[1]) {
                    (true, _) => gettext("On"),
                    (false, true) => gettext("History Only"),
                    (false, false) => gettext("Off"),
                },
                icon: Some("application-x-executable-symbolic"),
                opens: true,
                ..Item::new(app.name)
            })
            .collect();
        self.list.show(items);
    }
}
