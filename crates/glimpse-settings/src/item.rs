use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk4::{gdk, gio};
use relm4::factory::{DynamicIndex, FactoryComponent, FactorySender, FactoryVecDeque};
use relm4::prelude::*;

const TITLE_MAX: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Up,
    Down,
    First,
    Second,
    Third,
    Edit,
    Remove,
}

impl Act {
    const ALL: [Self; 7] = [
        Self::Up,
        Self::Down,
        Self::First,
        Self::Second,
        Self::Third,
        Self::Edit,
        Self::Remove,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::First => "first",
            Self::Second => "second",
            Self::Third => "third",
            Self::Edit => "edit",
            Self::Remove => "remove",
        }
    }
}

pub const NORMAL: f64 = 100.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Port {
    pub volume: f64,
    pub muted: bool,
}

pub fn speaker(port: Port) -> &'static str {
    match port {
        Port { muted: true, .. } => "audio-volume-muted-symbolic",
        Port { volume, .. } if volume > NORMAL => "audio-volume-overamplified-symbolic",
        Port { volume, .. } if volume > 66.0 => "audio-volume-high-symbolic",
        Port { volume, .. } if volume > 33.0 => "audio-volume-medium-symbolic",
        _ => "audio-volume-low-symbolic",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub icon: Option<&'static str>,
    pub value: String,
    pub keys: Option<String>,
    pub mark: Option<(&'static str, String)>,
    pub busy: bool,
    pub switch: Option<bool>,
    pub port: Option<Port>,
    pub button: Option<String>,
    pub opens: bool,
    pub activatable: bool,
    pub sensitive: bool,
    pub menu: Vec<(Act, String)>,
    pub drag: Option<u8>,
    pub drop: Option<u8>,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            icon: None,
            value: String::new(),
            keys: None,
            mark: None,
            busy: false,
            switch: None,
            port: None,
            button: None,
            opens: false,
            activatable: false,
            sensitive: true,
            menu: Vec::new(),
            drag: None,
            drop: None,
        }
    }
}

impl Item {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into().chars().take(TITLE_MAX).collect(),
            ..Self::default()
        }
    }

    pub fn empty(text: String) -> Self {
        Self {
            sensitive: false,
            ..Self::new(text)
        }
    }

    fn shape(&self) -> (Option<u8>, Option<u8>, bool) {
        (self.drag, self.drop, self.icon.is_some())
    }

    pub fn reorder(first: bool, last: bool) -> Vec<(Act, String)> {
        let mut menu = Vec::new();
        if !first {
            menu.push((Act::Up, gettext("Move Up")));
        }
        if !last {
            menu.push((Act::Down, gettext("Move Down")));
        }
        menu
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Activate(usize),
    Switch(usize, bool),
    Mute(usize, bool),
    Volume(usize, f64),
    Button(usize),
    Act(usize, Act),
    Drop {
        list: u8,
        from: usize,
        onto: u8,
        to: usize,
    },
}

#[derive(Debug)]
pub struct Row {
    item: Item,
    touched: Rc<Cell<bool>>,
    icon: gtk::Image,
}

fn menu_model(menu: &[(Act, String)]) -> gio::Menu {
    let model = gio::Menu::new();
    let section = gio::Menu::new();
    let removal = gio::Menu::new();
    for (act, label) in menu {
        let target = match act {
            Act::Remove => &removal,
            _ => &section,
        };
        target.append(Some(label), Some(&format!("row.{}", act.name())));
    }
    model.append_section(None, &section);
    model.append_section(None, &removal);
    model
}

#[relm4::factory(pub)]
impl FactoryComponent for Row {
    type Init = Item;
    type Input = ();
    type Output = Event;
    type CommandOutput = ();
    type ParentWidget = adw::PreferencesGroup;

    view! {
        #[root]
        adw::ActionRow {
            add_css_class: "item",
            set_use_markup: false,
            #[watch]
            set_title: &self.item.title,
            #[watch]
            set_subtitle: &self.item.subtitle,
            #[watch]
            set_sensitive: self.item.sensitive,
            #[watch]
            set_activatable: self.item.activatable || self.item.opens || self.item.switch.is_some(),
            connect_activated[sender, index, switch] => move |_| {
                if switch.is_visible() {
                    switch.set_active(!switch.is_active());
                } else {
                    let _ = sender.output(Event::Activate(index.current_index()));
                }
            },

            add_prefix = &gtk::ToggleButton {
                set_valign: gtk::Align::Center,
                set_tooltip_text: Some(&gettext("Mute")),
                add_css_class: "flat",
                #[watch]
                set_visible: self.item.port.is_some(),
                #[watch]
                #[block_signal(muted)]
                set_active: self.item.port.is_some_and(|port| port.muted),
                #[watch]
                set_icon_name: speaker(self.item.port.unwrap_or_default()),
                connect_toggled[sender, index, touched = self.touched.clone()] => move |button| {
                    touched.set(true);
                    let _ = sender.output(Event::Mute(index.current_index(), button.is_active()));
                } @muted,
            },
            add_suffix = &gtk::Scale {
                set_width_request: 220,
                set_hexpand: true,
                set_valign: gtk::Align::Center,
                #[watch]
                #[block_signal(moved)]
                set_range: (0.0, self.item.port.unwrap_or_default().volume.max(NORMAL)),
                #[watch]
                #[block_signal(moved)]
                set_value: self.item.port.unwrap_or_default().volume,
                update_property: &[gtk::accessible::Property::Label(&self.item.title)],
                #[watch]
                set_visible: self.item.port.is_some(),
                connect_value_changed[sender, index, touched = self.touched.clone()] => move |scale| {
                    touched.set(true);
                    let _ = sender.output(Event::Volume(index.current_index(), scale.value()));
                } @moved,
            },
            add_suffix = &adw::Spinner {
                #[watch]
                set_visible: self.item.busy,
            },
            add_suffix = &gtk::Label {
                add_css_class: "dimmed",
                set_ellipsize: gtk::pango::EllipsizeMode::End,
                #[watch]
                set_visible: !self.item.value.is_empty(),
                #[watch]
                set_label: &self.item.value,
            },
            add_suffix = &adw::ShortcutLabel::new("") {
                set_valign: gtk::Align::Center,
                set_disabled_text: &gettext("Not Set"),
                #[watch]
                set_visible: self.item.keys.is_some(),
                #[watch]
                set_accelerator: self.item.keys.as_deref().unwrap_or_default(),
            },
            add_suffix = &gtk::Image {
                #[watch]
                set_visible: self.item.mark.is_some(),
                #[watch]
                set_icon_name: self.item.mark.as_ref().map(|mark| mark.0),
                #[watch]
                set_tooltip_text: self.item.mark.as_ref().map(|mark| mark.1.as_str()),
            },
            add_suffix = &gtk::Button {
                set_valign: gtk::Align::Center,
                #[watch]
                set_visible: self.item.button.is_some(),
                #[watch]
                set_label: self.item.button.as_deref().unwrap_or_default(),
                connect_clicked[sender, index] => move |_| {
                    let _ = sender.output(Event::Button(index.current_index()));
                },
            },
            #[name = "switch"]
            add_suffix = &gtk::Switch {
                set_valign: gtk::Align::Center,
                #[watch]
                set_visible: self.item.switch.is_some(),
                #[watch]
                #[block_signal(switched)]
                set_active: self.item.switch.unwrap_or_default(),
                connect_active_notify[sender, index, touched = self.touched.clone()] => move |switch| {
                    touched.set(true);
                    if switch.is_visible() {
                        let _ = sender.output(Event::Switch(index.current_index(), switch.is_active()));
                    }
                } @switched,
            },
            add_suffix = &gtk::MenuButton {
                set_valign: gtk::Align::Center,
                set_icon_name: "view-more-symbolic",
                set_tooltip_text: Some(&gettext("More Actions")),
                add_css_class: "flat",
                #[watch]
                set_visible: !self.item.menu.is_empty(),
                #[watch]
                set_menu_model: Some(&menu_model(&self.item.menu)),
            },
            add_suffix = &gtk::Image {
                set_accessible_role: gtk::AccessibleRole::Presentation,
                set_icon_name: Some("go-next-symbolic"),
                #[watch]
                set_visible: self.item.opens,
            },
        }
    }

    fn init_model(item: Item, _: &DynamicIndex, _: FactorySender<Self>) -> Self {
        let icon = gtk::Image::new();
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        icon.set_icon_name(item.icon);
        Self {
            item,
            touched: Rc::default(),
            icon,
        }
    }

    fn init_widgets(
        &mut self,
        index: &DynamicIndex,
        root: Self::Root,
        _: &<Self::ParentWidget as relm4::factory::FactoryView>::ReturnedWidget,
        sender: FactorySender<Self>,
    ) -> Self::Widgets {
        let widgets = view_output!();
        if self.item.drag.is_some() {
            let handle = gtk::Image::from_icon_name("list-drag-handle-symbolic");
            handle.set_accessible_role(gtk::AccessibleRole::Presentation);
            handle.add_css_class("dimmed");
            root.add_prefix(&handle);
        }
        if self.item.icon.is_some() {
            root.add_prefix(&self.icon);
        }

        let actions = gio::SimpleActionGroup::new();
        for act in Act::ALL {
            let action = gio::SimpleAction::new(act.name(), None);
            let (output, index) = (sender.output_sender().clone(), index.clone());
            action.connect_activate(move |_, _| {
                let _ = output.send(Event::Act(index.current_index(), act));
            });
            actions.add_action(&action);
        }
        root.insert_action_group("row", Some(&actions));

        if let Some(list) = self.item.drag {
            let source = gtk::DragSource::builder()
                .actions(gdk::DragAction::MOVE)
                .build();
            let index = index.clone();
            source.connect_prepare(move |_, _, _| {
                let place = format!("{list}:{}", index.current_index());
                Some(gdk::ContentProvider::for_value(&place.to_value()))
            });
            source.connect_drag_begin(|source, _| {
                if let Some(row) = source.widget() {
                    source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0);
                }
            });
            root.add_controller(source);
        }
        if let Some(onto) = self.item.drag.or(self.item.drop) {
            let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
            let (output, index) = (sender.output_sender().clone(), index.clone());
            target.connect_drop(move |_, value, _, _| {
                let Some((list, from)) = value.get::<String>().ok().and_then(|place| parse(&place))
                else {
                    return false;
                };
                output
                    .send(Event::Drop {
                        list,
                        from,
                        onto,
                        to: index.current_index(),
                    })
                    .is_ok()
            });
            root.add_controller(target);
        }
        widgets
    }
}

fn parse(place: &str) -> Option<(u8, usize)> {
    let (list, from) = place.split_once(':')?;
    Some((list.parse().ok()?, from.parse().ok()?))
}

pub struct List {
    rows: FactoryVecDeque<Row>,
}

impl List {
    pub fn new<M: Send + 'static>(
        group: &adw::PreferencesGroup,
        sender: &relm4::Sender<M>,
        map: impl Fn(Event) -> M + Send + 'static,
    ) -> Self {
        Self {
            rows: FactoryVecDeque::builder()
                .launch(group.clone())
                .forward(sender, map),
        }
    }

    pub fn show(&mut self, items: Vec<Item>) {
        let mut rows = self.rows.guard();
        while rows.len() > items.len() {
            rows.pop_back();
        }
        for (at, item) in items.into_iter().enumerate() {
            let same_shape = rows.get(at).map(|row| row.item.shape() == item.shape());
            match same_shape {
                Some(true) => {
                    if (rows[at].touched.replace(false) || rows[at].item != item)
                        && let Some(row) = rows.get_mut(at)
                    {
                        row.icon.set_icon_name(item.icon);
                        row.item = item;
                    }
                }
                Some(false) => {
                    rows.remove(at);
                    rows.insert(at, item);
                }
                None => {
                    rows.push_back(item);
                }
            }
        }
    }
}

pub fn shift<T>(list: &mut Vec<T>, at: usize, act: Act) {
    match act {
        Act::Up if at > 0 && at < list.len() => list.swap(at, at - 1),
        Act::Down if at + 1 < list.len() => list.swap(at, at + 1),
        Act::Remove if at < list.len() => {
            list.remove(at);
        }
        _ => {}
    }
}

pub fn reposition<T>(list: &mut Vec<T>, from: usize, to: usize) {
    if from < list.len() {
        let moved = list.remove(from);
        list.insert(to.min(list.len()), moved);
    }
}
