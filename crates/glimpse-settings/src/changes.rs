use adw::prelude::*;

use crate::search::descend;

#[derive(Debug, Clone, PartialEq)]
enum Value {
    On(bool),
    Choice(u32),
    Number(f64),
    Text(String),
    Pressed(bool),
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
    } else if let Some(button) = widget.downcast_ref::<gtk4::ToggleButton>() {
        Some(Value::Pressed(button.is_active()))
    } else if let Some(button) = widget.downcast_ref::<gtk4::CheckButton>() {
        Some(Value::Pressed(button.is_active()))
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
        Value::Pressed(on) => {
            if let Some(button) = widget.downcast_ref::<gtk4::ToggleButton>() {
                button.set_active(*on);
            } else if let Some(button) = widget.downcast_ref::<gtk4::CheckButton>() {
                button.set_active(*on);
            }
        }
    }
}

fn group(widget: &gtk4::Widget) -> Option<adw::PreferencesGroup> {
    widget
        .ancestor(adw::PreferencesGroup::static_type())
        .and_downcast()
}

fn title(widget: &gtk4::Widget) -> String {
    let row = widget
        .downcast_ref::<adw::PreferencesRow>()
        .cloned()
        .or_else(|| {
            widget
                .ancestor(adw::PreferencesRow::static_type())
                .and_downcast()
        })
        .filter(|_| !widget.is::<gtk4::CheckButton>())
        .map(|row| row.title())
        .filter(|title| !title.is_empty());
    let button = widget.is::<gtk4::ToggleButton>() || widget.is::<gtk4::CheckButton>();
    row.or_else(|| group(widget).filter(|_| button).map(|group| group.title()))
        .unwrap_or_default()
        .into()
}

impl Entry {
    fn same_choice(&self, other: &Self) -> bool {
        matches!(
            (&self.value, &other.value),
            (Value::Pressed(_), Value::Pressed(_))
        ) && self.title == other.title
            && group(&self.widget) == group(&other.widget)
    }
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
            .chunk_by(Entry::same_choice)
            .map(|entries| (entries[0].title.clone(), Self(entries.to_vec())))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
