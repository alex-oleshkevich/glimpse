use std::time::Duration;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_dbus::night_light::{
    NightLightProvider, NightLightProviderHandle, NightLightProviderState,
};
use toml_edit::value;

use super::{Input, View};
use crate::bind::Bindings;
use crate::store::Key;

const SCHEDULE: Key = &["night-light", "schedule"];
const TEMPERATURE: Key = &["night-light", "temperature"];
const START: Key = &["night-light", "start-time"];
const END: Key = &["night-light", "end-time"];
const TRANSITION: Key = &["night-light", "transition-minutes"];
const CUSTOM: u32 = 2;
const HOURS: [&str; 2] = ["20:00", "07:00"];
pub const PREVIEW: Duration = Duration::from_secs(10);

pub fn bind(bindings: &Bindings, view: &View) {
    super::super::reveal(&view.night_schedule, &view.night_from, |at| at == CUSTOM);
    super::super::reveal(&view.night_schedule, &view.night_to, |at| at == CUSTOM);
    super::super::reveal(&view.night_schedule, &view.night_tone, |at| at != 0);
    super::super::reveal(&view.night_schedule, &view.night_preview, |at| at != 0);
    let summary = view.night_value.clone();
    view.night_schedule
        .connect_selected_item_notify(move |row| {
            if let Some(name) = row.selected_item().and_downcast::<gtk4::StringObject>() {
                summary.set_label(&name.string());
            }
        });

    let store = bindings.store().clone();
    view.night_schedule.connect_selected_notify(move |row| {
        let config = store.config();
        let light = &config.night_light;
        if row.selected() == CUSTOM && light.start_time.is_none() && light.end_time.is_none() {
            let [start, end] = HOURS;
            let keys = [(SCHEDULE, "schedule"), (START, start), (END, end)];
            let _ = store.set(keys.map(|(key, text)| (key, Some(value(text)))).into());
        }
    });
    let schedules = ["off", "automatic", "schedule"];
    bindings.choice(&view.night_schedule, SCHEDULE, &schedules, |config| {
        config.night_light.schedule.as_str().to_owned()
    });
    bindings.entry(&view.night_from, START, |config| {
        config.night_light.start_time.clone().unwrap_or_default()
    });
    bindings.entry(&view.night_to, END, |config| {
        config.night_light.end_time.clone().unwrap_or_default()
    });
    bindings.number(
        &view.temperature_row,
        &view.temperature.adjustment(),
        &gettext("Color Temperature"),
        TEMPERATURE,
        |config| f64::from(config.night_light.temperature),
        |kelvin| value(kelvin.round() as i64),
    );
    bindings.whole(&view.fade, TRANSITION, |config| {
        config.night_light.transition_minutes.into()
    });
}

pub async fn follow(input: relm4::Sender<Input>) -> zbus::Result<()> {
    let provider = NightLightProvider::start(zbus::Connection::session().await?);
    let handle = provider.handle();
    let mut states = handle.subscribe();
    loop {
        let state = states.borrow_and_update().clone();
        if input
            .send(Input::NightLight(handle.clone(), Box::new(state)))
            .is_err()
            || states.changed().await.is_err()
        {
            return Ok(());
        }
    }
}

pub fn can_preview(state: &NightLightProviderState) -> bool {
    state
        .current
        .as_ref()
        .is_some_and(|current| current.serving && !current.manual)
}

pub async fn preview(handle: NightLightProviderHandle, kelvin: u32) -> anyhow::Result<()> {
    let end = tokio::time::sleep(PREVIEW);
    tokio::pin!(end);
    let mut states = handle.subscribe();
    loop {
        let manual = states
            .borrow_and_update()
            .current
            .as_ref()
            .is_some_and(|current| current.manual);
        if !manual {
            handle.set_temperature(kelvin).await?;
        }
        tokio::select! {
            changed = states.changed() => changed?,
            () = &mut end => break,
        }
    }
    Ok(handle.clear_temperature_override().await?)
}
