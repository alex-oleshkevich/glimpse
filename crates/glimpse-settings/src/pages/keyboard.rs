use std::sync::LazyLock;

use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Kept, Output, picker, undo};
use crate::item::{Act, Event, Item, List, reposition, shift};
use crate::ui::ui;

const BADGE_MAX: usize = 4;
static LAYOUTS: LazyLock<[(String, &str); 12]> = LazyLock::new(|| {
    [
        (gettext("English (US)"), "us"),
        (gettext("English (UK)"), "gb"),
        (gettext("Belarusian"), "by"),
        (gettext("Czech"), "cz"),
        (gettext("French"), "fr"),
        (gettext("German"), "de"),
        (gettext("Italian"), "it"),
        (gettext("Lithuanian"), "lt"),
        (gettext("Polish"), "pl"),
        (gettext("Portuguese"), "pt"),
        (gettext("Spanish"), "es"),
        (gettext("Ukrainian"), "ua"),
    ]
});

ui!(View: adw::ToolbarView = "keyboard" {
    layouts: adw::PreferencesGroup,
    add: gtk::Button,
    layout_dialog: adw::Dialog,
    badge: adw::EntryRow,
});

ui!(AddDialog: adw::Dialog = "layout_add" {
    search: gtk::SearchEntry,
    results: adw::PreferencesGroup,
});

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    id: usize,
    badge: String,
}

impl Layout {
    fn new(id: usize) -> Self {
        Self {
            id,
            badge: LAYOUTS[id].1.to_uppercase(),
        }
    }
}

pub struct Keyboard {
    view: View,
    layouts: Vec<Layout>,
    selected: usize,
    list: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Layout(Event),
    AddDialog,
    Add(usize),
    Badge(String),
    Restore(Vec<Layout>),
}

#[relm4::component(pub)]
impl SimpleComponent for Keyboard {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            add {
                connect_clicked => Input::AddDialog,
            },
            #[template_child]
            badge {
                connect_apply[sender] => move |row| {
                    sender.input(Input::Badge(row.text().into()));
                },
            },
            #[template_child]
            layout_dialog {
                #[watch]
                set_title: model
                    .layouts
                    .get(model.selected)
                    .map_or("", |layout| &LAYOUTS[layout.id].0),
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Keyboard {
            view: root.clone(),
            layouts: vec![Layout::new(0), Layout::new(8)],
            selected: 0,
            list: List::new(&root.layouts, sender.input_sender(), Input::Layout),
        };
        let widgets = view_output!();
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Layout(Event::Activate(at)) => {
                self.selected = at.min(self.layouts.len() - 1);
                self.view.badge.set_text(&self.layouts[self.selected].badge);
                self.view.layout_dialog.present(Some(&*self.view));
            }
            Input::Layout(Event::Act(at, act)) => {
                let before = self.layouts.clone();
                shift(&mut self.layouts, at, act);
                if act == Act::Remove {
                    let message = Input::Restore(before);
                    let title = gettext("Layout removed");
                    let _ = sender.output(undo(title, sender.input_sender(), message));
                }
            }
            Input::Layout(Event::Drop { from, to, .. }) => reposition(&mut self.layouts, from, to),
            Input::Layout(_) => {}
            Input::AddDialog => {
                let ui = <AddDialog as relm4::WidgetTemplate>::init(());
                let names = LAYOUTS
                    .iter()
                    .map(|(name, code)| (name.clone(), (*code).into()))
                    .collect();
                let input = sender.input_sender().clone();
                picker(
                    &ui,
                    &*self.view,
                    &ui.search,
                    &ui.results,
                    names,
                    move |id| {
                        let _ = input.send(Input::Add(id));
                    },
                );
            }
            Input::Add(id) => {
                if self.layouts.iter().any(|layout| layout.id == id) {
                    let title = gettext("This layout is already in the list");
                    let _ = sender.output(Output::Toast(title));
                } else {
                    self.layouts.push(Layout::new(id));
                }
            }
            Input::Badge(badge) => {
                if let Some(layout) = self.layouts.get_mut(self.selected) {
                    layout.badge = badge.chars().take(BADGE_MAX).collect();
                }
            }
            Input::Restore(layouts) => self.layouts = layouts,
        }
        self.render();
    }
}

impl Kept for Keyboard {
    type State = Vec<Layout>;

    fn title() -> String {
        gettext("Layouts")
    }

    fn state(&self) -> Self::State {
        self.layouts.clone()
    }

    fn restore(state: Self::State) -> Input {
        Input::Restore(state)
    }
}

impl Keyboard {
    fn render(&mut self) {
        let count = self.layouts.len();
        let items = self
            .layouts
            .iter()
            .enumerate()
            .map(|(at, layout)| {
                let mut menu = Item::reorder(at == 0, at + 1 == count);
                if count > 1 {
                    menu.push((Act::Remove, gettext("Remove")));
                }
                Item {
                    value: layout.badge.clone(),
                    opens: true,
                    menu,
                    drag: Some(0),
                    ..Item::new(&LAYOUTS[layout.id].0)
                }
            })
            .collect();
        self.list.show(items);
    }
}
