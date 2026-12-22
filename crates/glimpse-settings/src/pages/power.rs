use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, prompt, reveal, undo};
use crate::item::{Act, Event, Item, List, shift};
use crate::ui::ui;

const CUSTOM: u32 = 4;

ui!(View: adw::ToolbarView = "power" {
    idle_value: gtk::Label,
    awake: adw::ActionRow,
    allow: gtk::Button,
    source: adw::ToggleGroup,
    steps: adw::PreferencesGroup,
    add_step: gtk::Button,
    idle_now: adw::ActionRow,
});

ui!(StepDialog: adw::Dialog = "idle_step" {
    action: adw::ComboRow,
    minutes: adw::SpinRow,
    custom: adw::PreferencesGroup,
    command: adw::EntryRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Dim,
    ScreenOff,
    Lock,
    Suspend,
    Run(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    minutes: u32,
    action: Action,
}

impl Action {
    fn title(&self) -> String {
        match self {
            Self::Dim => gettext("Dim the Screen"),
            Self::ScreenOff => gettext("Turn Off the Screen"),
            Self::Lock => gettext("Lock"),
            Self::Suspend => gettext("Suspend"),
            Self::Run(_) => gettext("Run a Command"),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Self::Dim => "display-brightness-symbolic",
            Self::ScreenOff => "video-display-symbolic",
            Self::Lock => "system-lock-screen-symbolic",
            Self::Suspend => "weather-clear-night-symbolic",
            Self::Run(_) => "utilities-terminal-symbolic",
        }
    }
}

pub struct Power {
    view: View,
    steps: [Vec<Step>; 2],
    source: usize,
    list: List,
    awake: bool,
}

#[derive(Debug, Clone)]
pub enum Input {
    Source(u32),
    Step(Event),
    Edit(Option<usize>),
    Save(Option<usize>, Step),
    Replace(usize, Vec<Step>),
    Restore([Vec<Step>; 2]),
    Allow,
}

#[relm4::component(pub)]
impl SimpleComponent for Power {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            idle_value {
                #[watch]
                set_label: &model.summary(),
            },
            #[template_child]
            awake {
                #[watch]
                set_visible: model.awake,
                set_subtitle: &gettext("Firefox is playing video"),
            },
            #[template_child]
            allow {
                connect_clicked => Input::Allow,
            },
            #[template_child]
            source {
                connect_active_notify[sender] => move |group| {
                    sender.input(Input::Source(group.active()));
                },
            },
            #[template_child]
            add_step {
                connect_clicked => Input::Edit(None),
            },
            #[template_child]
            idle_now {
                #[watch]
                set_subtitle: &match model.awake {
                    true => gettext("Waiting for Firefox"),
                    false => gettext("Active"),
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let step = |minutes, action| Step { minutes, action };
        let mut model = Power {
            view: root.clone(),
            steps: [
                vec![
                    step(15, Action::ScreenOff),
                    step(30, Action::Lock),
                    step(60, Action::Suspend),
                ],
                vec![step(15, Action::ScreenOff), step(30, Action::Suspend)],
            ],
            source: 0,
            list: List::new(&root.steps, sender.input_sender(), Input::Step),
            awake: true,
        };
        let widgets = view_output!();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Source(at) => self.source = (at as usize).min(1),
            Input::Step(Event::Activate(at) | Event::Act(at, Act::Edit))
            | Input::Edit(Some(at)) => {
                self.edit(Some(at), &sender);
            }
            Input::Edit(None) => self.edit(None, &sender),
            Input::Step(Event::Act(at, Act::Remove)) => {
                let before = self.steps[self.source].clone();
                shift(&mut self.steps[self.source], at, Act::Remove);
                let message = Input::Replace(self.source, before);
                let title = gettext("Step removed");
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Step(_) => {}
            Input::Save(at, step) => {
                let steps = &mut self.steps[self.source];
                match at.and_then(|at| steps.get_mut(at)) {
                    Some(held) => *held = step,
                    None => steps.push(step),
                }
                steps.sort_by_key(|step| step.minutes);
            }
            Input::Replace(source, steps) => self.steps[source] = steps,
            Input::Restore(steps) => self.steps = steps,
            Input::Allow => self.awake = false,
        }
        self.render();
    }
}

impl Kept for Power {
    type State = [Vec<Step>; 2];

    fn title() -> String {
        gettext("When Idle")
    }

    fn state(&self) -> Self::State {
        self.steps.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Power {
    fn summary(&self) -> String {
        self.steps[0]
            .iter()
            .find(|step| step.action == Action::Lock)
            .map(|step| {
                gettext("Lock after {minutes} min").replace("{minutes}", &step.minutes.to_string())
            })
            .unwrap_or_else(|| gettext("Never locks"))
    }

    fn edit(&self, at: Option<usize>, sender: &ComponentSender<Self>) {
        let ui = <StepDialog as relm4::WidgetTemplate>::init(());
        reveal(&ui.action, &ui.custom, |at| at == CUSTOM);
        if let Some(step) = at.and_then(|at| self.steps[self.source].get(at)) {
            ui.set_title(&gettext("Edit Step"));
            ui.accept.set_label(&gettext("Save"));
            ui.minutes.set_value(step.minutes.into());
            ui.action.set_selected(match &step.action {
                Action::Dim => 0,
                Action::ScreenOff => 1,
                Action::Lock => 2,
                Action::Suspend => 3,
                Action::Run(command) => {
                    ui.command.set_text(command);
                    CUSTOM
                }
            });
        }
        let (action, minutes) = (ui.action.clone(), ui.minutes.clone());
        let (command, input) = (ui.command.clone(), sender.input_sender().clone());
        prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
            let step = Step {
                minutes: minutes.value() as u32,
                action: match action.selected() {
                    0 => Action::Dim,
                    1 => Action::ScreenOff,
                    2 => Action::Lock,
                    3 => Action::Suspend,
                    _ => Action::Run(command.text().into()),
                },
            };
            let _ = input.send(Input::Save(at, step));
        });
    }

    fn render(&mut self) {
        let mut items: Vec<Item> = self.steps[self.source]
            .iter()
            .map(|step| Item {
                subtitle: match &step.action {
                    Action::Run(command) => command.clone(),
                    _ => String::new(),
                },
                icon: Some(step.action.icon()),
                value: gettext("{minutes} min").replace("{minutes}", &step.minutes.to_string()),
                activatable: true,
                menu: vec![
                    (Act::Edit, gettext("Edit…")),
                    (Act::Remove, gettext("Remove")),
                ],
                ..Item::new(step.action.title())
            })
            .collect();
        if items.is_empty() {
            items.push(Item::empty(gettext("Nothing happens when idle")));
        }
        self.list.show(items);
    }
}
