use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use clap::ValueEnum;
use gettextrs::gettext;
use gtk4::{gio, glib};
use relm4::prelude::*;

use crate::cli::Sample;
use crate::compositor::Compositor;
use crate::live;
use crate::pages::{self, Loaded, Output, Page, Restore};
use crate::rfkill::{self, Radios};
use crate::search::{self, Target};
use crate::store::{Access, Store};
use crate::ui::ui;

const FOUND_MS: u32 = 1600;

ui!(Shell: adw::BreakpointBin = "window" {
    toasts: adw::ToastOverlay,
    split: adw::NavigationSplitView,
    search_button: gtk::ToggleButton,
    search_bar: gtk::SearchBar,
    search: gtk::SearchEntry,
    sidebar: adw::Sidebar,
    results: adw::SidebarSection,
    content: adw::NavigationPage,
    stack: gtk::Stack,
});

ui!(ChangedDialog: adw::Dialog = "changed" { rows: adw::PreferencesGroup });

pub struct App {
    shell: Shell,
    sample: Sample,
    store: Rc<Store>,
    compositor: Rc<Compositor>,
    items: Vec<(Page, adw::SidebarItem)>,
    pages: HashMap<Page, Loaded>,
    current: Option<Page>,
    targets: Vec<(adw::SidebarItem, Target)>,
    output: relm4::Sender<Output>,
}

#[derive(Debug)]
pub enum Input {
    Open(Page, Option<String>),
    Picked(u32),
    Search(bool),
    Mark,
    Page(Output),
    Reset,
    Changed,
    Radios(Radios),
}

fn plain(title: &str) -> adw::Toast {
    adw::Toast::builder().use_markup(false).title(title).build()
}

fn page_items(sidebar: &adw::Sidebar) -> Vec<adw::SidebarItem> {
    (0..)
        .map_while(|section| sidebar.section(section))
        .flat_map(|section| (0..).map_while(move |item| section.item(item)))
        .take(Page::value_variants().len())
        .collect()
}

#[relm4::component(pub)]
impl SimpleComponent for App {
    type Init = Sample;
    type Input = Input;
    type Output = ();

    view! {
        adw::ApplicationWindow {
            set_title: Some(&gettext("Settings")),
            set_default_size: (980, 720),
            set_size_request: (360, 400),

            #[template]
            #[name = "shell"]
            #[wrap(Some)]
            set_content = &Shell {
                #[template_child]
                split {
                    connect_collapsed_notify[sender] => move |_| sender.input(Input::Mark),
                },
                #[template_child]
                sidebar {
                    connect_activated[sender] => move |_, at| sender.input(Input::Picked(at)),
                },
                #[template_child]
                search_button {
                    connect_active_notify[sender] => move |button| {
                        sender.input(Input::Search(button.is_active()));
                    },
                },
            },
        }
    }

    fn init(
        sample: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let widgets = view_output!();
        let shell = widgets.shell.clone();
        shell.search_bar.connect_entry(&shell.search);

        let (output, outputs) = relm4::channel();
        let input = sender.input_sender().clone();
        relm4::spawn_local(outputs.forward(input, Input::Page));

        for (name, message) in [
            ("reset", (|| Input::Reset) as fn() -> Input),
            ("changed", || Input::Changed),
            ("about", || Input::Open(Page::About, None)),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let input = sender.input_sender().clone();
            action.connect_activate(move |_, _| {
                let _ = input.send(message());
            });
            root.add_action(&action);
        }

        let (store, compositor) = match sample.on {
            true => (
                Store::sample(),
                Compositor::sample(sample.compositor, &output),
            ),
            false => (Store::open(), Compositor::open(&output)),
        };
        if !sample.on {
            compositor.start();
            let input = sender.input_sender().clone();
            relm4::spawn(live::each(rfkill::radios(), move |radios| {
                input.send(Input::Radios(*radios)).is_ok()
            }));
            let compositor = Rc::clone(&compositor);
            root.connect_is_active_notify(move |window| {
                if window.is_active() {
                    compositor.refresh();
                }
            });
        }
        let failed = output.clone();
        store.connect_failed(move || {
            let _ = failed.send(Output::Toast(gettext("The setting was not saved")));
        });
        let saved = Rc::clone(&store);
        root.connect_close_request(move |_| {
            saved.flush();
            glib::Propagation::Proceed
        });
        let mut items = Vec::new();
        for (page, item) in Page::value_variants()
            .iter()
            .zip(page_items(&shell.sidebar))
        {
            match sample.on || page.ready() {
                true => items.push((*page, item)),
                false => item.set_visible(false),
            }
        }

        let mut model = App {
            shell,
            sample,
            store,
            compositor,
            items,
            pages: HashMap::new(),
            current: None,
            targets: Vec::new(),
            output,
        };
        if !sample.on {
            model.list_wifi(*rfkill::radios().borrow());
        }
        model.open(model.first(), None);
        model.shell.split.set_show_content(false);
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, _: ComponentSender<Self>) {
        match message {
            Input::Open(page, dialog) => self.open(page, dialog.as_deref()),
            Input::Picked(at) => self.pick(at),
            Input::Search(on) => self.index(on),
            Input::Mark => self.mark(),
            Input::Page(Output::Toast(title)) => {
                self.toast(plain(&title));
            }
            Input::Page(Output::Undo(title, undo)) => self.offer(&title, undo.0),
            Input::Reset => self.reset(),
            Input::Changed => self.changed(),
            Input::Radios(radios) => self.list_wifi(radios),
        }
    }
}

impl App {
    fn visible_dialog(&self) -> Option<adw::Dialog> {
        self.shell
            .root()
            .and_downcast::<adw::ApplicationWindow>()?
            .visible_dialog()
    }

    fn toast(&self, toast: adw::Toast) {
        let overlay = self
            .visible_dialog()
            .and_then(|dialog| dialog.child())
            .and_downcast::<adw::ToastOverlay>();
        overlay
            .as_ref()
            .unwrap_or(&self.shell.toasts)
            .add_toast(toast);
    }

    fn load(&mut self, page: Page) -> &Loaded {
        let (stack, output, sample) = (&self.shell.stack, &self.output, self.sample);
        let live = (&self.store, &self.compositor);
        self.pages.entry(page).or_insert_with(|| {
            let loaded = pages::load(page, sample, live, output);
            stack.add_child(&loaded.view);
            loaded
        })
    }

    fn first(&self) -> Page {
        match self.sample.on {
            true => self.items[0].0,
            false => Page::Appearance,
        }
    }

    fn item(&self, page: Page) -> Option<&adw::SidebarItem> {
        self.items
            .iter()
            .find(|(listed, item)| *listed == page && item.is_visible())
            .map(|(_, item)| item)
    }

    fn list_wifi(&mut self, radios: Radios) {
        let mut items = self.items.iter();
        if let Some((page, item)) = items.find(|(page, _)| *page == Page::Wifi) {
            item.set_visible(radios.wifi);
            if !radios.wifi && self.current == Some(*page) {
                self.open(self.first(), None);
            }
        }
    }

    fn open(&mut self, page: Page, dialog: Option<&str>) {
        let page = match self.item(page) {
            Some(_) => page,
            None => self.first(),
        };
        let view = self.load(page).view.clone();
        self.shell.stack.set_visible_child(&view);
        self.compositor.refresh();
        if let Some(open) = self.visible_dialog() {
            open.close();
        }
        if let Some(dialog) = dialog {
            let _ = view.activate_action("dialog.open", Some(&dialog.to_variant()));
        }
        self.current = Some(page);
        if let Some(item) = self.item(page) {
            self.shell
                .content
                .set_title(&item.title().unwrap_or_default());
        }
        self.mark();
        self.shell.split.set_show_content(true);
    }

    fn mark(&self) {
        let selected = self
            .current
            .filter(|_| !self.shell.split.is_collapsed())
            .and_then(|page| self.item(page))
            .map_or(gtk::INVALID_LIST_POSITION, |item| item.index());
        self.shell.sidebar.set_selected(selected);
    }

    fn pick(&mut self, at: u32) {
        let Some(picked) = self.shell.sidebar.item(at) else {
            return;
        };
        let page = self.items.iter().find(|(_, item)| *item == picked);
        if let Some((page, _)) = page {
            self.open(*page, None);
            return;
        }
        let Some(target) = self
            .targets
            .iter()
            .find(|(item, _)| *item == picked)
            .map(|(_, target)| target.clone())
        else {
            return;
        };
        self.open(target.page, target.dialog.as_deref());
        if let Some(row) = target.row.upgrade() {
            search::reveal(&row);
            row.grab_focus();
            row.add_css_class("found");
            let row = row.downgrade();
            glib::timeout_add_local_once(
                std::time::Duration::from_millis(FOUND_MS.into()),
                move || {
                    if let Some(row) = row.upgrade() {
                        row.remove_css_class("found");
                    }
                },
            );
        }
    }

    fn index(&mut self, on: bool) {
        self.shell.results.remove_all();
        self.targets.clear();
        if !on {
            self.shell.results.set_title(None);
            self.mark();
            return;
        }
        self.shell.results.set_title(Some(&gettext("Settings")));
        for (page, title) in self.titles() {
            for target in search::index(page, self.load(page)) {
                let item = adw::SidebarItem::builder()
                    .title(&target.title)
                    .subtitle(title.as_str())
                    .build();
                self.shell.results.append(item.clone());
                self.targets.push((item, target));
            }
        }
    }

    fn titles(&self) -> Vec<(Page, String)> {
        self.items
            .iter()
            .filter(|(_, item)| item.is_visible())
            .map(|(page, item)| (*page, item.title().unwrap_or_default().into()))
            .collect()
    }

    fn offer(&self, title: &str, undo: impl Fn() + 'static) {
        let toast = plain(title);
        toast.set_button_label(Some(&gettext("Undo")));
        toast.connect_button_clicked(move |_| undo());
        self.toast(toast);
    }

    fn reset(&self) {
        let loaded = self.current.and_then(|page| self.pages.get(&page));
        let Some(bindings) = loaded.and_then(|loaded| loaded.bindings.as_ref()) else {
            self.toast(plain(&gettext("Nothing to reset on this page")));
            return;
        };
        let kept = bindings.kept();
        let kept: Vec<_> = kept.iter().filter(|kept| (kept.changed)()).collect();
        let locked = !bindings.is_empty() && self.store.access() != Access::Ready;
        if locked && kept.is_empty() {
            self.toast(plain(&gettext(
                "Your configuration can’t be changed right now",
            )));
            return;
        }
        let changed = bindings.changed();
        let keys: Vec<_> = changed.into_iter().flat_map(|(_, keys)| keys).collect();
        if keys.is_empty() && kept.is_empty() {
            self.toast(plain(&gettext("Nothing to reset on this page")));
            return;
        }
        let before: Vec<_> = kept.iter().map(|kept| (kept.current)()).collect();
        kept.iter().for_each(|kept| (kept.reset)());
        let undo = (!keys.is_empty()).then(|| self.store.reset(&keys));
        self.offer(&gettext("Page reset"), move || {
            undo.iter().for_each(|undo| undo());
            before.iter().for_each(|restore| restore());
        });
    }

    fn changed(&mut self) {
        let dialog = <ChangedDialog as relm4::WidgetTemplate>::init(());
        let mut found = false;
        for (page, name) in self.titles() {
            let store = Rc::clone(&self.store);
            let Some(bindings) = self.load(page).bindings.clone() else {
                continue;
            };
            let kept = bindings.kept();
            let kept = kept.iter().filter(|kept| (kept.changed)());
            let kept = kept.map(|kept| (kept.title.clone(), Rc::clone(&kept.reset)));
            let bound = bindings.changed().into_iter().map(|(title, keys)| {
                let store = Rc::clone(&store);
                let reset = Rc::new(move || drop(store.reset(&keys))) as Restore;
                (title, reset)
            });
            for (title, reset) in kept.chain(bound) {
                found = true;
                let row = adw::ActionRow::builder()
                    .use_markup(false)
                    .title(&title)
                    .build();
                row.set_subtitle(&name);
                let button = gtk::Button::builder()
                    .label(gettext("Reset"))
                    .valign(gtk::Align::Center)
                    .build();
                button.connect_clicked(move |button| {
                    reset();
                    button.set_sensitive(false);
                });
                row.add_suffix(&button);
                dialog.rows.add(&row);
            }
        }
        if !found {
            dialog.rows.add(
                &adw::ActionRow::builder()
                    .title(gettext("Nothing changed"))
                    .sensitive(false)
                    .build(),
            );
        }
        dialog.present(Some(&self.shell.toasts));
    }
}

#[cfg(test)]
#[path = "../tests/unit/app.rs"]
pub(crate) mod tests;
