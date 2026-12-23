use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use chrono::{NaiveDate, Offset, TimeZone, Utc};
use chrono_tz::{TZ_VARIANTS, Tz};
use futures_util::StreamExt;
use gettextrs::gettext;
use glimpse_dbus::timedate1::Timedate1Proxy;
use gtk4::glib;
use relm4::prelude::*;
use zbus::{MatchRule, MessageStream, message::Type};

use super::{Output, later, prompt};
use crate::bind::Bindings;
use crate::item::{Event, Item, List};
use crate::ui::ui;

const SHOWN: usize = 50;
const PATH: &str = "/org/freedesktop/timedate1";

ui!(View: adw::ToolbarView = "datetime" {
    unavailable: adw::Banner,
    content: adw::PreferencesPage,
    clock: gtk::Label,
    date: gtk::Label,
    auto: adw::SwitchRow,
    set_clock: adw::ActionRow,
    zone_row: adw::ActionRow,
    zone_value: gtk::Label,
    zone_search: gtk::SearchEntry,
    zones_dialog: adw::Dialog,
    zones: adw::PreferencesGroup,
});

ui!(ClockDialog: adw::Dialog = "clock" {
    date: gtk::Calendar,
    hour: adw::SpinRow,
    minute: adw::SpinRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

pub fn city(zone: Tz) -> String {
    let name = zone.name();
    name.rsplit('/').next().unwrap_or(name).replace('_', " ")
}

pub fn matches(search: &str) -> Vec<Tz> {
    let wanted = search.trim().to_lowercase();
    TZ_VARIANTS
        .iter()
        .copied()
        .filter(|zone| zone.name().contains('/') && !zone.name().starts_with("Etc/"))
        .filter(|zone| {
            zone.name()
                .to_lowercase()
                .replace('_', " ")
                .contains(&wanted)
        })
        .take(SHOWN)
        .collect()
}

fn offset(zone: Tz) -> String {
    let seconds = Utc::now()
        .with_timezone(&zone)
        .offset()
        .fix()
        .local_minus_utc();
    let sign = if seconds < 0 { '−' } else { '+' };
    let minutes = seconds.abs() / 60;
    format!("UTC{sign}{}:{:02}", minutes / 60, minutes % 60)
}

fn instant(zone: Tz, date: NaiveDate, hour: u32, minute: u32) -> Option<i64> {
    let local = date.and_hms_opt(hour, minute, 0)?;
    Some(
        zone.from_local_datetime(&local)
            .earliest()?
            .timestamp_micros(),
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clock {
    zone: Tz,
    automatic: bool,
    can_automate: bool,
}

async fn read(proxy: &Timedate1Proxy<'_>) -> zbus::Result<Clock> {
    let name = proxy.timezone().await?;
    Ok(Clock {
        zone: name.parse().unwrap_or(Tz::UTC),
        automatic: proxy.ntp().await?,
        can_automate: proxy.can_ntp().await?,
    })
}

async fn proxy() -> zbus::Result<Timedate1Proxy<'static>> {
    let bus = zbus::Connection::system().await?;
    Timedate1Proxy::builder(&bus)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

async fn follow(input: relm4::Sender<Input>) -> zbus::Result<()> {
    let proxy = proxy().await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path(PATH)?
        .build();
    let mut changes = glimpse_dbus::wake(
        MessageStream::for_match_rule(rule, proxy.inner().connection(), None).await?,
    );
    while input.send(Input::State(Some(read(&proxy).await?))).is_ok()
        && changes.next().await.is_some()
    {}
    Ok(())
}

#[derive(Debug, Clone)]
enum Change {
    Zone(Tz),
    Automatic(bool),
    Time(i64),
}

impl Change {
    async fn apply(&self, proxy: &Timedate1Proxy<'_>) -> zbus::Result<()> {
        match self {
            Self::Zone(zone) => proxy.set_timezone(zone.name(), true).await,
            Self::Automatic(on) => proxy.set_ntp(*on, true).await,
            Self::Time(at) => proxy.set_time(*at, false, true).await,
        }
    }

    fn failed(&self) -> String {
        match self {
            Self::Zone(_) => gettext("The time zone was not changed"),
            Self::Automatic(_) => gettext("Automatic date and time was not changed"),
            Self::Time(_) => gettext("The date and time were not changed"),
        }
    }
}

pub struct Datetime {
    view: View,
    live: bool,
    started: bool,
    failed: bool,
    clock: Option<Clock>,
    found: Vec<Tz>,
    ticking: bool,
    zones: List,
    quiet: Rc<Cell<bool>>,
}

#[derive(Debug)]
pub enum Input {
    Tick,
    Shown,
    State(Option<Clock>),
    Refresh,
    Automatic(bool),
    SetClock,
    Time(i64),
    Search(String),
    Zone(Event),
    ChangeZone,
}

#[relm4::component(pub)]
impl SimpleComponent for Datetime {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            connect_map => Input::Shown,
            #[template_child]
            unavailable {
                #[watch]
                set_revealed: model.failed,
            },
            #[template_child]
            content {
                #[watch]
                set_sensitive: model.clock.is_some(),
            },
            #[template_child]
            clock {
                #[watch]
                set_label: &model.now("%X"),
            },
            #[template_child]
            date {
                #[watch]
                set_label: &model.now("%A, %e %B %Y"),
            },
            #[template_child]
            auto {
                #[watch]
                set_sensitive: model.clock.as_ref().is_some_and(|clock| clock.can_automate),
            },
            #[template_child]
            set_clock {
                #[watch]
                set_sensitive: model.clock.as_ref().is_some_and(|clock| !clock.automatic),
                connect_activated => Input::SetClock,
            },
            #[template_child]
            zone_value {
                #[watch]
                set_label: &model.clock.as_ref().map(|clock| city(clock.zone)).unwrap_or_default(),
            },
            #[template_child]
            zone_row {
                connect_activated => Input::ChangeZone,
            },
            #[template_child]
            zone_search {
                connect_search_changed[sender] => move |entry| {
                    sender.input(Input::Search(entry.text().into()));
                },
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let mut model = Datetime {
            live,
            started: false,
            failed: false,
            clock: (!live).then_some(Clock {
                zone: Tz::Europe__London,
                automatic: true,
                can_automate: true,
            }),
            found: matches(""),
            ticking: false,
            zones: List::new(&root.zones, sender.input_sender(), Input::Zone),
            view: root.clone(),
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
        root.auto.connect_active_notify(move |row| {
            if !quiet.get() {
                let _ = input.send(Input::Automatic(row.is_active()));
            }
        });
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown => {
                self.start(&sender);
                if !std::mem::replace(&mut self.ticking, true) {
                    later(1000, sender.input_sender(), Input::Tick);
                }
                return;
            }
            Input::Tick => {
                self.ticking = self.view.is_mapped();
                if self.ticking {
                    later(1000, sender.input_sender(), Input::Tick);
                }
                return;
            }
            Input::State(clock) => {
                self.failed = clock.is_none();
                self.clock = clock;
            }
            Input::Refresh => {}
            Input::Automatic(on) => self.change(Change::Automatic(on), &sender),
            Input::Time(at) => self.change(Change::Time(at), &sender),
            Input::SetClock => self.set_clock(&sender),
            Input::Search(text) => self.found = matches(&text),
            Input::ChangeZone => {
                self.view.zone_search.set_text("");
                self.view.zones_dialog.present(Some(&*self.view));
                self.view.zone_search.grab_focus();
            }
            Input::Zone(Event::Activate(at)) => {
                if let Some(zone) = self.found.get(at).copied() {
                    self.view.zones_dialog.close();
                    self.change(Change::Zone(zone), &sender);
                }
            }
            Input::Zone(_) => {}
        }
        self.render();
    }
}

impl Datetime {
    fn start(&mut self, sender: &ComponentSender<Self>) {
        if !self.live || std::mem::replace(&mut self.started, true) {
            return;
        }
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            if let Err(error) = follow(input.clone()).await {
                tracing::warn!(%error, "cannot follow the system clock settings");
                let _ = input.send(Input::State(None));
            }
        });
    }

    fn change(&mut self, change: Change, sender: &ComponentSender<Self>) {
        let Some(clock) = &mut self.clock else {
            return;
        };
        if !self.live {
            match change {
                Change::Zone(zone) => clock.zone = zone,
                Change::Automatic(on) => clock.automatic = on,
                Change::Time(_) => {}
            }
            return;
        }
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        relm4::spawn(async move {
            let proxy = proxy().await;
            let answer = match &proxy {
                Ok(proxy) => change.apply(proxy).await,
                Err(error) => Err(error.clone()),
            };
            if let Err(error) = answer {
                tracing::warn!(%error, "the system clock setting was refused");
                let _ = output.send(Output::Toast(change.failed()));
                let _ = input.send(Input::Refresh);
            }
            if let Ok(proxy) = proxy
                && let Ok(clock) = read(&proxy).await
            {
                let _ = input.send(Input::State(Some(clock)));
            }
        });
    }

    fn set_clock(&self, sender: &ComponentSender<Self>) {
        let Some(zone) = self.clock.as_ref().map(|clock| clock.zone) else {
            return;
        };
        let ui = <ClockDialog as relm4::WidgetTemplate>::init(());
        if let Some(now) = local(zone) {
            ui.date.set_date(&now);
            ui.hour.set_value(now.hour().into());
            ui.minute.set_value(now.minute().into());
        }
        let read = {
            let date = ui.date.downgrade();
            let (hour, minute) = (ui.hour.downgrade(), ui.minute.downgrade());
            move || {
                let (year, month, day) = date.upgrade()?.date().ymd();
                let date = NaiveDate::from_ymd_opt(year, month as u32, day as u32)?;
                let (hour, minute) = (hour.upgrade()?.value(), minute.upgrade()?.value());
                instant(zone, date, hour as u32, minute as u32)
            }
        };
        let check: Rc<dyn Fn()> = {
            let (accept, read) = (ui.accept.downgrade(), read.clone());
            Rc::new(move || {
                if let Some(accept) = accept.upgrade() {
                    accept.set_sensitive(read().is_some());
                }
            })
        };
        check();
        for row in [&ui.hour, &ui.minute] {
            let check = Rc::clone(&check);
            row.adjustment().connect_value_changed(move |_| check());
        }
        ui.date.connect_notify_local(None, move |_, _| check());
        let input = sender.input_sender().clone();
        prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
            if let Some(at) = read() {
                let _ = input.send(Input::Time(at));
            }
        });
    }

    fn now(&self, format: &str) -> String {
        self.clock
            .as_ref()
            .and_then(|clock| local(clock.zone)?.format(format).ok())
            .map(|text| text.trim().to_owned())
            .unwrap_or_default()
    }

    fn render(&mut self) {
        self.quiet.set(true);
        let automatic = self.clock.as_ref().is_some_and(|clock| clock.automatic);
        self.view.auto.set_active(automatic);
        self.quiet.set(false);
        let mut zones: Vec<Item> = self
            .found
            .iter()
            .map(|zone| Item {
                subtitle: zone.name().replace('_', " "),
                value: offset(*zone),
                activatable: true,
                ..Item::new(city(*zone))
            })
            .collect();
        if zones.is_empty() {
            zones.push(Item::empty(gettext("No Results")));
        }
        self.zones.show(zones);
    }
}

fn local(zone: Tz) -> Option<glib::DateTime> {
    let zone = glib::TimeZone::from_identifier(Some(zone.name()))?;
    glib::DateTime::now(&zone).ok()
}

#[cfg(test)]
#[path = "../../tests/unit/pages/datetime.rs"]
pub(crate) mod tests;
