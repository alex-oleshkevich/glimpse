use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, undo};
use crate::item::{Act, Event, Item, List, reposition, shift};
use crate::ui::ui;

ui!(View: adw::ToolbarView = "windows" {
    ring: adw::SwitchRow,
    ring_width: adw::SpinRow,
    workspaces: adw::PreferencesGroup,
    add: gtk::Button,
});

ui!(NameDialog: adw::Dialog = "workspace" {
    name: adw::EntryRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

pub struct Windows {
    view: View,
    workspaces: Vec<String>,
    list: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Workspace(Event),
    Add,
    Save(Option<usize>, String),
    Restore(Vec<String>),
}

#[relm4::component(pub)]
impl SimpleComponent for Windows {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            add {
                connect_clicked => Input::Add,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Windows {
            view: root.clone(),
            workspaces: vec!["web".into(), "code".into(), "chat".into()],
            list: List::new(&root.workspaces, sender.input_sender(), Input::Workspace),
        };
        let widgets = view_output!();
        root.ring
            .bind_property("active", &root.ring_width, "sensitive")
            .sync_create()
            .build();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Workspace(Event::Act(at, Act::Edit)) => self.edit(Some(at), &sender),
            Input::Workspace(Event::Act(at, act)) => {
                let before = self.workspaces.clone();
                shift(&mut self.workspaces, at, act);
                if act == Act::Remove {
                    let message = Input::Restore(before);
                    let title = gettext("Workspace removed");
                    let _ = sender.output(undo(title, sender.input_sender(), message));
                }
            }
            Input::Workspace(Event::Drop { from, to, .. }) => {
                reposition(&mut self.workspaces, from, to);
            }
            Input::Workspace(_) => {}
            Input::Add => self.edit(None, &sender),
            Input::Save(at, name) => match at.and_then(|at| self.workspaces.get_mut(at)) {
                Some(held) => *held = name,
                None => self.workspaces.push(name),
            },
            Input::Restore(workspaces) => self.workspaces = workspaces,
        }
        self.render();
    }
}

impl Kept for Windows {
    type State = Vec<String>;

    fn title() -> String {
        gettext("Named Workspaces")
    }

    fn state(&self) -> Self::State {
        self.workspaces.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Windows {
    fn edit(&self, at: Option<usize>, sender: &ComponentSender<Self>) {
        let ui = <NameDialog as relm4::WidgetTemplate>::init(());
        if let Some(name) = at.and_then(|at| self.workspaces.get(at)) {
            ui.set_title(&gettext("Rename Workspace"));
            ui.name.set_text(name);
        }
        super::require(&[&ui.name], &ui.accept);
        let (name, input) = (ui.name.clone(), sender.input_sender().clone());
        super::prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
            let _ = input.send(Input::Save(at, name.text().trim().into()));
        });
    }

    fn render(&mut self) {
        let count = self.workspaces.len();
        let mut items: Vec<Item> = self
            .workspaces
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let mut menu = Item::reorder(at == 0, at + 1 == count);
                menu.push((Act::Edit, gettext("Rename…")));
                menu.push((Act::Remove, gettext("Remove")));
                Item {
                    menu,
                    drag: Some(0),
                    ..Item::new(name)
                }
            })
            .collect();
        if items.is_empty() {
            items.push(Item::empty(gettext("No named workspaces")));
        }
        self.list.show(items);
    }
}
