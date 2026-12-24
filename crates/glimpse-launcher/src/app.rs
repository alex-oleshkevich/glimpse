use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use gettextrs::gettext;
use glimpse_config::{
    Config, Documents, LauncherConfig, PANEL_STYLESHEET, Reload, Theme, watch_config, watch_theme,
};
use glimpse_dbus::{Buses, DEADLINE, freedesktop_notifications::FreedesktopNotificationsProxy};
use glimpse_widgets::{Styles, actions::ComponentActions, color_scheme};
use gtk4::{accessible, gdk, gio, glib, graphene, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use relm4::{ComponentParts, ComponentSender, SimpleComponent};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use zbus::zvariant::Value;

use crate::host::{
    Command, Envelope, Event, Host, Outcome, PageKind, RowKey, Scope, Step, Tick, TickKind, View,
};
use crate::keys;
use crate::remote;
use crate::ui::{ActionsMenu, GridPage, ListPage};

const FOOTER_FOR: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum Input {
    Show(Option<String>),
    Hide,
    Toggle,
    Text,
    Key(keys::Command, String),
    Click(RowKey),
    Chosen(String),
    MenuClosed,
    Back,
    Outside(f64, f64),
    Plugin(Envelope),
    Remote(remote::Change),
    Tick(Tick),
    Frame,
    More,
    FooterFaded,
    Config(Box<Config>),
    ConfigVerdict(Result<(), String>),
    Theme(Reload<Theme>),
    Token(oneshot::Sender<Option<String>>),
}

pub struct Init {
    pub config: Config,
    pub failure: Option<String>,
    pub theme: Theme,
    pub session: zbus::Connection,
    pub buses: Buses,
    pub inbox: relm4::Receiver<Input>,
    pub version: &'static str,
}

enum Page {
    List(ListPage),
    Grid(GridPage),
}

impl Page {
    fn widget(&self) -> gtk4::Widget {
        match self {
            Self::List(page) => page.clone().upcast(),
            Self::Grid(page) => page.clone().upcast(),
        }
    }

    fn show(&self, view: &View) {
        match self {
            Self::List(page) => page.show(view),
            Self::Grid(page) => page.show(view),
        }
    }

    fn step(&self) -> usize {
        match self {
            Self::List(page) => page.page_step(),
            Self::Grid(page) => page.page_step(),
        }
    }

    fn controlled(&self) -> gtk4::Widget {
        match self {
            Self::List(page) => page.list(),
            Self::Grid(page) => page.grid(),
        }
    }

    fn selected(&self) -> Option<gtk4::Widget> {
        match self {
            Self::List(page) => page.selected_widget(),
            Self::Grid(page) => page.selected_widget(),
        }
    }
}

struct Parts {
    card: gtk4::Box,
    back: gtk4::Button,
    entry: gtk4::SearchEntry,
    spinner: gtk4::Spinner,
    pages: gtk4::Stack,
    status: gtk4::Label,
    actions: gtk4::MenuButton,
}

impl Parts {
    fn load() -> Self {
        let builder = crate::ui::built("window");
        Self {
            card: crate::ui::part(&builder, "card"),
            back: crate::ui::part(&builder, "back"),
            entry: crate::ui::part(&builder, "entry"),
            spinner: crate::ui::part(&builder, "spinner"),
            pages: crate::ui::part(&builder, "pages"),
            status: crate::ui::part(&builder, "status"),
            actions: crate::ui::part(&builder, "actions"),
        }
    }
}

pub struct App {
    window: gtk4::Window,
    parts: Parts,
    menu: ActionsMenu,
    host: Host,
    pages: Vec<(Scope, Page)>,
    view: Option<View>,
    typed: String,
    waiting: Option<keys::Command>,
    kind: Rc<Cell<PageKind>>,
    fade: Option<glib::SourceId>,
    dirty: bool,
    session: zbus::Connection,
    config: Config,
    theme: Theme,
    styles: Styles,
    actions: ComponentActions,
    theme_watch: JoinHandle<()>,
    remotes: watch::Sender<LauncherConfig>,
    _apps: gio::AppInfoMonitor,
}

#[relm4::component(pub)]
impl SimpleComponent for App {
    type Init = Init;
    type Input = Input;
    type Output = ();

    view! {
        #[root]
        gtk4::Window {
            add_css_class: "launcher-surface",
            set_decorated: false,
            set_child: Some(&parts.card),
        }
    }

    fn init(init: Init, root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        root.init_layer_shell();
        root.set_namespace(Some("glimpse-launcher"));
        root.set_layer(Layer::Overlay);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            root.set_anchor(edge, true);
        }
        root.set_exclusive_zone(-1);
        root.set_keyboard_mode(KeyboardMode::None);

        let parts = Parts::load();
        let menu = ActionsMenu::new();
        parts.actions.set_popover(Some(&menu));

        let actions = ComponentActions::install(
            &relm4::main_application(),
            init.version,
            init.failure.clone().map_or(Ok(()), Err),
        );
        watch_configuration(init.config.clone(), init.failure, sender.clone());
        let theme_watch = watch_styles(&init.config.appearance.theme, init.theme.clone(), &sender);
        forward(init.inbox, &sender);

        let events = relay(&sender, Input::Plugin);
        let ticks = relay(&sender, Input::Tick);
        let tokens = relay(&sender, Input::Token);
        let changes = relay(&sender, Input::Remote);
        let apps_changed = Arc::new(Notify::new());
        let host = Host::new(
            crate::builtin::plugins(
                &events,
                &init.session,
                &init.buses,
                &init.config,
                tokens,
                apps_changed.clone(),
            ),
            ticks,
        );
        let apps = gio::AppInfoMonitor::get();
        let (remotes, tables) = watch::channel(init.config.launcher.clone());
        let rescan = remotes.clone();
        apps.connect_changed(move |_| {
            apps_changed.notify_one();
            rescan.send_modify(|_| ());
        });

        let kind = Rc::new(Cell::new(PageKind::List));
        connect(&root, &parts, &menu, &kind, &sender);

        let widgets = view_output!();
        let styles = Styles::install(color_scheme(init.config.appearance.color_scheme));
        let mut model = Self {
            window: root.clone(),
            parts,
            menu,
            host,
            pages: Vec::new(),
            view: None,
            typed: String::new(),
            waiting: None,
            kind,
            fade: None,
            dirty: false,
            session: init.session,
            config: init.config,
            theme: init.theme,
            styles,
            actions,
            theme_watch,
            remotes,
            _apps: apps,
        };
        model.reload_styles();
        model.flush_now(&sender);
        root.present();
        root.set_visible(false);
        let session = model.session.clone();
        tokio::spawn(remote::serve(
            tables,
            session,
            remote::discover,
            events,
            changes,
        ));
        ComponentParts { model, widgets }
    }

    fn update(&mut self, input: Input, sender: ComponentSender<Self>) {
        match input {
            Input::Show(query) => self.show(query, &sender),
            Input::Hide => self.hide(&sender),
            Input::Toggle if self.window.is_visible() => self.hide(&sender),
            Input::Toggle => self.show(None, &sender),
            Input::Text | Input::Key(..) | Input::Click(_) | Input::Chosen(_)
                if !self.window.is_visible() => {}
            Input::Text => self.take_typed(&sender),
            Input::Key(command, pressed) => {
                let text = self.parts.entry.text();
                let before = text != self.typed && text.starts_with(&pressed);
                self.take(if before { &pressed } else { &text }, &sender);
                if self.dirty {
                    self.flush_now(&sender);
                }
                self.key(command, &sender);
            }
            Input::Click(key) => {
                self.flush(&sender);
                let Some(moved) = self.host.select(key) else {
                    return;
                };
                self.changed(moved.then_some(()), &sender);
                self.activate(None, &sender);
                self.focus_entry();
            }
            Input::Chosen(action) => {
                let offered = self.view.as_ref().and_then(|view| view.selected.clone());
                self.flush(&sender);
                self.focus_entry();
                let Some(moved) = offered.and_then(|key| self.host.select(key)) else {
                    return;
                };
                self.changed(moved.then_some(()), &sender);
                self.activate(Some(&action), &sender);
            }
            Input::MenuClosed if self.window.is_visible() => {
                self.parts.entry.grab_focus();
            }
            Input::MenuClosed => {}
            Input::Back => {
                self.flush(&sender);
                self.back(&sender);
                self.focus_entry();
            }
            Input::Outside(..) if self.menu.is_visible() => {}
            Input::Outside(x, y) => {
                let inside = self
                    .parts
                    .card
                    .compute_bounds(&self.window)
                    .is_some_and(|bounds| {
                        bounds.contains_point(&graphene::Point::new(x as f32, y as f32))
                    });
                if !inside {
                    self.hide(&sender);
                }
            }
            Input::Plugin(envelope) => {
                let answer = matches!(envelope.event, Event::Answer { .. });
                let (changed, command) = self.host.apply(envelope);
                self.changed(changed, &sender);
                self.run(command, &sender);
                if answer && let Some(command) = self.waiting.take() {
                    self.flush_now(&sender);
                    self.key(command, &sender);
                }
            }
            Input::Remote(change) => {
                match change {
                    remote::Change::Attach(plugin) => {
                        self.host.attach(plugin, self.window.is_visible());
                    }
                    remote::Change::Detach(id) => {
                        self.waiting = None;
                        self.host.detach(id);
                    }
                }
                self.changed(Some(()), &sender);
            }
            Input::Tick(tick) => {
                let changed = self.host.tick(tick);
                if changed.is_some() && tick.kind == TickKind::Timeout {
                    self.waiting = None;
                }
                self.changed(changed, &sender);
            }
            Input::Frame => self.flush(&sender),
            Input::More => self.changed(Some(()), &sender),
            Input::FooterFaded => {
                self.fade = None;
                self.sync_footer();
            }
            Input::Config(config) => self.configure(*config, &sender),
            Input::ConfigVerdict(verdict) => self.actions.report(verdict),
            Input::Theme(Reload::Changed(theme)) => {
                self.theme = theme;
                self.reload_styles();
            }
            Input::Theme(Reload::Recovered) => tracing::info!("stylesheet recovered"),
            Input::Theme(Reload::Rejected(reason)) => {
                tracing::error!(%reason, "stylesheet rejected");
            }
            Input::Token(reply) => {
                let token = self
                    .window
                    .is_visible()
                    .then(glimpse_widgets::activation_token)
                    .flatten();
                let _ = reply.send(token);
            }
        }
    }
}

impl App {
    fn show(&mut self, query: Option<String>, sender: &ComponentSender<Self>) {
        let shown = self.window.is_visible();
        match (shown, query) {
            (false, query) => {
                self.host.shown(query.as_deref());
                self.flush_now(sender);
            }
            (true, Some(query)) => {
                self.take_typed(sender);
                while self.host.pop().is_some() {}
                self.search(&query, sender);
            }
            (true, None) => {}
        }
        if !shown {
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
            self.window.present();
        }
        self.parts.entry.grab_focus();
        if !shown {
            self.parts.entry.set_position(-1);
        }
    }

    fn hide(&mut self, sender: &ComponentSender<Self>) {
        if !self.window.is_visible() {
            return;
        }
        self.menu.popdown();
        self.waiting = None;
        self.host.hidden();
        self.stop_fade();
        GtkWindowExt::set_focus(&self.window, None::<&gtk4::Widget>);
        self.typed = self.parts.entry.text().into();
        self.flush_now(sender);
        self.view = None;
        if self.window.is_layer_window() {
            self.window.set_keyboard_mode(KeyboardMode::None);
        }
        self.window.set_visible(false);
    }

    fn focus_entry(&self) {
        if !self.window.is_visible() {
            return;
        }
        if let Some(text) = self
            .parts
            .entry
            .delegate()
            .and_then(|delegate| delegate.downcast::<gtk4::Text>().ok())
            && !text.has_focus()
        {
            text.grab_focus_without_selecting();
        }
    }

    fn back(&mut self, sender: &ComponentSender<Self>) {
        self.waiting = None;
        let popped = self.host.pop();
        self.changed(popped, sender);
    }

    fn search(&mut self, text: &str, sender: &ComponentSender<Self>) {
        self.waiting = None;
        self.host.search(text);
        self.changed(Some(()), sender);
    }

    fn changed(&mut self, changed: Option<()>, sender: &ComponentSender<Self>) {
        if changed.is_none() || self.dirty {
            return;
        }
        self.dirty = true;
        let input = sender.input_sender().clone();
        self.window.add_tick_callback(move |_, _| {
            let _ = input.send(Input::Frame);
            glib::ControlFlow::Break
        });
    }

    fn flush(&mut self, sender: &ComponentSender<Self>) {
        self.take_typed(sender);
        if self.dirty {
            self.flush_now(sender);
        }
    }

    fn take_typed(&mut self, sender: &ComponentSender<Self>) {
        let text = self.parts.entry.text();
        self.take(&text, sender);
    }

    fn take(&mut self, text: &str, sender: &ComponentSender<Self>) {
        if text == self.typed {
            return;
        }
        let wanted = rebase(text, &self.typed, self.host.text());
        self.typed = text.to_owned();
        if let Some(wanted) = wanted {
            self.search(&wanted, sender);
        }
    }

    fn flush_now(&mut self, sender: &ComponentSender<Self>) {
        self.dirty = false;
        let view = self.host.view();
        self.render(view, sender);
    }

    fn step(&self) -> usize {
        self.pages.last().map_or(1, |(_, page)| page.step())
    }

    fn key(&mut self, command: keys::Command, sender: &ComponentSender<Self>) {
        let runs = matches!(
            command,
            keys::Command::Primary | keys::Command::Secondary | keys::Command::Open
        );
        self.waiting = (runs && self.host.outdated()).then_some(command);
        if self.waiting.is_some() {
            return;
        }
        let moved = match command {
            keys::Command::Step(step) => {
                let paged = matches!(step, Step::PageUp | Step::PageDown);
                self.host
                    .navigate(step, if paged { self.step() } else { 0 })
            }
            keys::Command::Nth(nth) => {
                if let Some(()) = self.host.navigate(Step::Nth(nth), 0) {
                    self.changed(Some(()), sender);
                    self.activate(None, sender);
                }
                return;
            }
            keys::Command::Primary => return self.activate(None, sender),
            keys::Command::Secondary => {
                let second = self
                    .selected_row()
                    .and_then(|row| row.actions.get(1))
                    .filter(|action| !action.destructive)
                    .map(|action| action.id.clone());
                if let Some(second) = second {
                    self.activate(Some(&second), sender);
                }
                return;
            }
            keys::Command::Actions => {
                if self.parts.actions.is_sensitive() {
                    self.parts.actions.popup();
                }
                return;
            }
            keys::Command::Open => {
                if self.selected_row().is_some_and(|row| row.pushes()) {
                    self.activate(None, sender);
                } else if self.parts.actions.is_sensitive() {
                    self.parts.actions.grab_focus();
                }
                return;
            }
            keys::Command::Escape => {
                if !self.host.text().is_empty() {
                    return self.search("", sender);
                } else if self.pages.len() > 1 {
                    self.host.pop()
                } else {
                    return self.hide(sender);
                }
            }
            keys::Command::BackspaceEmpty => self.host.pop(),
        };
        self.changed(moved, sender);
    }

    fn activate(&mut self, action: Option<&str>, sender: &ComponentSender<Self>) {
        self.waiting = None;
        let (changed, command) = self.host.activate(action);
        self.changed(changed, sender);
        self.run(command, sender);
    }

    fn run(&mut self, command: Option<Command>, sender: &ComponentSender<Self>) {
        match command {
            None => {}
            Some(Command::Copy(text)) => {
                self.window.clipboard().set_text(&text);
                self.message(gettext("Copied"), sender);
            }
            Some(Command::Secret(text)) => {
                let secret = gdk::ContentProvider::new_union(&[
                    gdk::ContentProvider::for_value(&text.to_value()),
                    gdk::ContentProvider::for_bytes(
                        glimpse_utils::SENSITIVE_HINT,
                        &glib::Bytes::from_static(b"secret"),
                    ),
                ]);
                if self.window.clipboard().set_content(Some(&secret)).is_ok() {
                    self.message(gettext("Copied"), sender);
                }
            }
            Some(Command::Status(message)) => self.message(message, sender),
            Some(Command::Notify(message)) => notify(&self.session, message, ""),
            Some(Command::Hide) => self.hide(sender),
            Some(Command::Open(uri, from, activation)) => {
                let sender = sender.input_sender().clone();
                let session = self.session.clone();
                glib::spawn_future_local(async move {
                    let context = None::<&gio::AppLaunchContext>;
                    let opened = gio::AppInfo::launch_default_for_uri_future(&uri, context).await;
                    if let Err(error) = opened {
                        let summary = gettext("Could not open the link");
                        return notify(&session, summary, &error.to_string());
                    }
                    let event = Event::Finished {
                        activation,
                        outcome: Outcome::Hide,
                    };
                    let _ = sender.send(Input::Plugin(Envelope { from, event }));
                });
            }
        }
    }

    fn message(&mut self, message: String, sender: &ComponentSender<Self>) {
        self.stop_fade();
        self.parts.status.set_text(&message);
        let sender = sender.input_sender().clone();
        self.fade = Some(glib::timeout_add_local_once(FOOTER_FOR, move || {
            let _ = sender.send(Input::FooterFaded);
        }));
    }

    fn stop_fade(&mut self) {
        if let Some(fade) = self.fade.take()
            && let Some(source) = glib::MainContext::default().find_source_by_id(&fade)
        {
            source.destroy();
        }
    }

    fn selected_row(&self) -> Option<&crate::host::RowSpec> {
        self.view.as_ref()?.selected_row()
    }

    fn sync_footer(&self) {
        if self.fade.is_some() {
            return;
        }
        let crumb = self
            .view
            .as_ref()
            .and_then(|view| view.title.clone())
            .unwrap_or_default();
        if self.parts.status.text() != crumb {
            self.parts.status.set_text(&crumb);
        }
    }

    fn render(&mut self, view: View, sender: &ComponentSender<Self>) {
        self.kind.set(view.kind);
        let last = self.view.as_ref();
        if self.menu.is_visible() && last.is_some_and(|last| last.selected != view.selected) {
            self.menu.popdown();
        }
        let page = self.page(&view, sender);
        page.show(&view);
        let controlled = page.controlled();
        let selected = page.selected();
        let parts = &self.parts;
        let shown = parts.entry.text();
        let text = rebase(&shown, &self.typed, &view.text).unwrap_or_else(|| view.text.clone());
        if shown != text {
            parts.entry.set_text(&text);
            parts.entry.set_position(-1);
        }
        self.typed.clone_from(&view.text);
        let placeholder = view
            .placeholder
            .clone()
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| gettext("Search apps and commands"));
        if parts.entry.placeholder_text().as_deref() != Some(placeholder.as_str()) {
            parts.entry.set_placeholder_text(Some(&placeholder));
        }
        parts.back.set_visible(view.scope != Scope::Root);
        parts.spinner.set_visible(view.busy);
        let actions = view
            .selected_row()
            .map(|row| row.actions.clone())
            .unwrap_or_default();
        parts.actions.set_sensitive(!actions.is_empty());
        self.menu.set_actions(&actions);
        parts
            .entry
            .update_relation(&[accessible::Relation::Controls(&[controlled.upcast_ref()])]);
        describe(&parts.entry, selected.as_ref());
        self.view = Some(view);
        self.sync_footer();
    }

    fn page(&mut self, view: &View, sender: &ComponentSender<Self>) -> &Page {
        let stack = &self.parts.pages;
        if let Some(at) = self
            .pages
            .iter()
            .position(|(scope, _)| *scope == view.scope)
        {
            if at + 1 < self.pages.len() {
                stack.set_visible_child_name(&name(view.scope));
                for (_, page) in self.pages.drain(at + 1..) {
                    stack.remove(&page.widget());
                }
            }
            return &self.pages[at].1;
        }
        let input = sender.input_sender().clone();
        let activated = move |key: RowKey| {
            let _ = input.send(Input::Click(key));
        };
        let page = match view.kind {
            PageKind::List => {
                let page = ListPage::new();
                page.connect_activated(activated);
                let sender = sender.input_sender().clone();
                page.connect_more(move || {
                    let _ = sender.send(Input::More);
                });
                Page::List(page)
            }
            PageKind::Grid { .. } => {
                let page = GridPage::new();
                page.connect_activated(activated);
                let entry = self.parts.entry.downgrade();
                page.connect_described(move |cell| {
                    if let Some(entry) = entry.upgrade() {
                        describe(&entry, cell.as_ref());
                    }
                });
                Page::Grid(page)
            }
        };
        stack.add_named(&page.widget(), Some(&name(view.scope)));
        stack.set_visible_child_name(&name(view.scope));
        self.pages.push((view.scope, page));
        let last = self.pages.len() - 1;
        &self.pages[last].1
    }

    fn configure(&mut self, config: Config, sender: &ComponentSender<Self>) {
        let renamed = config.appearance.theme != self.config.appearance.theme;
        if config.launcher != self.config.launcher {
            self.remotes.send_replace(config.launcher.clone());
        }
        self.config = config;
        self.styles
            .set_color_scheme(color_scheme(self.config.appearance.color_scheme));
        self.reload_styles();
        if renamed {
            self.theme_watch.abort();
            self.theme_watch =
                watch_styles(&self.config.appearance.theme, self.theme.clone(), sender);
        }
    }

    fn reload_styles(&self) {
        let appearance = &self.config.appearance;
        self.styles.load(&self.theme);
        self.styles.set_variant(&appearance.theme_variant);
        self.styles.set_animation_speed(appearance.animation_speed);
    }
}

fn rebase(text: &str, typed: &str, held: &str) -> Option<String> {
    match typed.strip_suffix(held) {
        Some(prefix) => text.strip_prefix(prefix).map(str::to_owned),
        None => text
            .strip_prefix(typed)
            .map(|added| format!("{held}{added}")),
    }
}

fn describe(entry: &gtk4::SearchEntry, selected: Option<&gtk4::Widget>) {
    match selected {
        Some(row) => {
            entry.update_relation(&[accessible::Relation::ActiveDescendant(row.upcast_ref())])
        }
        None => entry.reset_relation(gtk4::AccessibleRelation::ActiveDescendant),
    }
}

fn name(scope: Scope) -> String {
    match scope {
        Scope::Root => "root".to_owned(),
        Scope::Page(page) => format!("page-{}", page.0),
    }
}

fn connect(
    window: &gtk4::Window,
    parts: &Parts,
    menu: &ActionsMenu,
    kind: &Rc<Cell<PageKind>>,
    sender: &ComponentSender<App>,
) {
    let input = sender.input_sender().clone();
    parts.entry.connect_search_changed(move |_| {
        let _ = input.send(Input::Text);
    });

    let composing = Rc::new(Cell::new(false));
    if let Some(text) = parts
        .entry
        .delegate()
        .and_then(|delegate| delegate.downcast::<gtk4::Text>().ok())
    {
        let composing = composing.clone();
        text.connect_preedit_changed(move |_, preedit| composing.set(!preedit.is_empty()));
    }

    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let input = sender.input_sender().clone();
    let entry = parts.entry.clone();
    let popover = menu.clone();
    let kind = kind.clone();
    let window_for_keys = window.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if popover.is_visible() {
            return glib::Propagation::Proceed;
        }
        let typing = gtk4::prelude::GtkWindowExt::focus(&window_for_keys)
            .is_some_and(|focus| focus.is_ancestor(&entry));
        let command = keys::map(
            key,
            modifiers,
            entry.text().is_empty(),
            kind.get(),
            composing.get(),
        );
        match command {
            Some(keys::Command::Escape) => {}
            Some(_) if typing => {}
            _ => return glib::Propagation::Proceed,
        }
        if let Some(command) = command {
            let _ = input.send(Input::Key(command, entry.text().into()));
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);

    let input = sender.input_sender().clone();
    menu.connect_chosen(move |action| {
        let _ = input.send(Input::Chosen(action));
    });
    let input = sender.input_sender().clone();
    menu.connect_closed(move |_| {
        let _ = input.send(Input::MenuClosed);
    });
    let input = sender.input_sender().clone();
    parts.back.connect_clicked(move |_| {
        let _ = input.send(Input::Back);
    });

    let outside = gtk4::GestureClick::new();
    let input = sender.input_sender().clone();
    outside.connect_pressed(move |_, _, x, y| {
        let _ = input.send(Input::Outside(x, y));
    });
    window.add_controller(outside);
}

fn notify(session: &zbus::Connection, summary: String, body: &str) {
    let session = session.clone();
    let body = glib::markup_escape_text(&glimpse_utils::clean(body, 240)).to_string();
    tokio::spawn(async move {
        let sent = tokio::time::timeout(DEADLINE, async {
            FreedesktopNotificationsProxy::new(&session)
                .await?
                .notify(
                    "glimpse-launcher",
                    0,
                    "system-search-symbolic",
                    &summary,
                    &body,
                    &[],
                    HashMap::from([("urgency", Value::U8(1))]),
                    -1,
                )
                .await
        })
        .await;
        if !matches!(sent, Ok(Ok(_))) {
            tracing::warn!(%summary, "cannot show a launcher notification");
        }
    });
}

fn relay<T: Send + 'static>(
    sender: &ComponentSender<App>,
    wrap: fn(T) -> Input,
) -> mpsc::UnboundedSender<T> {
    let (events, mut inbox) = mpsc::unbounded_channel();
    let sender = sender.clone();
    relm4::spawn(async move {
        while let Some(event) = inbox.recv().await {
            sender.input(wrap(event));
        }
    });
    events
}

fn forward(inbox: relm4::Receiver<Input>, sender: &ComponentSender<App>) {
    let sender = sender.clone();
    relm4::spawn(async move {
        while let Some(input) = inbox.recv().await {
            sender.input(input);
        }
    });
}

fn watch_configuration(current: Config, failure: Option<String>, sender: ComponentSender<App>) {
    relm4::spawn(async move {
        let mut configs = Box::pin(watch_config(Documents::Config, current, failure));
        while let Some(reload) = configs.next().await {
            let verdict = match reload {
                Reload::Changed(config) => {
                    sender.input(Input::Config(Box::new(config)));
                    Ok(())
                }
                Reload::Recovered => Ok(()),
                Reload::Rejected(reason) => Err(reason),
            };
            sender.input(Input::ConfigVerdict(verdict));
        }
    });
}

fn watch_styles(name: &str, current: Theme, sender: &ComponentSender<App>) -> JoinHandle<()> {
    let themes = watch_theme(name, PANEL_STYLESHEET, current);
    let sender = sender.clone();
    relm4::spawn(async move {
        let mut themes = Box::pin(themes);
        while let Some(reload) = themes.next().await {
            sender.input(Input::Theme(reload));
        }
    })
}

#[cfg(test)]
#[path = "../tests/unit/app.rs"]
pub(crate) mod tests;
