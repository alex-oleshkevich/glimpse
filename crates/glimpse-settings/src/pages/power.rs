use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_config::{Config, ConfigError};
use glimpse_dbus::idle::{
    IdleInhibitorRecord, IdleProvider, IdleProviderError, IdleProviderHandle,
};
use glimpse_dbus::upower::{ChargeState, ChargeThreshold, Technology, WarningLevel};
use glimpse_services::{
    Battery, BatteryDependencies, BatteryHandle, BatteryState, BatterySupply, Charge, CommandError,
    Profiles, ServiceState,
};
use relm4::prelude::*;
use toml_edit::{DocumentMut, InlineTable, Item as Value, Table, TableLike, value};

use super::{Output, Undo, prompt, reveal};
use crate::bind::Bindings;
use crate::item::{Act, Event, Item, List};
use crate::live::follow;
use crate::store::{Key, Store, seed};
use crate::ui::ui;

type Listener = glimpse_config::IdleListener;

const LISTENERS: [Key; 2] = [
    &["idle", "profiles", "ac", "listeners"],
    &["idle", "profiles", "battery", "listeners"],
];
const CUSTOM: usize = 3;
const SHIPPED: [(&str, &str); CUSTOM] = [
    ("glimpse-dpms off", "glimpse-dpms on"),
    ("loginctl lock-session", ""),
    ("systemctl suspend", ""),
];
const LOCK: usize = 1;
const MODES: [&str; 3] = ["performance", "balanced", "power-saver"];

ui!(View: adw::ToolbarView = "power" {
    battery: adw::PreferencesGroup,
    charge: adw::ActionRow,
    charge_icon: gtk::Image,
    charge_bar: gtk::LevelBar,
    charge_value: gtk::Label,
    health_value: gtk::Label,
    preserve: adw::SwitchRow,
    capacity: adw::ActionRow,
    cycles: adw::ActionRow,
    model: adw::ActionRow,
    modes: adw::PreferencesGroup,
    row_performance: adw::ActionRow,
    row_balanced: adw::ActionRow,
    row_saver: adw::ActionRow,
    mode_performance: gtk::CheckButton,
    mode_balanced: gtk::CheckButton,
    mode_saver: gtk::CheckButton,
    idle_value: gtk::Label,
    awake: adw::ActionRow,
    allow: gtk::Button,
    enabled: adw::SwitchRow,
    respect: adw::SwitchRow,
    source: adw::ToggleGroup,
    steps: adw::PreferencesGroup,
    add_step: gtk::Button,
});

ui!(StepDialog: adw::Dialog = "idle_step" {
    action: adw::ComboRow,
    minutes: adw::SpinRow,
    custom: adw::PreferencesGroup,
    command: adw::EntryRow,
    resume: adw::EntryRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

fn action(step: &Listener) -> usize {
    SHIPPED
        .iter()
        .position(|shipped| *shipped == (step.on_idle.as_str(), step.on_resume.as_str()))
        .unwrap_or(CUSTOM)
}

fn describe(action: usize) -> (String, &'static str) {
    match action {
        0 => (gettext("Turn Off the Screen"), "video-display-symbolic"),
        LOCK => (gettext("Lock"), "system-lock-screen-symbolic"),
        2 => (gettext("Suspend"), "weather-clear-night-symbolic"),
        _ => (gettext("Custom"), "utilities-terminal-symbolic"),
    }
}

fn after(seconds: u64) -> String {
    match seconds {
        0 => gettext("Off"),
        seconds if seconds % 60 == 0 => {
            gettext("{minutes} min").replace("{minutes}", &(seconds / 60).to_string())
        }
        seconds => gettext("{seconds} s").replace("{seconds}", &seconds.to_string()),
    }
}

fn listeners(config: &Config, source: usize) -> &[Listener] {
    match source {
        0 => &config.idle.profiles.ac.listeners,
        _ => &config.idle.profiles.battery.listeners,
    }
}

fn held(table: &dyn TableLike) -> Option<Listener> {
    let mut document = DocumentMut::new();
    for (key, item) in table.iter() {
        document.insert(key, item.clone());
    }
    toml::from_str(&document.to_string()).ok()
}

fn fill(table: &mut dyn TableLike, step: &Listener) {
    let before = held(table).unwrap_or_default();
    let mut put = |key: &str, changed: bool, item: Value| {
        if changed || !table.contains_key(key) {
            table.insert(key, item);
        }
    };
    put(
        "timeout",
        before.timeout != step.timeout,
        value(step.timeout as i64),
    );
    put(
        "on-idle",
        before.on_idle != step.on_idle,
        value(&step.on_idle),
    );
    if before.on_resume != step.on_resume {
        put("on-resume", true, value(&step.on_resume));
    }
}

fn change_step(
    document: &mut DocumentMut,
    key: Key,
    merged: &[Listener],
    before: Option<&Listener>,
    after: Option<&Listener>,
) -> Result<(), ConfigError> {
    seed(document, key, merged)?;
    let missing = || ConfigError::Schema {
        message: "the idle step is no longer in the file".to_owned(),
    };
    let list = key
        .iter()
        .try_fold(document.as_item_mut(), |item, key| {
            item.as_table_like_mut()?.get_mut(key)
        })
        .ok_or_else(missing)?;
    if let Value::ArrayOfTables(tables) = list {
        let at = tables
            .iter()
            .position(|table| held(table).as_ref() == before);
        match (before.map(|_| at), after) {
            (None, Some(step)) => {
                let mut table = Table::new();
                fill(&mut table, step);
                tables.push(table);
            }
            (Some(at), Some(step)) => {
                let table = at.and_then(|at| tables.get_mut(at)).ok_or_else(missing)?;
                fill(table, step);
            }
            (Some(at), None) => {
                tables.remove(at.ok_or_else(missing)?);
            }
            (None, None) => {}
        }
        if tables.is_empty() {
            *list = value(toml_edit::Array::new());
        }
        return Ok(());
    }
    let entries = list.as_array_mut().ok_or_else(missing)?;
    let at = entries.iter().position(|entry| {
        let table = entry.as_inline_table();
        table.and_then(|table| held(table)).as_ref() == before
    });
    match (before.map(|_| at), after) {
        (None, Some(step)) => {
            let mut table = InlineTable::new();
            fill(&mut table, step);
            entries.push(table);
        }
        (Some(at), Some(step)) => {
            let table = at
                .and_then(|at| entries.get_mut(at))
                .and_then(toml_edit::Value::as_inline_table_mut)
                .ok_or_else(missing)?;
            fill(table, step);
        }
        (Some(at), None) => {
            entries.remove(at.ok_or_else(missing)?);
        }
        (None, None) => {}
    }
    Ok(())
}

fn clock(seconds: u32) -> String {
    let minutes = seconds.div_ceil(60);
    match minutes / 60 {
        0 => gettext("{minutes} min").replace("{minutes}", &minutes.to_string()),
        hours => gettext("{hours} h {minutes} min")
            .replace("{hours}", &hours.to_string())
            .replace("{minutes}", &(minutes % 60).to_string()),
    }
}

fn status(charge: &Charge) -> String {
    let timed = |text: String, seconds: Option<u32>, plain: String| match seconds {
        Some(seconds) if seconds > 0 => text.replace("{time}", &clock(seconds)),
        _ => plain,
    };
    match charge.state {
        ChargeState::Charging => timed(
            gettext("Charging, full in {time}"),
            charge.time_to_full,
            gettext("Charging"),
        ),
        ChargeState::Discharging => timed(
            gettext("{time} left"),
            charge.time_to_empty,
            gettext("Discharging"),
        ),
        ChargeState::Empty => gettext("Empty"),
        ChargeState::Full => gettext("Fully charged"),
        ChargeState::PendingCharge | ChargeState::PendingDischarge => gettext("Not charging"),
        ChargeState::Unknown => String::new(),
    }
}

fn app(record: &IdleInhibitorRecord) -> String {
    let names = [&record.process_name, &record.who, &record.bus_name];
    match names.into_iter().find(|name| !name.is_empty()) {
        Some(name) => glimpse_utils::clean(name, 60),
        None => gettext("An app"),
    }
}

fn sample() -> BatteryState {
    let charge = Charge {
        percentage: 78,
        state: ChargeState::Charging,
        icon_name: String::new(),
        time_to_empty: None,
        time_to_full: Some(2400),
        energy_rate_mw: None,
        warning: WarningLevel::None,
    };
    BatteryState {
        on_battery: false,
        display: Some(charge.clone()),
        internals: vec![BatterySupply {
            path: String::new(),
            charge,
            vendor: None,
            model: Some("Glimpse 74 Wh".into()),
            native_path: None,
            energy_mwh: None,
            energy_full_mwh: None,
            energy_full_design_mwh: None,
            capacity_pct: Some(91),
            voltage_mv: None,
            cycles: Some(212),
            technology: Technology::Unknown,
            charge_threshold: Some(ChargeThreshold {
                enabled: true,
                start: None,
                end: Some(80),
            }),
        }],
        devices: Vec::new(),
        profile: Some(Profiles {
            active: "balanced".into(),
            available: MODES.map(str::to_owned).to_vec(),
            performance_degraded: None,
        }),
    }
}

pub struct Power {
    view: View,
    store: Rc<Store>,
    live: bool,
    started: bool,
    handle: Option<BatteryHandle>,
    health: ServiceState,
    battery: BatteryState,
    idle: Option<IdleProvider>,
    awake: Option<(String, Vec<u64>)>,
    steps: Vec<Listener>,
    source: usize,
    list: List,
    removed: Vec<Box<dyn Fn()>>,
    quiet: Rc<Cell<bool>>,
}

pub enum Input {
    Shown,
    Battery(BatteryHandle, BatteryState, ServiceState),
    Provider(IdleProvider),
    Awake(Vec<IdleInhibitorRecord>),
    Mode(usize),
    Preserve(bool),
    Refresh,
    Restore,
    Source(u32),
    Step(Event),
    Add,
    Save(Option<Listener>, Listener),
    Undo(usize),
    Allow,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

async fn inhibitors(input: relm4::Sender<Input>) -> anyhow::Result<()> {
    let provider = IdleProvider::start(zbus::Connection::session().await?);
    let mut states = provider.handle().subscribe();
    if input.send(Input::Provider(provider)).is_err() {
        return Ok(());
    }
    loop {
        let records = states.borrow_and_update().inhibitors.clone();
        if input.send(Input::Awake(records)).is_err() || states.changed().await.is_err() {
            return Ok(());
        }
    }
}

#[relm4::component(pub)]
impl SimpleComponent for Power {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            connect_map => Input::Shown,
            #[template_child]
            idle_value {
                #[watch]
                set_label: &model.summary(),
            },
            #[template_child]
            awake {
                set_use_markup: false,
                #[watch]
                set_visible: model.awake.is_some(),
                #[watch]
                set_subtitle: model.awake.as_ref().map_or("", |(text, _)| text),
            },
            #[template_child]
            allow {
                #[watch]
                set_visible: model.awake.as_ref().is_some_and(|(_, ids)| !ids.is_empty()),
                connect_clicked => Input::Allow,
            },
            #[template_child]
            source {
                connect_active_notify[sender] => move |group| {
                    sender.input(Input::Source(group.active()));
                },
            },
            #[template_child]
            add_step {
                connect_clicked => Input::Add,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let mut model = Power {
            view: root.clone(),
            store: Rc::clone(bindings.store()),
            live,
            started: false,
            handle: None,
            health: match live {
                true => ServiceState::Starting,
                false => ServiceState::Running,
            },
            battery: match live {
                true => BatteryState::default(),
                false => sample(),
            },
            idle: None,
            awake: (!live).then(|| (gettext("Firefox: playing video"), vec![0])),
            steps: Vec::new(),
            source: 0,
            list: List::new(&root.steps, sender.input_sender(), Input::Step),
            removed: Vec::new(),
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        for (at, mode) in model.modes().into_iter().enumerate() {
            let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
            mode.1.connect_toggled(move |button| {
                if button.is_active() && !quiet.get() {
                    let _ = input.send(Input::Mode(at));
                }
            });
        }
        let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
        root.preserve.connect_active_notify(move |row| {
            if !quiet.get() {
                let _ = input.send(Input::Preserve(row.is_active()));
            }
        });
        bindings.switch(&root.enabled, &["idle", "enabled"], |config| {
            config.idle.enabled
        });
        bindings.switch(&root.respect, &["idle", "respect-inhibitors"], |config| {
            config.idle.respect_inhibitors
        });
        bindings.track(&root.steps, &gettext("Steps"), &LISTENERS);
        let input = sender.input_sender().clone();
        bindings.store().connect_changed(move |_| {
            let _ = input.send(Input::Refresh);
        });
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown => self.start(&sender),
            Input::Battery(handle, battery, health) => {
                self.handle = Some(handle);
                self.battery = battery;
                self.health = health;
            }
            Input::Provider(provider) => self.idle = Some(provider),
            Input::Awake(mut records) => {
                records.retain(|record| {
                    let targets = &record.targets;
                    targets.idle || targets.suspend || targets.shutdown
                });
                self.awake = records.first().map(|first| {
                    let mut text = app(first);
                    if !first.why.is_empty() {
                        text = format!("{text}: {}", glimpse_utils::clean(&first.why, 80));
                    }
                    if records.len() > 1 {
                        let more = gettext("and {count} more");
                        let more = more.replace("{count}", &(records.len() - 1).to_string());
                        text = format!("{text}, {more}");
                    }
                    let open = records.iter().filter(|record| record.can_release);
                    (text, open.map(|record| record.id).collect())
                });
            }
            Input::Mode(at) => self.choose_mode(MODES[at], &sender),
            Input::Preserve(on) => self.preserve(on, &sender),
            Input::Refresh => {}
            Input::Restore => {
                if let Some(handle) = &self.handle {
                    self.battery = handle.snapshot();
                }
            }
            Input::Source(at) => self.source = (at as usize).min(1),
            Input::Step(Event::Activate(at) | Event::Act(at, Act::Edit)) => {
                if let Some(step) = self.steps.get(at).cloned() {
                    self.edit(Some(step), &sender);
                }
            }
            Input::Step(Event::Act(at, Act::Remove)) => {
                if let Some(step) = self.steps.get(at).cloned() {
                    let back = self.store.keep(&[LISTENERS[self.source]]);
                    if self.save(Some(step), None, &sender) {
                        self.removed.push(Box::new(back));
                        let title = gettext("Step removed");
                        let (at, input) = (self.removed.len() - 1, sender.input_sender().clone());
                        let undo = Undo(Box::new(move || {
                            let _ = input.send(Input::Undo(at));
                        }));
                        let _ = sender.output(Output::Undo(title, undo));
                    }
                }
            }
            Input::Step(_) => {}
            Input::Add => self.edit(None, &sender),
            Input::Save(before, after) => {
                self.save(before, Some(after), &sender);
            }
            Input::Undo(at) => {
                if let Some(back) = self.removed.get(at) {
                    back();
                }
            }
            Input::Allow => self.release(&sender),
        }
        self.render();
    }
}

impl Power {
    fn modes(&self) -> [(adw::ActionRow, gtk::CheckButton); 3] {
        let view = &self.view;
        [
            (&view.row_performance, &view.mode_performance),
            (&view.row_balanced, &view.mode_balanced),
            (&view.row_saver, &view.mode_saver),
        ]
        .map(|(row, button)| (row.clone(), button.clone()))
    }

    fn start(&mut self, sender: &ComponentSender<Self>) {
        if !self.live || std::mem::replace(&mut self.started, true) {
            return;
        }
        let input = sender.input_sender().clone();
        follow::<Battery>(
            glimpse_config::Config::default(),
            |_| BatteryDependencies::default(),
            move |handle, state, health| {
                if let ServiceState::Degraded { reason } = &health {
                    tracing::warn!(reason, "the battery service is degraded");
                }
                input.send(Input::Battery(handle, state, health)).is_ok()
            },
        );
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            if let Err(error) = inhibitors(input).await {
                tracing::warn!("cannot follow the idle service: {error:#}");
            }
        });
    }

    fn ask(
        &self,
        sender: &ComponentSender<Self>,
        failed: String,
        work: impl Future<Output = Result<(), CommandError>> + Send + 'static,
    ) {
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        relm4::spawn(async move {
            if let Err(error) = work.await {
                tracing::warn!(%error, "the power setting was refused");
                let _ = output.send(Output::Toast(failed));
                let _ = input.send(Input::Restore);
            }
        });
    }

    fn choose_mode(&mut self, name: &'static str, sender: &ComponentSender<Self>) {
        let Some(profile) = &mut self.battery.profile else {
            return;
        };
        profile.active = name.to_owned();
        if let Some(handle) = self.handle.clone() {
            let failed = gettext("The power mode was not changed");
            self.ask(
                sender,
                failed,
                async move { handle.set_profile(name).await },
            );
        }
    }

    fn preserve(&mut self, on: bool, sender: &ComponentSender<Self>) {
        let Some(supply) = self.battery.internals.first_mut() else {
            return;
        };
        let path = supply.path.clone();
        if let Some(threshold) = &mut supply.charge_threshold {
            threshold.enabled = on;
        }
        if let Some(handle) = self.handle.clone() {
            let failed = gettext("The charge limit was not changed");
            self.ask(sender, failed, async move {
                handle.enable_charge_threshold(path, on).await
            });
        }
    }

    fn release(&mut self, sender: &ComponentSender<Self>) {
        let Some(provider) = &self.idle else {
            self.awake = None;
            return;
        };
        let handle: IdleProviderHandle = provider.handle();
        let ids = self.awake.as_ref().map(|(_, ids)| ids.clone());
        let failed = gettext("The computer is still kept awake");
        super::attempt(sender.output_sender(), None, failed, async move {
            for id in ids.unwrap_or_default() {
                match handle.release(id).await {
                    Ok(()) | Err(IdleProviderError::UnknownObject) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Ok(())
        });
    }

    fn save(
        &self,
        before: Option<Listener>,
        after: Option<Listener>,
        sender: &ComponentSender<Self>,
    ) -> bool {
        let key = LISTENERS[self.source];
        let merged = listeners(&self.store.config(), self.source).to_vec();
        let saved = self.store.edit(move |document| {
            change_step(document, key, &merged, before.as_ref(), after.as_ref())
        });
        match &saved {
            Ok(()) => self.store.write(),
            Err(error) => {
                tracing::warn!(%error, "the idle step was refused");
                let failed = gettext("The setting was not saved");
                let _ = sender.output(Output::Toast(failed));
            }
        }
        saved.is_ok()
    }

    fn summary(&self) -> String {
        let config = self.store.config();
        if !config.idle.enabled {
            return gettext("Off");
        }
        listeners(&config, 0)
            .iter()
            .find(|step| action(step) == LOCK && step.timeout > 0)
            .map_or_else(
                || gettext("Never locks"),
                |step| gettext("Lock after {time}").replace("{time}", &after(step.timeout)),
            )
    }

    fn edit(&self, before: Option<Listener>, sender: &ComponentSender<Self>) {
        let ui = <StepDialog as relm4::WidgetTemplate>::init(());
        ui.minutes.set_digits(match &before {
            Some(step) if step.timeout % 60 != 0 => 2,
            _ => 0,
        });
        if let Some(step) = &before {
            ui.set_title(&gettext("Edit Step"));
            ui.accept.set_label(&gettext("Save"));
            let minutes = step.timeout as f64 / 60.0;
            let adjustment = ui.minutes.adjustment();
            adjustment.set_upper(adjustment.upper().max(minutes));
            ui.minutes.set_value(minutes);
            ui.action.set_selected(action(step) as u32);
            ui.command.set_text(&step.on_idle);
            ui.resume.set_text(&step.on_resume);
        }
        reveal(&ui.action, &ui.custom, |at| at as usize == CUSTOM);

        let read = {
            let respect_inhibitors = before.as_ref().and_then(|step| step.respect_inhibitors);
            let (minutes, action) = (ui.minutes.downgrade(), ui.action.downgrade());
            let (command, resume) = (ui.command.downgrade(), ui.resume.downgrade());
            move || {
                let (on_idle, on_resume) = match SHIPPED.get(action.upgrade()?.selected() as usize)
                {
                    Some((on_idle, on_resume)) => ((*on_idle).into(), (*on_resume).into()),
                    None => (
                        command.upgrade()?.text().into(),
                        resume.upgrade()?.text().into(),
                    ),
                };
                Some(Listener {
                    timeout: (minutes.upgrade()?.value() * 60.0).round() as u64,
                    on_idle,
                    on_resume,
                    respect_inhibitors,
                })
            }
        };
        let taken: Vec<u64> = self
            .steps
            .iter()
            .filter(|step| Some(*step) != before.as_ref())
            .map(|step| step.timeout)
            .collect();
        let check: Rc<dyn Fn()> = {
            let read = read.clone();
            let (minutes, custom) = (ui.minutes.downgrade(), ui.custom.downgrade());
            let accept = ui.accept.downgrade();
            Rc::new(move || {
                let (Some(step), Some(minutes), Some(custom), Some(accept)) = (
                    read(),
                    minutes.upgrade(),
                    custom.upgrade(),
                    accept.upgrade(),
                ) else {
                    return;
                };
                let twice = step.timeout > 0 && taken.contains(&step.timeout);
                minutes.set_subtitle(&match twice {
                    true => gettext("Another step already uses this time"),
                    false => gettext("0 turns the step off"),
                });
                let empty = step.on_idle.trim().is_empty();
                let missing = empty.then(|| gettext("Enter a command to run"));
                custom.set_description(missing.as_deref());
                accept.set_sensitive(!twice && !empty);
            })
        };
        check();
        let run = Rc::clone(&check);
        ui.minutes
            .adjustment()
            .connect_value_changed(move |_| run());
        let run = Rc::clone(&check);
        ui.action.connect_selected_notify(move |_| run());
        ui.command.connect_changed(move |_| check());

        let input = sender.input_sender().clone();
        prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
            if let Some(after) = read() {
                let _ = input.send(Input::Save(before.clone(), after));
            }
        });
    }

    fn render(&mut self) {
        self.quiet.set(true);
        self.render_battery();
        self.quiet.set(false);
        self.steps = listeners(&self.store.config(), self.source).to_vec();
        self.steps.sort_by_key(|step| step.timeout);
        let mut items: Vec<Item> = self
            .steps
            .iter()
            .map(|step| {
                let kind = action(step);
                let (title, icon) = describe(kind);
                Item {
                    subtitle: match kind {
                        CUSTOM => glimpse_utils::clean(&step.on_idle, 120),
                        _ => String::new(),
                    },
                    icon: Some(icon),
                    value: after(step.timeout),
                    activatable: true,
                    menu: vec![
                        (Act::Edit, gettext("Edit…")),
                        (Act::Remove, gettext("Remove")),
                    ],
                    ..Item::new(title)
                }
            })
            .collect();
        if items.is_empty() {
            items.push(Item::empty(gettext("Nothing happens when idle")));
        }
        self.list.show(items);
    }

    fn render_battery(&self) {
        let view = &self.view;
        let supply = self.battery.internals.first();
        let starting = self.health == ServiceState::Starting;
        view.battery.set_visible(starting || supply.is_some());
        view.battery.set_sensitive(!starting);
        view.modes.set_sensitive(!starting);
        if supply.is_none() {
            view.preserve.set_visible(starting);
            for row in [&view.capacity, &view.cycles, &view.model] {
                row.set_visible(starting);
            }
        }
        if let Some(supply) = supply {
            let charge = self.battery.display.as_ref().unwrap_or(&supply.charge);
            view.charge.set_subtitle(&status(charge));
            view.charge_icon.set_icon_name(Some(&charge.icon_name()));
            view.charge_bar
                .set_value(f64::from(charge.percentage) / 100.0);
            let percent =
                |number: u32| gettext("{percent} %").replace("{percent}", &number.to_string());
            view.charge_value
                .set_label(&percent(charge.percentage.into()));
            let health = supply.capacity_pct.map(|health| percent(health.into()));
            view.health_value
                .set_label(health.as_deref().unwrap_or_default());
            let original = health
                .map(|health| gettext("{health} of the original").replace("{health}", &health));
            for (row, text) in [
                (&view.capacity, original),
                (&view.cycles, supply.cycles.map(|cycles| cycles.to_string())),
                (&view.model, supply.model.clone()),
            ] {
                row.set_use_markup(false);
                row.set_visible(text.is_some());
                row.set_subtitle(&glimpse_utils::clean(&text.unwrap_or_default(), 80));
            }
            let threshold = supply.charge_threshold.as_ref();
            view.preserve.set_visible(threshold.is_some());
            if let Some(threshold) = threshold {
                view.preserve.set_active(threshold.enabled);
                view.preserve.set_subtitle(&match threshold.end {
                    Some(end) => {
                        gettext("Stops charging at {percent}").replace("{percent}", &percent(end))
                    }
                    None => gettext("Stops charging before the battery is full"),
                });
            }
        }

        let profile = self.battery.profile.as_ref();
        view.modes.set_visible(starting || profile.is_some());
        if let Some(profile) = profile {
            for ((row, button), name) in self.modes().into_iter().zip(MODES) {
                row.set_visible(profile.available.iter().any(|held| held == name));
                if profile.active == name {
                    button.set_active(true);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/power.rs"]
pub(crate) mod tests;
