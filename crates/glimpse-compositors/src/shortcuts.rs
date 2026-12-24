use crate::client::get;
use crate::contract::{Error, Item, key};
use crate::model::{Run, Shortcut};
use crate::provider::{item, maybe, some};
use crate::sanitize::{NAME_CAP, sanitize};

const MOST: usize = 256;
const LONGEST: usize = 4096;
const MOST_ARGUMENTS: usize = 64;
const MODIFIERS: [(&str, &[&str]); 6] = [
    ("Ctrl", &["ctrl", "control"]),
    ("Alt", &["alt"]),
    ("Shift", &["shift"]),
    ("Super", &["super", "win"]),
    ("ISO_Level3_Shift", &["iso_level3_shift", "mod5"]),
    ("ISO_Level5_Shift", &["iso_level5_shift", "mod3"]),
];
const ALONE: [&str; 6] = ["print", "pause", "scroll_lock", "menu", "sys_req", "cancel"];

const ALIASES: [(&str, &str); 6] = [
    ("prior", "Page_Up"),
    ("next", "Page_Down"),
    ("kp_prior", "KP_Page_Up"),
    ("kp_next", "KP_Page_Down"),
    ("quoteleft", "grave"),
    ("quoteright", "apostrophe"),
];

pub fn canonical(keys: &str) -> Option<String> {
    let mut parts: Vec<&str> = keys.split('+').map(str::trim).collect();
    let key = parts.pop().filter(|key| {
        (1..=64).contains(&key.len())
            && key
                .chars()
                .all(|it| it.is_ascii_alphanumeric() || it == '_')
    })?;
    let alias = |(name, _): &&(&str, &str)| name.eq_ignore_ascii_case(key);
    let key = ALIASES.iter().find(alias).map_or(key, |(_, name)| *name);
    let mut held = [false; MODIFIERS.len()];
    for part in parts {
        let at = MODIFIERS
            .iter()
            .position(|(_, names)| names.iter().any(|name| name.eq_ignore_ascii_case(part)))?;
        held[at] = true;
    }
    let held = MODIFIERS.iter().zip(held).filter(|(_, held)| *held);
    let names = held.map(|((name, _), _)| *name).chain([key]);
    Some(names.collect::<Vec<_>>().join("+"))
}

pub fn same(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

pub fn blocks_typing(keys: &str) -> bool {
    let mut parts: Vec<String> = keys.split('+').map(str::to_ascii_lowercase).collect();
    let key = parts.pop().unwrap_or_default();
    let function = key
        .strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    let media = key.starts_with("xf86") || key.starts_with("0x1008");
    let free = function || media || ALONE.contains(&key.as_str());
    !free
        && !parts
            .iter()
            .any(|part| matches!(part.as_str(), "ctrl" | "alt" | "super"))
}

pub fn check(shortcuts: &[Shortcut]) -> Result<(), Error> {
    let refuse = |reason: &str| Err(Error::Refused(reason.to_owned()));
    if shortcuts.len() > MOST {
        return refuse("there are too many shortcuts");
    }
    let clean = |text: &str, cap: usize| {
        text.chars().count() <= cap && !text.contains(glimpse_utils::text::hostile)
    };
    for (index, shortcut) in shortcuts.iter().enumerate() {
        if canonical(&shortcut.keys).as_ref() != Some(&shortcut.keys) {
            return refuse("a shortcut has no valid keys");
        }
        if blocks_typing(&shortcut.keys) {
            return refuse("this key is needed for typing");
        }
        if shortcuts[..index]
            .iter()
            .any(|earlier| same(&earlier.keys, &shortcut.keys))
        {
            return refuse("a shortcut is listed twice");
        }
        if shortcut
            .title
            .as_ref()
            .is_some_and(|title| !clean(title, NAME_CAP))
        {
            return refuse("a title is too long or has control characters");
        }
        let runs = match &shortcut.run {
            Run::Program(arguments) => {
                arguments.len() <= MOST_ARGUMENTS
                    && arguments.first().is_some_and(|program| !program.is_empty())
                    && arguments.iter().all(|argument| clean(argument, LONGEST))
            }
            Run::Shell(command) => !command.trim().is_empty() && clean(command, LONGEST),
            Run::Compositor(_) => false,
        };
        if !runs {
            return refuse("a shortcut has no command that can be saved");
        }
    }
    Ok(())
}

pub fn encode(shortcut: &Shortcut) -> Item {
    let (program, shell, action) = match &shortcut.run {
        Run::Program(arguments) => (some(arguments.clone()), None, None),
        Run::Shell(command) => (None, some(command.clone()), None),
        Run::Compositor(action) => (None, None, some(action.clone())),
    };
    item([
        (key::KEYS, some(shortcut.keys.clone())),
        (key::TITLE, maybe(shortcut.title.clone())),
        (key::COMMAND, program),
        (key::SHELL, shell),
        (key::ACTION, action),
        (key::SAVED, some(shortcut.saved)),
    ])
}

pub fn decode(item: &Item) -> Option<Shortcut> {
    let has = |key| item.contains_key(key);
    let run = match (has(key::COMMAND), has(key::SHELL), has(key::ACTION)) {
        (true, false, false) => Run::Program(get(item, key::COMMAND)?),
        (false, true, false) => Run::Shell(get(item, key::SHELL)?),
        (false, false, true) => Run::Compositor(get(item, key::ACTION)?),
        _ => return None,
    };
    let title = match has(key::TITLE) {
        true => Some(get(item, key::TITLE)?),
        false => None,
    };
    Some(Shortcut {
        keys: get(item, key::KEYS)?,
        title,
        run,
        saved: get(item, key::SAVED).unwrap_or_default(),
    })
}

impl Shortcut {
    pub(crate) fn capped(self) -> Self {
        let text = |text: &str| sanitize(text, LONGEST);
        Self {
            keys: sanitize(&self.keys, NAME_CAP),
            title: self
                .title
                .as_deref()
                .and_then(crate::sanitize::capped_name_str),
            run: match &self.run {
                Run::Program(arguments) => Run::Program(
                    arguments
                        .iter()
                        .take(MOST_ARGUMENTS)
                        .map(|it| text(it))
                        .collect(),
                ),
                Run::Shell(command) => Run::Shell(text(command)),
                Run::Compositor(action) => Run::Compositor(text(action)),
            },
            saved: self.saved,
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/shortcuts.rs"]
mod tests;
