use adw::prelude::*;

use crate::search::descend;

#[derive(Debug, Clone, PartialEq)]
enum Value {
    On(bool),
    Choice(u32),
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone)]
struct Entry {
    widget: gtk4::Widget,
    title: String,
    value: Value,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot(Vec<Entry>);

fn read(widget: &gtk4::Widget) -> Option<Value> {
    if let Some(row) = widget.downcast_ref::<adw::SwitchRow>() {
        Some(Value::On(row.is_active()))
    } else if let Some(row) = widget.downcast_ref::<adw::ComboRow>() {
        Some(Value::Choice(row.selected()))
    } else if let Some(row) = widget.downcast_ref::<adw::SpinRow>() {
        Some(Value::Number(row.value()))
    } else if let Some(scale) = widget.downcast_ref::<gtk4::Scale>() {
        Some(Value::Number(scale.value()))
    } else if let Some(group) = widget.downcast_ref::<adw::ToggleGroup>() {
        Some(Value::Choice(group.active()))
    } else {
        widget
            .downcast_ref::<adw::EntryRow>()
            .map(|row| Value::Text(row.text().into()))
    }
}

fn write(widget: &gtk4::Widget, value: &Value) {
    match value {
        Value::On(on) => {
            if let Some(row) = widget.downcast_ref::<adw::SwitchRow>() {
                row.set_active(*on);
            }
        }
        Value::Choice(at) => {
            if let Some(row) = widget.downcast_ref::<adw::ComboRow>() {
                row.set_selected(*at);
            } else if let Some(group) = widget.downcast_ref::<adw::ToggleGroup>() {
                group.set_active(*at);
            }
        }
        Value::Number(number) => {
            if let Some(row) = widget.downcast_ref::<adw::SpinRow>() {
                row.set_value(*number);
            } else if let Some(scale) = widget.downcast_ref::<gtk4::Scale>() {
                scale.set_value(*number);
            }
        }
        Value::Text(text) => {
            if let Some(row) = widget.downcast_ref::<adw::EntryRow>() {
                row.set_text(text);
            }
        }
    }
}

fn title(widget: &gtk4::Widget) -> String {
    widget
        .downcast_ref::<adw::PreferencesRow>()
        .cloned()
        .or_else(|| {
            widget
                .ancestor(adw::PreferencesRow::static_type())
                .and_downcast()
        })
        .map(|row| row.title().into())
        .unwrap_or_default()
}

impl Snapshot {
    pub fn take(roots: &[gtk4::Widget]) -> Self {
        let mut entries = Vec::new();
        for root in roots {
            descend(root, &mut |widget| {
                if widget.has_css_class("item") || widget.has_css_class("no-reset") {
                    return false;
                }
                if let Some(value) = read(widget) {
                    entries.push(Entry {
                        widget: widget.clone(),
                        title: title(widget),
                        value,
                    });
                    return false;
                }
                true
            });
        }
        Self(entries)
    }

    pub fn changed(&self) -> Self {
        Self(
            self.0
                .iter()
                .filter(|entry| !entry.title.is_empty())
                .filter(|entry| read(&entry.widget).is_some_and(|value| value != entry.value))
                .cloned()
                .collect(),
        )
    }

    pub fn current(&self) -> Self {
        Self(
            self.0
                .iter()
                .filter_map(|entry| {
                    Some(Entry {
                        value: read(&entry.widget)?,
                        ..entry.clone()
                    })
                })
                .collect(),
        )
    }

    pub fn restore(&self) {
        for entry in &self.0 {
            write(&entry.widget, &entry.value);
        }
    }

    pub fn split(self) -> Vec<(String, Self)> {
        self.0
            .into_iter()
            .map(|entry| (entry.title.clone(), Self(vec![entry])))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
