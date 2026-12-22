use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, picker, undo};
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;

const INSTALLED: [(&str, &str); 6] = [
    ("Chat", "Messages"),
    ("Firefox", "Web Browser"),
    ("KDE Connect", "Phone link"),
    ("Mail", "Email"),
    ("Spotify", "Music"),
    ("Syncthing", "File sync"),
];

ui!(View: adw::ToolbarView = "apps" {
    startup_count: gtk::Label,
    startup: adw::PreferencesGroup,
    add: gtk::Button,
});

ui!(AddDialog: adw::Dialog = "app_add" {
    search: gtk::SearchEntry,
    results: adw::PreferencesGroup,
});

pub struct Apps {
    view: View,
    startup: Vec<(usize, bool)>,
    list: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Startup(Event),
    AddDialog,
    Add(usize),
    Restore(Vec<(usize, bool)>),
}

#[relm4::component(pub)]
impl SimpleComponent for Apps {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            startup_count {
                #[watch]
                set_label: &model.startup.iter().filter(|(_, on)| *on).count().to_string(),
            },
            #[template_child]
            add {
                connect_clicked => Input::AddDialog,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Apps {
            view: root.clone(),
            startup: vec![(0, true), (2, true), (5, false)],
            list: List::new(&root.startup, sender.input_sender(), Input::Startup),
        };
        let widgets = view_output!();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Startup(Event::Switch(at, on)) => {
                if let Some(app) = self.startup.get_mut(at) {
                    app.1 = on;
                }
            }
            Input::Startup(Event::Act(at, Act::Remove)) if at < self.startup.len() => {
                let before = self.startup.clone();
                let (app, _) = self.startup.remove(at);
                let title = gettext("Removed {name}").replace("{name}", INSTALLED[app].0);
                let message = Input::Restore(before);
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Startup(_) => {}
            Input::AddDialog => {
                let ui = <AddDialog as relm4::WidgetTemplate>::init(());
                let names = INSTALLED
                    .iter()
                    .map(|(name, about)| ((*name).into(), (*about).into()))
                    .collect();
                let input = sender.input_sender().clone();
                picker(
                    &ui,
                    &*self.view,
                    &ui.search,
                    &ui.results,
                    names,
                    move |app| {
                        let _ = input.send(Input::Add(app));
                    },
                );
            }
            Input::Add(app) => match self.startup.iter_mut().find(|(held, _)| *held == app) {
                Some(held) => held.1 = true,
                None => self.startup.push((app, true)),
            },
            Input::Restore(startup) => self.startup = startup,
        }
        self.render();
    }
}

impl Kept for Apps {
    type State = Vec<(usize, bool)>;

    fn title() -> String {
        gettext("Start at Login")
    }

    fn state(&self) -> Self::State {
        self.startup.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Apps {
    fn render(&mut self) {
        let mut items: Vec<Item> = self
            .startup
            .iter()
            .map(|(app, on)| Item {
                icon: Some("application-x-executable-symbolic"),
                switch: Some(*on),
                menu: vec![(Act::Remove, gettext("Remove"))],
                ..Item::new(INSTALLED[*app].0)
            })
            .collect();
        if items.is_empty() {
            items.push(Item::empty(gettext("No apps start at login")));
        }
        self.list.show(items);
    }
}
