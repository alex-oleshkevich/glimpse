mod about;
mod accessibility;
mod appearance;
mod apps;
mod bluetooth;
mod color;
mod datetime;
mod displays;
mod keyboard;
mod lock;
mod mouse;
mod network;
mod notifications;
mod panel;
mod power;
mod privacy;
mod region;
mod services;
mod shortcuts;
mod sound;
mod wallpaper;
mod wifi;
mod windows;

use std::any::Any;
use std::cell::Cell;
use std::ops::Deref;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use clap::ValueEnum;
use gettextrs::gettext;
use gtk4::{gio, glib};
use relm4::{Component, ComponentController, Controller};

use crate::bind::Bindings;
use crate::changes::Snapshot;
use crate::cli::Sample;
use crate::compositor::Compositor;
use crate::store::{Access, Store};
use crate::ui::Dialogs;

const SHOWN: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ValueEnum)]
pub enum Page {
    Wifi,
    Network,
    Bluetooth,
    Displays,
    Sound,
    Power,
    Color,
    Appearance,
    Wallpaper,
    Lock,
    Panel,
    Notifications,
    Services,
    Keyboard,
    Mouse,
    Shortcuts,
    Windows,
    Apps,
    Privacy,
    Accessibility,
    Datetime,
    Region,
    About,
}

impl Page {
    pub fn ready(self) -> bool {
        matches!(
            self,
            Self::Displays
                | Self::Sound
                | Self::Power
                | Self::Appearance
                | Self::Wallpaper
                | Self::Lock
                | Self::Notifications
                | Self::Services
                | Self::Keyboard
                | Self::Mouse
                | Self::Shortcuts
                | Self::Apps
                | Self::Datetime
                | Self::About
        )
    }
}

pub struct Undo(pub Box<dyn Fn() + Send>);

impl std::fmt::Debug for Undo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Undo")
    }
}

#[derive(Debug)]
pub enum Output {
    Toast(String),
    Undo(String, Undo),
}

pub fn undo<M: Clone + Send + 'static>(
    title: String,
    sender: &relm4::Sender<M>,
    message: M,
) -> Output {
    let sender = sender.clone();
    Output::Undo(
        title,
        Undo(Box::new(move || {
            let _ = sender.send(message.clone());
        })),
    )
}

pub struct Loaded {
    pub view: adw::ToolbarView,
    pub dialogs: Vec<adw::Dialog>,
    pub defaults: Snapshot,
    pub lists: Option<Lists>,
    pub bindings: Option<Rc<Bindings>>,
    _controller: Rc<dyn Any>,
}

pub trait Kept: Component {
    type State: Clone + PartialEq + 'static;

    fn title() -> String;
    fn state(&self) -> Self::State;
    fn restore(state: Self::State) -> Self::Input;
}

pub type Restore = Rc<dyn Fn()>;

pub struct Lists {
    pub title: String,
    pub reset: Restore,
    pub current: Box<dyn Fn() -> Restore>,
    pub changed: Box<dyn Fn() -> bool>,
}

impl Lists {
    fn new<C: Kept>(controller: &Rc<Controller<C>>) -> Self {
        let restore = {
            let controller = Rc::clone(controller);
            move |state: C::State| -> Restore {
                let controller = Rc::clone(&controller);
                Rc::new(move || controller.emit(C::restore(state.clone())))
            }
        };
        let default = controller.model().state();
        let (now, held) = (Rc::clone(controller), Rc::clone(controller));
        Self {
            title: C::title(),
            reset: restore(default.clone()),
            current: Box::new(move || restore(now.model().state())),
            changed: Box::new(move || held.model().state() != default),
        }
    }

    pub fn current(&self) -> Restore {
        (self.current)()
    }

    pub fn changed(&self) -> bool {
        (self.changed)()
    }
}

pub fn general(dialogs: &[adw::Dialog]) -> impl Iterator<Item = &adw::Dialog> {
    dialogs
        .iter()
        .filter(|dialog| !dialog.has_css_class("item"))
}

fn launch<C>(init: C::Init, sender: &relm4::Sender<Output>) -> Loaded
where
    C: Component<Output = Output>,
    C::Root: Deref<Target = adw::ToolbarView> + Dialogs,
{
    start::<C>(init, sender).1
}

fn launch_kept<C>(init: C::Init, sender: &relm4::Sender<Output>) -> Loaded
where
    C: Kept<Output = Output>,
    C::Root: Deref<Target = adw::ToolbarView> + Dialogs,
{
    let (controller, mut loaded) = start::<C>(init, sender);
    loaded.lists = Some(Lists::new(&controller));
    loaded
}

fn launch_bound<C>(
    (store, compositor): (&Rc<Store>, &Rc<Compositor>),
    sender: &relm4::Sender<Output>,
) -> Loaded
where
    C: Component<Init = Rc<Bindings>, Output = Output>,
    C::Root: Deref<Target = adw::ToolbarView> + Dialogs,
{
    let bindings = Rc::new(Bindings::new(store, compositor));
    let mut loaded = launch::<C>(Rc::clone(&bindings), sender);
    let unbound = bindings.is_empty();
    if bindings.follows_compositor() {
        loaded.view.add_top_bar(&compositor.banner());
    }
    loaded.bindings = Some(bindings);
    if unbound {
        return loaded;
    }
    let banner = adw::Banner::new("");
    loaded.view.add_top_bar(&banner);
    let file = store.file().map(gio::File::for_path);
    banner.connect_button_clicked(move |banner| {
        let window = banner.root().and_downcast::<gtk4::Window>();
        gtk4::FileLauncher::new(file.as_ref()).launch(
            window.as_ref(),
            gio::Cancellable::NONE,
            |opened| {
                if let Err(error) = opened {
                    tracing::warn!(%error, "cannot open the configuration");
                }
            },
        );
    });
    store.connect_changed(move |store| {
        let access = store.access();
        banner.set_revealed(access != Access::Ready);
        match access {
            Access::Ready => {}
            Access::Invalid => {
                banner.set_title(&gettext("Your configuration has an error"));
                banner.set_button_label(Some(&gettext("Open File")));
            }
            Access::ReadOnly => {
                banner.set_title(&gettext("Your configuration is read-only"));
                banner.set_button_label(None);
            }
        }
    });
    loaded
}

fn start<C>(init: C::Init, sender: &relm4::Sender<Output>) -> (Rc<Controller<C>>, Loaded)
where
    C: Component<Output = Output>,
    C::Root: Deref<Target = adw::ToolbarView> + Dialogs,
{
    let controller = Rc::new(
        C::builder()
            .launch(init)
            .forward(sender, std::convert::identity),
    );
    let view = (**controller.widget()).clone();
    let dialogs = controller.widget().dialogs().to_vec();
    let open = gio::SimpleAction::new("open", Some(glib::VariantTy::STRING));
    open.connect_activate({
        let (view, dialogs) = (view.downgrade(), dialogs.clone());
        move |_, name| {
            let name = name.and_then(|name| name.str());
            let dialog = dialogs
                .iter()
                .find(|dialog| dialog.buildable_id().as_deref() == name);
            if let (Some(dialog), Some(view)) = (dialog, view.upgrade()) {
                dialog.present(Some(&view));
            }
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&open);
    view.insert_action_group("dialog", Some(&actions));
    let mut roots = vec![view.clone().upcast()];
    roots.extend(general(&dialogs).map(|dialog| dialog.clone().upcast()));
    let loaded = Loaded {
        defaults: Snapshot::take(&roots),
        view,
        dialogs,
        lists: None,
        bindings: None,
        _controller: controller.clone(),
    };
    (controller, loaded)
}

pub fn load(
    page: Page,
    sample: Sample,
    live: (&Rc<Store>, &Rc<Compositor>),
    sender: &relm4::Sender<Output>,
) -> Loaded {
    match page {
        Page::Wifi => launch::<wifi::Wifi>(sample.adapters, sender),
        Page::Network => launch::<network::Network>((), sender),
        Page::Bluetooth => launch::<bluetooth::Bluetooth>(sample.adapters, sender),
        Page::Displays => launch_bound::<displays::Displays>(live, sender),
        Page::Sound => launch_bound::<sound::Sound>(live, sender),
        Page::Power => launch_bound::<power::Power>(live, sender),
        Page::Color => launch::<color::Color>(sample.compositor, sender),
        Page::Appearance => launch_bound::<appearance::Appearance>(live, sender),
        Page::Wallpaper => launch_bound::<wallpaper::Wallpaper>(live, sender),
        Page::Lock => launch_bound::<lock::Lock>(live, sender),
        Page::Panel => launch_kept::<panel::Panel>((), sender),
        Page::Notifications => launch_bound::<notifications::Notifications>(live, sender),
        Page::Services => launch_bound::<services::Services>(live, sender),
        Page::Keyboard => launch_bound::<keyboard::Keyboard>(live, sender),
        Page::Mouse => launch_bound::<mouse::Mouse>(live, sender),
        Page::Shortcuts => launch_bound::<shortcuts::Shortcuts>(live, sender),
        Page::Windows => launch_kept::<windows::Windows>((), sender),
        Page::Apps => launch_bound::<apps::Apps>(live, sender),
        Page::Privacy => launch::<privacy::Privacy>((), sender),
        Page::Accessibility => launch::<accessibility::Accessibility>((), sender),
        Page::Datetime => launch_bound::<datetime::Datetime>(live, sender),
        Page::Region => launch::<region::Region>((), sender),
        Page::About => launch::<about::About>(sample, sender),
    }
}

fn later<M: 'static>(delay: u64, sender: &relm4::Sender<M>, message: M) {
    let sender = sender.clone();
    gtk4::glib::timeout_add_local_once(Duration::from_millis(delay), move || {
        let _ = sender.send(message);
    });
}

fn reveal(combo: &adw::ComboRow, target: &impl IsA<gtk4::Widget>, shown: fn(u32) -> bool) {
    let target = target.clone();
    target.set_visible(shown(combo.selected()));
    combo.connect_selected_notify(move |combo| target.set_visible(shown(combo.selected())));
}

fn pick_from(row: &adw::ComboRow, names: &[&str]) {
    row.set_model(Some(&choices(names)));
    row.set_visible(names.len() > 1);
}

fn offer(row: &adw::ComboRow, names: &[String], selected: Option<usize>) {
    let same = row
        .model()
        .and_downcast::<gtk4::StringList>()
        .is_some_and(|held| {
            held.n_items() as usize == names.len()
                && (0..).zip(names).all(|(at, name)| {
                    held.string(at)
                        .is_some_and(|text| text.as_str() == name.as_str())
                })
        });
    if !same {
        if row.list_factory().is_none() {
            row.set_list_factory(Some(&whole_names(row)));
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        row.set_model(Some(&choices(&names)));
    }
    row.set_selected(selected.map_or(gtk4::INVALID_LIST_POSITION, |at| at as u32));
}

fn whole_names(row: &adw::ComboRow) -> gtk4::SignalListItemFactory {
    let factory = gtk4::SignalListItemFactory::new();
    let row = row.downgrade();
    factory.connect_setup(move |_, item| {
        if let Some(item) = item.downcast_ref::<gtk4::ListItem>()
            && let Some(row) = row.upgrade()
        {
            let label = gtk4::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(40)
                .build();
            let mark = gtk4::Image::from_icon_name("object-select-symbolic");
            gtk4::ClosureExpression::with_callback(
                [
                    row.property_expression_weak("selected-item"),
                    item.property_expression_weak("item"),
                ],
                |values| {
                    let object = |at: usize| values[at].get::<Option<gtk4::glib::Object>>().ok();
                    object(1) == object(2)
                },
            )
            .bind(&mark, "visible", gtk4::Widget::NONE);
            let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            line.append(&label);
            line.append(&mark);
            item.set_child(Some(&line));
        }
    });
    factory.connect_bind(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk4::ListItem>()
            && let Some(name) = item.item().and_downcast::<gtk4::StringObject>()
            && let Some(label) = item
                .child()
                .and_then(|line| line.first_child())
                .and_downcast::<gtk4::Label>()
        {
            label.set_label(&name.string());
        }
    });
    factory
}

fn choices(names: &[&str]) -> gtk4::StringList {
    gtk4::StringList::new(names)
}

fn choose_file(row: &adw::ComboRow, at: u32, title: String) {
    row.set_use_markup(false);
    row.set_subtitle_lines(1);
    let last = Cell::new(row.selected());
    row.connect_selected_notify(move |row| {
        if row.selected() != at {
            last.set(row.selected());
            row.set_subtitle("");
            return;
        }
        if !row.is_mapped() {
            return;
        }
        let window = row.root().and_downcast::<gtk4::Window>();
        let (weak, before) = (row.downgrade(), last.get());
        gtk4::FileDialog::builder().title(&title).build().open(
            window.as_ref(),
            gio::Cancellable::NONE,
            move |file| {
                let Some(row) = weak.upgrade() else { return };
                match file.ok().and_then(|file| file.basename()) {
                    Some(name) => row.set_subtitle(&name.to_string_lossy()),
                    None => row.set_selected(before),
                }
            },
        );
    });
}

fn attempt(
    sender: &relm4::Sender<Output>,
    done: Option<String>,
    failed: String,
    work: impl Future<Output = anyhow::Result<()>> + Send + 'static,
) {
    let sender = sender.clone();
    relm4::spawn(async move {
        let toast = match work.await {
            Ok(()) => done,
            Err(error) => {
                tracing::warn!("{error:#}");
                Some(failed)
            }
        };
        if let Some(toast) = toast {
            let _ = sender.send(Output::Toast(toast));
        }
    });
}

pub fn glimpse_is_dark(config: &glimpse_config::Config) -> bool {
    match config.appearance.color_scheme {
        glimpse_config::ColorScheme::Dark => true,
        glimpse_config::ColorScheme::Light => false,
        glimpse_config::ColorScheme::Desktop => adw::StyleManager::default().is_dark(),
    }
}

fn displays(widget: &impl IsA<gtk4::Widget>) -> Vec<(String, String)> {
    let monitors = widget.display().monitors();
    (0..monitors.n_items())
        .filter_map(|at| monitors.item(at).and_downcast::<gtk4::gdk::Monitor>())
        .filter_map(|monitor| {
            let connector = monitor.connector()?.to_string();
            let label = match monitor.model() {
                Some(model) => format!("{} ({connector})", glimpse_utils::clean(&model, 60)),
                None => connector.clone(),
            };
            Some((connector, label))
        })
        .collect()
}

pub fn pick_picture(
    parent: &impl IsA<gtk4::Widget>,
    title: &str,
    picked: impl FnOnce(Option<PathBuf>) + 'static,
) {
    let images = gtk4::FileFilter::new();
    images.add_mime_type("image/*");
    images.set_name(Some(&gettext("Pictures")));
    let window = parent.root().and_downcast::<gtk4::Window>();
    gtk4::FileDialog::builder()
        .title(title)
        .default_filter(&images)
        .build()
        .open(window.as_ref(), gio::Cancellable::NONE, move |file| {
            picked(file.ok().and_then(|file| file.path()));
        });
}

fn choose_folder(row: &adw::ActionRow, title: String) {
    row.set_use_markup(false);
    row.set_subtitle_lines(1);
    row.connect_activated(move |row| {
        let window = row.root().and_downcast::<gtk4::Window>();
        let weak = row.downgrade();
        gtk4::FileDialog::builder()
            .title(&title)
            .build()
            .select_folder(window.as_ref(), gio::Cancellable::NONE, move |folder| {
                if let Some(row) = weak.upgrade()
                    && let Some(name) = folder.ok().and_then(|folder| folder.basename())
                {
                    row.set_subtitle(&name.to_string_lossy());
                }
            });
    });
}

fn prompt(
    dialog: &adw::Dialog,
    parent: &impl IsA<gtk4::Widget>,
    cancel: &gtk4::Button,
    accept: &gtk4::Button,
    accepted: impl Fn() + 'static,
) {
    let weak = dialog.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    let weak = dialog.downgrade();
    accept.connect_clicked(move |_| {
        accepted();
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    dialog.set_default_widget(Some(accept));
    dialog.present(Some(parent));
}

fn require(entries: &[&adw::EntryRow], accept: &gtk4::Button) {
    let all: Vec<_> = entries.iter().map(|entry| entry.downgrade()).collect();
    let accept = accept.downgrade();
    let check = std::rc::Rc::new(move || {
        let filled = all
            .iter()
            .filter_map(|entry| entry.upgrade())
            .all(|entry| !entry.text().trim().is_empty());
        if let Some(accept) = accept.upgrade() {
            accept.set_sensitive(filled);
        }
    });
    check();
    for entry in entries {
        let check = std::rc::Rc::clone(&check);
        entry.connect_changed(move |_| check());
    }
}

fn picker(
    dialog: &adw::Dialog,
    parent: &impl IsA<gtk4::Widget>,
    search: &gtk4::SearchEntry,
    results: &adw::PreferencesGroup,
    names: Vec<(String, String)>,
    picked: impl Fn(usize) + 'static,
) {
    let picked = std::rc::Rc::new(picked);
    let mut rows = Vec::new();
    for (at, (title, subtitle)) in names.into_iter().enumerate() {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&title)
            .subtitle(&subtitle)
            .activatable(true)
            .build();
        row.add_suffix(&gtk4::Image::from_icon_name("list-add-symbolic"));
        let (picked, dialog) = (std::rc::Rc::clone(&picked), dialog.downgrade());
        row.connect_activated(move |_| {
            picked(at);
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        results.add(&row);
        rows.push((
            row.downgrade(),
            format!("{title} {subtitle}").to_lowercase(),
        ));
    }
    let nothing = adw::ActionRow::builder()
        .title(gettext("No Results"))
        .sensitive(false)
        .visible(false)
        .build();
    results.add(&nothing);
    let nothing = nothing.downgrade();
    search.connect_search_changed(move |search| {
        let wanted = search.text().to_lowercase();
        let mut any = false;
        for (row, text) in &rows {
            let shown = text.contains(wanted.trim());
            any |= shown;
            if let Some(row) = row.upgrade() {
                row.set_visible(shown);
            }
        }
        if let Some(nothing) = nothing.upgrade() {
            nothing.set_visible(!any);
        }
    });
    dialog.present(Some(parent));
    search.grab_focus();
}
