use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, later, prompt, require, undo};
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;

const RESTART_MS: u64 = 1500;

ui!(View: adw::ToolbarView = "services" {
    health: adw::PreferencesGroup,
    auto_location: adw::SwitchRow,
    city: adw::EntryRow,
    calendars: adw::PreferencesGroup,
    add_calendar: gtk::Button,
    clipboard: adw::SwitchRow,
    clipboard_options: adw::PreferencesGroup,
    clear_clipboard: adw::ButtonRow,
    hooks: adw::PreferencesGroup,
    add_hook: gtk::Button,
    screenshot_folder: adw::ActionRow,
});

ui!(HookDialog: adw::Dialog = "hook" {
    event: adw::ComboRow,
    command: adw::EntryRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Health {
    Running,
    Failed,
    Restarting,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hook {
    event: u32,
    title: String,
    command: String,
    on: bool,
}

pub struct Services {
    view: View,
    services: Vec<(String, Health)>,
    calendars: Vec<(String, bool)>,
    hooks: Vec<Hook>,
    health: List,
    calendar_list: List,
    hook_list: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Health(Event),
    Restarted(usize),
    Calendar(Event),
    AddCalendar,
    ClearClipboard,
    Hook(Event),
    HookDialog(Option<usize>),
    SaveHook(Option<usize>, Hook),
    Restore(Vec<Hook>),
    Reset(Vec<(String, bool)>, Vec<Hook>),
}

#[relm4::component(pub)]
impl SimpleComponent for Services {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            add_calendar {
                connect_clicked => Input::AddCalendar,
            },
            #[template_child]
            clear_clipboard {
                connect_activated => Input::ClearClipboard,
            },
            #[template_child]
            add_hook {
                connect_clicked => Input::HookDialog(None),
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Services {
            view: root.clone(),
            services: vec![
                (gettext("Panel"), Health::Running),
                (gettext("Notifications"), Health::Running),
                (gettext("Wallpaper"), Health::Running),
                (gettext("Weather"), Health::Failed),
                (gettext("Calendar"), Health::Running),
                (gettext("Night Light"), Health::Running),
            ],
            calendars: vec![("Personal".into(), true), ("Work".into(), true)],
            hooks: vec![Hook {
                event: 0,
                title: gettext("The Screen Locks"),
                command: "playerctl pause".into(),
                on: true,
            }],
            health: List::new(&root.health, sender.input_sender(), Input::Health),
            calendar_list: List::new(&root.calendars, sender.input_sender(), Input::Calendar),
            hook_list: List::new(&root.hooks, sender.input_sender(), Input::Hook),
        };
        let widgets = view_output!();
        root.auto_location
            .bind_property("active", &root.city, "sensitive")
            .invert_boolean()
            .sync_create()
            .build();
        super::choose_folder(&root.screenshot_folder, gettext("Save To"));
        root.clipboard
            .bind_property("active", &root.clipboard_options, "sensitive")
            .sync_create()
            .build();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Health(Event::Button(at)) => {
                if let Some(service) = self.services.get_mut(at) {
                    service.1 = Health::Restarting;
                    later(RESTART_MS, sender.input_sender(), Input::Restarted(at));
                }
            }
            Input::Health(_) => {}
            Input::Restarted(at) => self.services[at].1 = Health::Running,
            Input::Calendar(Event::Switch(at, on)) => {
                if let Some(calendar) = self.calendars.get_mut(at) {
                    calendar.1 = on;
                }
            }
            Input::Calendar(_) => {}
            Input::AddCalendar => {
                let title = gettext("Accounts are added when the calendar service is connected");
                let _ = sender.output(Output::Toast(title));
            }
            Input::ClearClipboard => {
                let _ = sender.output(Output::Toast(gettext("Clipboard history cleared")));
            }
            Input::Hook(Event::Switch(at, on)) => {
                if let Some(hook) = self.hooks.get_mut(at) {
                    hook.on = on;
                }
            }
            Input::Hook(Event::Act(at, Act::Edit)) => self.edit(Some(at), &sender),
            Input::Hook(Event::Act(at, Act::Remove)) if at < self.hooks.len() => {
                let before = self.hooks.clone();
                self.hooks.remove(at);
                let message = Input::Restore(before);
                let title = gettext("Automation removed");
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Hook(_) => {}
            Input::HookDialog(at) => self.edit(at, &sender),
            Input::SaveHook(at, hook) => match at.and_then(|at| self.hooks.get_mut(at)) {
                Some(held) => *held = hook,
                None => self.hooks.push(hook),
            },
            Input::Restore(hooks) => self.hooks = hooks,
            Input::Reset(calendars, hooks) => {
                self.calendars = calendars;
                self.hooks = hooks;
            }
        }
        self.render();
    }
}

impl Kept for Services {
    type State = (Vec<(String, bool)>, Vec<Hook>);

    fn title() -> String {
        gettext("Calendars and Automation")
    }

    fn state(&self) -> Self::State {
        (self.calendars.clone(), self.hooks.clone())
    }

    fn restore(state: Self::State) -> Input {
        Input::Reset(state.0, state.1)
    }
}

impl Services {
    fn edit(&self, at: Option<usize>, sender: &ComponentSender<Self>) {
        let ui = <HookDialog as relm4::WidgetTemplate>::init(());
        let mut on = true;
        if let Some(hook) = at.and_then(|at| self.hooks.get(at)) {
            ui.set_title(&gettext("Edit Automation"));
            ui.accept.set_label(&gettext("Save"));
            ui.event.set_selected(hook.event);
            ui.command.set_text(&hook.command);
            on = hook.on;
        }
        require(&[&ui.command], &ui.accept);
        let (event, command) = (ui.event.clone(), ui.command.clone());
        let input = sender.input_sender().clone();
        prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
            let title = event
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|name| name.string().into())
                .unwrap_or_default();
            let hook = Hook {
                event: event.selected(),
                title,
                command: command.text().into(),
                on,
            };
            let _ = input.send(Input::SaveHook(at, hook));
        });
    }

    fn render(&mut self) {
        let health = self
            .services
            .iter()
            .map(|(name, health)| Item {
                subtitle: match health {
                    Health::Failed => gettext("Stopped unexpectedly"),
                    _ => String::new(),
                },
                icon: Some(match health {
                    Health::Failed => "dialog-warning-symbolic",
                    _ => "object-select-symbolic",
                }),
                value: match health {
                    Health::Running => gettext("Running"),
                    _ => String::new(),
                },
                busy: *health == Health::Restarting,
                button: (*health == Health::Failed).then(|| gettext("Restart")),
                ..Item::new(name)
            })
            .collect();
        self.health.show(health);
        let calendars = self
            .calendars
            .iter()
            .map(|(name, on)| Item {
                icon: Some("x-office-calendar-symbolic"),
                switch: Some(*on),
                ..Item::new(name)
            })
            .collect();
        self.calendar_list.show(calendars);
        let mut hooks: Vec<Item> = self
            .hooks
            .iter()
            .map(|hook| Item {
                subtitle: hook.command.clone(),
                switch: Some(hook.on),
                menu: vec![
                    (Act::Edit, gettext("Edit…")),
                    (Act::Remove, gettext("Remove")),
                ],
                ..Item::new(&hook.title)
            })
            .collect();
        if hooks.is_empty() {
            hooks.push(Item::empty(gettext("No automations")));
        }
        self.hook_list.show(hooks);
    }
}
