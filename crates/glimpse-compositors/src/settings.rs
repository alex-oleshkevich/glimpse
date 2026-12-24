use std::collections::BTreeMap;

use zbus::zvariant::{OwnedValue, Value};

use crate::contract::{Error, Item, setting};
use crate::model::{Setting, SettingChanges};

const MOST_LAYOUTS: usize = 4;
const LONGEST: usize = 256;

enum Check {
    Flag,
    Number(f64, f64),
    Choice(&'static [&'static str]),
    Layouts,
    Text,
}

fn known(name: &str) -> Option<Check> {
    Some(match name {
        setting::KEYBOARD_LAYOUTS => Check::Layouts,
        setting::KEYBOARD_OPTIONS | setting::POINTER_THEME => Check::Text,
        setting::KEYBOARD_REPEAT_DELAY => Check::Number(50.0, 5000.0),
        setting::KEYBOARD_REPEAT_RATE => Check::Number(0.0, 255.0),
        setting::MOUSE_SPEED | setting::TOUCHPAD_SPEED => Check::Number(-1.0, 1.0),
        setting::MOUSE_SCROLL_SPEED => Check::Number(0.0, 100.0),
        setting::POINTER_HIDE_AFTER => Check::Number(0.0, 86_400.0),
        setting::POINTER_SIZE => Check::Number(1.0, 255.0),
        setting::TOUCHPAD_CLICK => Check::Choice(&["", "fingers", "areas"]),
        setting::TOUCHPAD_SCROLL => Check::Choice(&["", "two-finger", "edge", "off", "button"]),
        setting::KEYBOARD_NUM_LOCK
        | setting::MOUSE_LEFT_HANDED
        | setting::MOUSE_ACCELERATION
        | setting::MOUSE_NATURAL_SCROLL
        | setting::TOUCHPAD_ENABLED
        | setting::TOUCHPAD_OFF_WHILE_TYPING
        | setting::TOUCHPAD_OFF_WITH_MOUSE
        | setting::TOUCHPAD_TAP
        | setting::TOUCHPAD_TAP_DRAG
        | setting::TOUCHPAD_NATURAL_SCROLL
        | setting::POINTER_FOCUS_FOLLOWS
        | setting::POINTER_FOLLOWS_FOCUS
        | setting::POINTER_HIDE_WHILE_TYPING => Check::Flag,
        _ => return None,
    })
}

pub fn check(changes: &SettingChanges) -> Result<(), Error> {
    for (name, wanted) in changes {
        let known = known(name)
            .ok_or_else(|| Error::Refused(format!("there is no setting {:?}", clip(name))))?;
        let fits = match (known, wanted) {
            (_, None) | (Check::Flag, Some(Setting::Flag(_))) => true,
            (Check::Number(least, most), Some(Setting::Number(number))) => {
                (least..=most).contains(number)
            }
            (Check::Choice(choices), Some(Setting::Text(text))) => choices.contains(&text.as_str()),
            (Check::Layouts, Some(Setting::Text(text))) => layouts(text),
            (Check::Text, Some(Setting::Text(text))) => {
                text.len() <= LONGEST && !text.contains(glimpse_utils::text::hostile)
            }
            _ => false,
        };
        if !fits {
            return Err(Error::Refused(format!("{name} cannot take this value")));
        }
    }
    Ok(())
}

fn layouts(text: &str) -> bool {
    let word = |text: &str| {
        (1..=64).contains(&text.len())
            && text
                .chars()
                .all(|it| it.is_ascii_alphanumeric() || matches!(it, '_' | '-'))
    };
    text.split(',').count() <= MOST_LAYOUTS
        && text.split(',').all(|layout| match layout.split_once('(') {
            Some((code, variant)) => word(code) && variant.strip_suffix(')').is_some_and(word),
            None => word(layout),
        })
}

fn clip(name: &str) -> String {
    crate::sanitize::sanitize(name, 64)
}

pub fn encode(values: impl IntoIterator<Item = (String, Setting)>) -> Item {
    values
        .into_iter()
        .filter_map(|(name, value)| {
            let value: Value<'static> = match value {
                Setting::Flag(flag) => flag.into(),
                Setting::Number(number) => number.into(),
                Setting::Text(text) => text.into(),
            };
            Some((name, OwnedValue::try_from(value).ok()?))
        })
        .collect()
}

pub fn decode(item: &Item) -> Result<BTreeMap<String, Setting>, Error> {
    item.iter()
        .map(|(name, value)| {
            let value = match &**value {
                Value::Bool(flag) => Setting::Flag(*flag),
                Value::F64(number) => Setting::Number(*number),
                Value::Str(text) => Setting::Text(text.to_string()),
                _ => {
                    return Err(Error::Refused(format!(
                        "{} is not a flag, a number or a text",
                        clip(name)
                    )));
                }
            };
            Ok((name.clone(), value))
        })
        .collect()
}

#[cfg(test)]
#[path = "../tests/unit/settings.rs"]
mod tests;
