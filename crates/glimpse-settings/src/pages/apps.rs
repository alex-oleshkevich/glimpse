use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gio_unix::DesktopAppInfo;
use gtk4::gio;
use relm4::prelude::*;

use super::{Output, Undo, offer, picker};
use crate::autostart::{Autostart, Entry, Removed};
use crate::bind::Bindings;
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;

struct Kind {
    main: &'static str,
    also: &'static [&'static str],
}

const KINDS: [Kind; 8] = [
    Kind {
        main: "x-scheme-handler/https",
        also: &[
            "x-scheme-handler/http",
            "text/html",
            "application/xhtml+xml",
        ],
    },
    Kind {
        main: "x-scheme-handler/mailto",
        also: &[],
    },
    Kind {
        main: "inode/directory",
        also: &[],
    },
    Kind {
        main: "text/plain",
        also: &[],
    },
    Kind {
        main: "audio/mpeg",
        also: &["audio/"],
    },
    Kind {
        main: "video/mp4",
        also: &["video/"],
    },
    Kind {
        main: "image/jpeg",
        also: &["image/"],
    },
    Kind {
        main: "application/pdf",
        also: &[],
    },
];

const SAMPLES: [&[&str]; 8] = [
    &["Firefox", "Chromium"],
    &["Thunderbird"],
    &["Files"],
    &["Text Editor", "Zed"],
    &["Spotify"],
    &["Showtime", "mpv"],
    &["Loupe"],
    &["Papers"],
];

const INSTALLED: [(&str, &str); 6] = [
    ("Chat", "Messages"),
    ("Firefox", "Web Browser"),
    ("KDE Connect", "Phone link"),
    ("Mail", "Email"),
    ("Spotify", "Music"),
    ("Syncthing", "File sync"),
];

ui!(View: adw::ToolbarView = "apps" {
    web: adw::ComboRow,
    mail: adw::ComboRow,
    files: adw::ComboRow,
    text: adw::ComboRow,
    music: adw::ComboRow,
    video: adw::ComboRow,
    photos: adw::ComboRow,
    pdf: adw::ComboRow,
    startup_count: gtk::Label,
    startup: adw::PreferencesGroup,
    add: gtk::Button,
});

ui!(AddDialog: adw::Dialog = "app_add" {
    search: gtk::SearchEntry,
    results: adw::PreferencesGroup,
});

impl Kind {
    fn types(&self, supported: &[impl AsRef<str>]) -> Vec<String> {
        let also = supported.iter().map(AsRef::as_ref).filter(|supported| {
            *supported != self.main
                && self.also.iter().any(|wanted| match wanted.ends_with('/') {
                    true => supported.starts_with(wanted),
                    false => supported == wanted,
                })
        });
        std::iter::once(self.main)
            .chain(also)
            .map(str::to_owned)
            .collect()
    }

    fn apps(&self) -> (Vec<gio::AppInfo>, Option<usize>) {
        let mut apps = gio::AppInfo::recommended_for_type(self.main);
        let default = gio::AppInfo::default_for_type(self.main, false);
        if let Some(default) = &default
            && !apps.iter().any(|app| app.equal(default))
        {
            apps.insert(0, default.clone());
        }
        let at = default.and_then(|default| apps.iter().position(|app| app.equal(&default)));
        (apps, at)
    }

    fn choose(&self, app: &gio::AppInfo) -> anyhow::Result<()> {
        for kind in self.types(&app.supported_types()) {
            app.set_as_default_for_type(&kind)?;
        }
        let now = gio::AppInfo::default_for_type(self.main, false);
        anyhow::ensure!(
            now.is_some_and(|now| now.equal(app)),
            "another list decides the default for {}",
            self.main
        );
        Ok(())
    }
}

pub struct Apps {
    view: View,
    live: bool,
    login: Option<Autostart>,
    choices: Vec<Vec<gio::AppInfo>>,
    startup: Vec<Entry>,
    removed: Vec<Removed>,
    monitor: Option<gio::AppInfoMonitor>,
    list: List,
    quiet: Rc<Cell<bool>>,
}

#[derive(Debug)]
pub enum Input {
    Shown,
    Refresh,
    Default(usize, usize),
    Startup(Event),
    AddDialog,
    Add(PathBuf),
    AddSample(usize),
    Undo(usize),
}

#[relm4::component(pub)]
impl SimpleComponent for Apps {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            connect_map => Input::Shown,
            #[template_child]
            startup_count {
                #[watch]
                set_label: &model.startup.iter().filter(|entry| entry.on).count().to_string(),
            },
            #[template_child]
            add {
                connect_clicked => Input::AddDialog,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let entry = |at: usize, on| Entry {
            id: INSTALLED[at].0.into(),
            name: INSTALLED[at].0.into(),
            on,
            removable: true,
        };
        let mut model = Apps {
            view: root.clone(),
            live,
            login: live.then(Autostart::standard),
            startup: match live {
                true => Vec::new(),
                false => vec![entry(0, true), entry(2, true), entry(5, false)],
            },
            choices: Vec::new(),
            removed: Vec::new(),
            monitor: None,
            list: List::new(&root.startup, sender.input_sender(), Input::Startup),
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        for (kind, row) in model.rows().into_iter().enumerate() {
            row.set_use_markup(false);
            if !live {
                offer(
                    &row,
                    &SAMPLES[kind]
                        .iter()
                        .map(|name| (*name).to_owned())
                        .collect::<Vec<_>>(),
                    Some(0),
                );
            }
            let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
            row.connect_selected_notify(move |row| {
                if !quiet.get() {
                    let _ = input.send(Input::Default(kind, row.selected() as usize));
                }
            });
        }
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown => {
                if self.live && self.monitor.is_none() {
                    let monitor = gio::AppInfoMonitor::get();
                    let input = sender.input_sender().clone();
                    monitor.connect_changed(move |_| {
                        let _ = input.send(Input::Refresh);
                    });
                    self.monitor = Some(monitor);
                }
                self.read();
            }
            Input::Refresh => self.read(),
            Input::Default(kind, at) => {
                if let Some(app) = self.choices.get(kind).and_then(|apps| apps.get(at))
                    && let Err(error) = KINDS[kind].choose(app)
                {
                    tracing::warn!("the default app was not changed: {error:#}");
                    let failed = gettext("The default app was not changed");
                    let _ = sender.output(Output::Toast(failed));
                }
                self.read();
            }
            Input::Startup(Event::Switch(at, on)) => {
                if let Some(entry) = self.startup.get_mut(at) {
                    entry.on = on;
                    let id = entry.id.clone();
                    self.login(&sender, |login| login.set(&id, on));
                }
            }
            Input::Startup(Event::Act(at, Act::Remove)) if at < self.startup.len() => {
                let entry = self.startup[at].clone();
                let removed = match &self.login {
                    Some(login) => login.remove(&entry.id),
                    None => {
                        self.startup.remove(at);
                        Ok(Removed::sample(&entry.id))
                    }
                };
                match removed {
                    Ok(removed) => {
                        self.removed.push(removed);
                        let title = gettext("Removed {name}").replace("{name}", &entry.name);
                        let (at, input) = (self.removed.len() - 1, sender.input_sender().clone());
                        let undo = Undo(Box::new(move || {
                            let _ = input.send(Input::Undo(at));
                        }));
                        let _ = sender.output(Output::Undo(title, undo));
                    }
                    Err(error) => refuse(&sender, &error),
                }
                self.read();
            }
            Input::Startup(_) => {}
            Input::AddDialog => self.add(&sender),
            Input::Add(path) => self.login(&sender, |login| login.add(&path)),
            Input::AddSample(at) => self.sample(INSTALLED[at].0),
            Input::Undo(at) => {
                if let Some(removed) = self.removed.get(at).cloned() {
                    match self.live {
                        true => self.login(&sender, |login| login.restore(&removed)),
                        false => self.sample(removed.id()),
                    }
                }
            }
        }
        self.render();
    }
}

fn refuse(sender: &ComponentSender<Apps>, error: &anyhow::Error) {
    tracing::warn!("the login apps were not changed: {error:#}");
    let _ = sender.output(Output::Toast(gettext("The app list was not changed")));
}

impl Apps {
    fn rows(&self) -> [adw::ComboRow; 8] {
        let view = &self.view;
        [
            &view.web,
            &view.mail,
            &view.files,
            &view.text,
            &view.music,
            &view.video,
            &view.photos,
            &view.pdf,
        ]
        .map(Clone::clone)
    }

    fn login(
        &mut self,
        sender: &ComponentSender<Self>,
        work: impl FnOnce(&Autostart) -> anyhow::Result<()>,
    ) {
        if let Some(login) = &self.login {
            if let Err(error) = work(login) {
                refuse(sender, &error);
            }
            self.read();
        }
    }

    fn sample(&mut self, name: &str) {
        match self.startup.iter_mut().find(|entry| entry.id == name) {
            Some(entry) => entry.on = true,
            None => self.startup.push(Entry {
                id: name.to_owned(),
                name: name.to_owned(),
                on: true,
                removable: true,
            }),
        }
    }

    fn read(&mut self) {
        let Some(login) = &self.login else { return };
        self.startup = login.list();
        self.choices.clear();
        self.quiet.set(true);
        for (kind, row) in KINDS.iter().zip(self.rows()) {
            let (apps, at) = kind.apps();
            let names: Vec<String> = apps
                .iter()
                .map(|app| glimpse_utils::clean(&app.name(), 60))
                .collect();
            offer(&row, &names, at);
            row.set_sensitive(!names.is_empty());
            row.set_subtitle(&match names.is_empty() {
                true => gettext("No app installed"),
                false => String::new(),
            });
            self.choices.push(apps);
        }
        self.quiet.set(false);
    }

    fn add(&self, sender: &ComponentSender<Self>) {
        let ui = <AddDialog as relm4::WidgetTemplate>::init(());
        let input = sender.input_sender().clone();
        if !self.live {
            let names = INSTALLED
                .iter()
                .map(|(name, about)| ((*name).into(), (*about).into()))
                .collect();
            let picked = move |at| {
                let _ = input.send(Input::AddSample(at));
            };
            picker(&ui, &*self.view, &ui.search, &ui.results, names, picked);
            return;
        }
        let mut apps: Vec<(String, String, PathBuf)> = gio::AppInfo::all()
            .into_iter()
            .filter(|app| app.should_show() && app.commandline().is_some())
            .filter_map(|app| {
                let path = app.downcast_ref::<DesktopAppInfo>()?.filename()?;
                let id = path.file_name()?.to_str()?;
                if self.startup.iter().any(|entry| entry.id == id) {
                    return None;
                }
                let about = app.description().unwrap_or_default();
                Some((
                    glimpse_utils::clean(&app.name(), 80),
                    glimpse_utils::clean(&about, 120),
                    path,
                ))
            })
            .collect();
        apps.sort_by_key(|(name, _, _)| name.to_lowercase());
        let files: Vec<PathBuf> = apps.iter().map(|(_, _, file)| file.clone()).collect();
        let names = apps
            .into_iter()
            .map(|(name, about, _)| (name, about))
            .collect();
        let picked = move |at: usize| {
            let _ = input.send(Input::Add(files[at].clone()));
        };
        picker(&ui, &*self.view, &ui.search, &ui.results, names, picked);
    }

    fn render(&mut self) {
        let mut items: Vec<Item> = self
            .startup
            .iter()
            .map(|entry| Item {
                icon: Some("application-x-executable-symbolic"),
                switch: Some(entry.on),
                menu: match entry.removable {
                    true => vec![(Act::Remove, gettext("Remove"))],
                    false => Vec::new(),
                },
                ..Item::new(&entry.name)
            })
            .collect();
        if items.is_empty() {
            items.push(Item::empty(gettext("No apps start at login")));
        }
        self.list.show(items);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/apps.rs"]
pub(crate) mod tests;
