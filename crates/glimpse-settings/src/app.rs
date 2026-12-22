use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use clap::ValueEnum;
use gettextrs::gettext;
use gtk4::{gio, glib};
use relm4::prelude::*;

use crate::cli::Sample;
use crate::pages::{self, Lists, Loaded, Output, Page, Restore};
use crate::search::{self, Target};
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
    Page(Output),
    Reset,
    Changed,
    Export,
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
            ("export", || Input::Export),
            ("about", || Input::Open(Page::About, None)),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let input = sender.input_sender().clone();
            action.connect_activate(move |_, _| {
                let _ = input.send(message());
            });
            root.add_action(&action);
        }

        let mut model = App {
            shell,
            sample,
            pages: HashMap::new(),
            current: None,
            targets: Vec::new(),
            output,
        };
        model.open(Page::Wifi, None);
        model.shell.split.set_show_content(false);
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, _: ComponentSender<Self>) {
        match message {
            Input::Open(page, dialog) => self.open(page, dialog.as_deref()),
            Input::Picked(at) => self.pick(at),
            Input::Search(on) => self.index(on),
            Input::Page(Output::Toast(title)) => {
                self.toast(plain(&title));
            }
            Input::Page(Output::Undo(title, undo)) => self.offer(&title, undo.0),
            Input::Page(Output::Open(page, dialog)) => self.open(page, Some(dialog)),
            Input::Page(Output::Export) | Input::Export => {
                let output = self.output.clone();
                pages::export_dialog(&self.shell.toasts, move |toast| {
                    let _ = output.send(Output::Toast(toast));
                });
            }
            Input::Reset => self.reset(),
            Input::Changed => self.changed(),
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
        self.pages.entry(page).or_insert_with(|| {
            let loaded = pages::load(page, sample, output);
            stack.add_child(&loaded.view);
            loaded
        })
    }

    fn open(&mut self, page: Page, dialog: Option<&str>) {
        let view = self.load(page).view.clone();
        self.shell.stack.set_visible_child(&view);
        if let Some(open) = self.visible_dialog() {
            open.close();
        }
        if let Some(dialog) = dialog {
            let _ = view.activate_action("dialog.open", Some(&dialog.to_variant()));
        }
        self.current = Some(page);
        let at = page as usize;
        if let Some(item) = page_items(&self.shell.sidebar).get(at) {
            self.shell
                .content
                .set_title(&item.title().unwrap_or_default());
        }
        self.shell.sidebar.set_selected(at as u32);
        self.shell.split.set_show_content(true);
    }

    fn pick(&mut self, at: u32) {
        let Some(picked) = self.shell.sidebar.item(at) else {
            return;
        };
        let page = page_items(&self.shell.sidebar)
            .iter()
            .position(|item| *item == picked)
            .and_then(|at| Page::value_variants().get(at));
        if let Some(page) = page {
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
            if let Some(page) = self.current {
                self.shell.sidebar.set_selected(page as u32);
            }
            return;
        }
        self.shell.results.set_title(Some(&gettext("Settings")));
        let titles: Vec<_> = page_items(&self.shell.sidebar)
            .iter()
            .map(|item| item.title().unwrap_or_default())
            .collect();
        for (page, title) in Page::value_variants().iter().zip(titles) {
            for target in search::index(*page, self.load(*page)) {
                let item = adw::SidebarItem::builder()
                    .title(&target.title)
                    .subtitle(title.as_str())
                    .build();
                self.shell.results.append(item.clone());
                self.targets.push((item, target));
            }
        }
    }

    fn offer(&self, title: &str, undo: impl Fn() + 'static) {
        let toast = plain(title);
        toast.set_button_label(Some(&gettext("Undo")));
        toast.connect_button_clicked(move |_| undo());
        self.toast(toast);
    }

    fn reset(&self) {
        let Some(loaded) = self.current.and_then(|page| self.pages.get(&page)) else {
            return;
        };
        let lists = loaded.lists.as_ref().filter(|lists| lists.changed());
        if loaded.defaults.changed().is_empty() && lists.is_none() {
            let title = gettext("Nothing to reset on this page");
            self.toast(plain(&title));
            return;
        }
        let before = loaded.defaults.current();
        let lists_before = lists.map(Lists::current);
        loaded.defaults.restore();
        if let Some(lists) = lists {
            (lists.reset)();
        }
        self.offer(&gettext("Page reset"), move || {
            before.restore();
            if let Some(restore) = &lists_before {
                restore();
            }
        });
    }

    fn changed(&self) {
        let dialog = <ChangedDialog as relm4::WidgetTemplate>::init(());
        let titles = page_items(&self.shell.sidebar);
        let mut found = false;
        for page in Page::value_variants() {
            let Some(loaded) = self.pages.get(page) else {
                continue;
            };
            let lists = loaded.lists.iter().filter(|lists| lists.changed());
            let lists = lists.map(|lists| (lists.title.clone(), Rc::clone(&lists.reset)));
            let settings = loaded.defaults.changed().split().into_iter();
            let settings = settings
                .map(|(title, default)| (title, Rc::new(move || default.restore()) as Restore));
            for (title, reset) in settings.chain(lists) {
                found = true;
                let row = adw::ActionRow::builder()
                    .use_markup(false)
                    .title(&title)
                    .subtitle(titles[*page as usize].title().unwrap_or_default())
                    .build();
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
