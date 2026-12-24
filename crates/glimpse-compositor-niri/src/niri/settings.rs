use std::collections::BTreeMap;
use std::path::Path;

use glimpse_compositors::contract::{Error, setting};
use glimpse_compositors::model::{Setting, SettingChanges, Settings};
use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};

use super::files::{self, argument, child, parse, remove};

pub const FILE: &str = "glimpse/settings.kdl";
const HEADER: &str =
    "// Written by Glimpse when keyboard, pointer or shortcut settings change.\n\n";
const NEVER: f64 = u32::MAX as f64;

#[derive(Debug, Default)]
pub struct Sources {
    pub included: bool,
    pub system: Option<KdlNode>,
    nodes: Vec<(bool, KdlNode)>,
}

type Merged = BTreeMap<String, KdlNode>;

enum Shape {
    Flag,
    Mark(bool),
    Switch,
    Whole(f64),
    Number(f64),
    Names(&'static [(&'static str, &'static str)]),
    Accelerated,
    Factor,
    Timeout,
    Text(&'static str),
    Layouts,
    Options,
}

struct Row {
    name: &'static str,
    block: &'static str,
    child: &'static str,
    shape: Shape,
}

const fn row(name: &'static str, block: &'static str, child: &'static str, shape: Shape) -> Row {
    Row {
        name,
        block,
        child,
        shape,
    }
}

const ROWS: [Row; 25] = [
    row(setting::KEYBOARD_LAYOUTS, "xkb", "layout", Shape::Layouts),
    row(setting::KEYBOARD_OPTIONS, "xkb", "options", Shape::Options),
    row(
        setting::KEYBOARD_REPEAT_DELAY,
        "keyboard",
        "repeat-delay",
        Shape::Whole(600.0),
    ),
    row(
        setting::KEYBOARD_REPEAT_RATE,
        "keyboard",
        "repeat-rate",
        Shape::Whole(25.0),
    ),
    row(
        setting::KEYBOARD_NUM_LOCK,
        "keyboard",
        "numlock",
        Shape::Flag,
    ),
    row(
        setting::TOUCHPAD_ENABLED,
        "touchpad",
        "off",
        Shape::Mark(false),
    ),
    row(
        setting::TOUCHPAD_OFF_WHILE_TYPING,
        "touchpad",
        "dwt",
        Shape::Mark(true),
    ),
    row(
        setting::TOUCHPAD_OFF_WITH_MOUSE,
        "touchpad",
        "disabled-on-external-mouse",
        Shape::Mark(true),
    ),
    row(
        setting::TOUCHPAD_SPEED,
        "touchpad",
        "accel-speed",
        Shape::Number(0.0),
    ),
    row(setting::TOUCHPAD_TAP, "touchpad", "tap", Shape::Mark(true)),
    row(
        setting::TOUCHPAD_TAP_DRAG,
        "touchpad",
        "drag",
        Shape::Switch,
    ),
    row(
        setting::TOUCHPAD_CLICK,
        "touchpad",
        "click-method",
        Shape::Names(&[("clickfinger", "fingers"), ("button-areas", "areas")]),
    ),
    row(
        setting::TOUCHPAD_SCROLL,
        "touchpad",
        "scroll-method",
        Shape::Names(&[
            ("two-finger", "two-finger"),
            ("edge", "edge"),
            ("no-scroll", "off"),
            ("on-button-down", "button"),
        ]),
    ),
    row(
        setting::TOUCHPAD_NATURAL_SCROLL,
        "touchpad",
        "natural-scroll",
        Shape::Mark(true),
    ),
    row(
        setting::MOUSE_LEFT_HANDED,
        "mouse",
        "left-handed",
        Shape::Mark(true),
    ),
    row(
        setting::MOUSE_SPEED,
        "mouse",
        "accel-speed",
        Shape::Number(0.0),
    ),
    row(
        setting::MOUSE_ACCELERATION,
        "mouse",
        "accel-profile",
        Shape::Accelerated,
    ),
    row(
        setting::MOUSE_NATURAL_SCROLL,
        "mouse",
        "natural-scroll",
        Shape::Mark(true),
    ),
    row(
        setting::MOUSE_SCROLL_SPEED,
        "mouse",
        "scroll-factor",
        Shape::Factor,
    ),
    row(
        setting::POINTER_FOCUS_FOLLOWS,
        "input",
        "focus-follows-mouse",
        Shape::Mark(true),
    ),
    row(
        setting::POINTER_FOLLOWS_FOCUS,
        "input",
        "warp-mouse-to-focus",
        Shape::Mark(true),
    ),
    row(
        setting::POINTER_HIDE_AFTER,
        "cursor",
        "hide-after-inactive-ms",
        Shape::Timeout,
    ),
    row(
        setting::POINTER_HIDE_WHILE_TYPING,
        "cursor",
        "hide-when-typing",
        Shape::Flag,
    ),
    row(
        setting::POINTER_THEME,
        "cursor",
        "xcursor-theme",
        Shape::Text("default"),
    ),
    row(
        setting::POINTER_SIZE,
        "cursor",
        "xcursor-size",
        Shape::Whole(24.0),
    ),
];

pub fn read(config: &Path) -> Result<Sources, Error> {
    let ours = files::real(&config.with_file_name(FILE));
    let mut sources = Sources::default();
    for (path, node) in files::nodes(config)? {
        match node.name().value() {
            "include" => sources.included |= path == ours,
            "input" | "cursor" | "binds" => {
                sources.included &= path == ours;
                sources.nodes.push((path == ours, node));
            }
            _ => {}
        }
    }
    Ok(sources)
}

fn children(node: &KdlNode) -> impl Iterator<Item = &KdlNode> {
    node.children().into_iter().flat_map(KdlDocument::nodes)
}

fn text<'a>(block: Option<&'a KdlNode>, name: &str) -> &'a str {
    block
        .and_then(|block| child(block, name))
        .and_then(|node| argument(node, 0))
        .and_then(KdlValue::as_string)
        .unwrap_or_default()
}

fn number(value: &KdlValue) -> Option<f64> {
    value
        .as_i64()
        .map(|whole| whole as f64)
        .or_else(|| value.as_f64())
}

fn rounded(number: f64) -> f64 {
    (number * 1000.0).round() / 1000.0
}

impl Sources {
    pub fn sections<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (bool, &'a KdlNode)> {
        self.nodes
            .iter()
            .filter(move |(_, node)| node.name().value() == name)
            .map(|(ours, node)| (*ours, node))
    }

    fn merged(&self, with_ours: bool) -> Merged {
        let mut merged = Merged::new();
        for (ours, node) in &self.nodes {
            let section = node.name().value();
            if (*ours && !with_ours) || section == "binds" {
                continue;
            }
            for value in children(node) {
                let name = value.name().value();
                if (section, name) == ("input", "keyboard") {
                    for value in children(value) {
                        let name = format!("keyboard/{}", value.name().value());
                        merged.insert(name, value.clone());
                    }
                } else {
                    merged.insert(format!("{section}/{name}"), value.clone());
                }
            }
        }
        if let Some(system) = &self.system
            && merged.get("keyboard/xkb").is_none_or(unset)
        {
            merged.insert("keyboard/xkb".to_owned(), system.clone());
        }
        merged
    }

    pub fn follows_system(&self) -> bool {
        self.merged(false).get("keyboard/xkb").is_none_or(unset)
    }

    pub fn mod_key(&self) -> String {
        let merged = self.merged(true);
        let named = merged.get("input/mod-key");
        let named = named
            .and_then(|node| argument(node, 0))
            .and_then(KdlValue::as_string);
        named.unwrap_or("Super").to_owned()
    }

    pub fn settings(&self) -> Settings {
        let (user, now) = (self.merged(false), self.merged(true));
        let names = |test: &dyn Fn(&Row) -> bool| {
            let rows = ROWS.iter().filter(|row| test(row));
            rows.map(|row| row.name.to_owned()).collect()
        };
        Settings {
            values: ROWS
                .iter()
                .map(|row| (row.name.to_owned(), row.value(&now)))
                .collect(),
            changed: names(&|row| row.value(&now) != row.value(&user)),
            fixed: names(&|row| row.fixed(&user)),
            included: self.included,
        }
    }
}

fn unset(xkb: &KdlNode) -> bool {
    children(xkb).all(|node| {
        let empty = argument(node, 0).and_then(KdlValue::as_string) == Some("");
        empty
            && matches!(
                node.name().value(),
                "rules" | "model" | "layout" | "variant"
            )
    })
}

impl Row {
    fn holder(&self) -> String {
        match self.block {
            "touchpad" | "mouse" => format!("input/{}", self.block),
            "xkb" => "keyboard/xkb".to_owned(),
            block => format!("{block}/{}", self.child),
        }
    }

    fn whole_block(&self) -> bool {
        matches!(self.block, "touchpad" | "mouse" | "xkb")
    }

    fn node<'a>(&self, merged: &'a Merged) -> Option<&'a KdlNode> {
        let held = merged.get(&self.holder())?;
        match self.block {
            "touchpad" | "mouse" => child(held, self.child),
            _ => Some(held),
        }
    }

    fn fixed(&self, user: &Merged) -> bool {
        let present = self.node(user);
        match self.name {
            setting::POINTER_FOCUS_FOLLOWS | setting::POINTER_FOLLOWS_FOCUS => present.is_some(),
            setting::KEYBOARD_LAYOUTS | setting::KEYBOARD_OPTIONS => {
                present.is_some_and(|xkb| child(xkb, "file").is_some())
            }
            _ => false,
        }
    }

    fn value(&self, merged: &Merged) -> Setting {
        let node = self.node(merged);
        let first = node.and_then(|node| argument(node, 0));
        let flag = first.and_then(KdlValue::as_bool);
        let name = first.and_then(KdlValue::as_string);
        let amount = first.and_then(number);
        match &self.shape {
            Shape::Flag => Setting::Flag(node.is_some() && flag != Some(false)),
            Shape::Mark(on) => Setting::Flag(node.is_some() == *on),
            Shape::Switch => Setting::Flag(flag.unwrap_or(true)),
            Shape::Whole(default) | Shape::Number(default) => {
                Setting::Number(rounded(amount.unwrap_or(*default)))
            }
            Shape::Names(names) => {
                let known = names.iter().find(|(theirs, _)| Some(*theirs) == name);
                Setting::Text(known.map_or("", |(_, ours)| ours).to_owned())
            }
            Shape::Accelerated => Setting::Flag(name != Some("flat")),
            Shape::Factor => {
                let vertical = node
                    .and_then(|node| argument(node, "vertical"))
                    .and_then(number);
                Setting::Number(rounded(vertical.or(amount).unwrap_or(1.0)))
            }
            Shape::Timeout => {
                let after = amount.filter(|after| *after < NEVER).unwrap_or_default();
                Setting::Number(rounded(after / 1000.0))
            }
            Shape::Text(default) => Setting::Text(name.unwrap_or(default).to_owned()),
            Shape::Layouts => {
                let mut variants = text(node, "variant").split(',');
                let codes = match text(node, "layout") {
                    "" => "us",
                    codes => codes,
                };
                let layouts: Vec<_> = codes
                    .split(',')
                    .map(|code| match variants.next().unwrap_or_default().trim() {
                        "" => code.trim().to_owned(),
                        variant => format!("{}({variant})", code.trim()),
                    })
                    .collect();
                Setting::Text(layouts.join(","))
            }
            Shape::Options => Setting::Text(text(node, "options").to_owned()),
        }
    }

    fn put(&self, values: &mut KdlDocument, wanted: &Setting) {
        let present = values.get(self.child).cloned();
        let value = match (&self.shape, wanted) {
            (Shape::Flag, Setting::Flag(true)) => Some(self.with([])),
            (Shape::Flag | Shape::Switch, Setting::Flag(on)) => Some(self.with([(*on).into()])),
            (Shape::Mark(on), Setting::Flag(wanted)) => {
                (wanted == on).then(|| present.unwrap_or_else(|| self.with([])))
            }
            (Shape::Accelerated, Setting::Flag(false)) => Some(self.with(["flat".into()])),
            (Shape::Whole(_), Setting::Number(number)) => {
                Some(self.with([(number.round() as i64).into()]))
            }
            (Shape::Number(_), Setting::Number(number)) => {
                Some(self.with([rounded(*number).into()]))
            }
            (Shape::Factor, Setting::Number(number)) => {
                let mut node = self.with([rounded(*number).into()]);
                let sideways = present.as_ref().and_then(|node| {
                    let both = argument(node, "vertical").and(argument(node, 0));
                    argument(node, "horizontal").or(both)
                });
                if let Some(sideways) = sideways {
                    node.push(KdlEntry::new_prop("horizontal", sideways.clone()));
                }
                Some(node)
            }
            (Shape::Timeout, Setting::Number(seconds)) => {
                let after = match *seconds > 0.0 {
                    true => (seconds * 1000.0).round().max(1.0),
                    false => NEVER,
                };
                Some(self.with([(after as i64).into()]))
            }
            (Shape::Names(names), Setting::Text(name)) => names
                .iter()
                .find(|(_, ours)| ours == name)
                .map(|(theirs, _)| self.with([(*theirs).into()])),
            (Shape::Layouts, Setting::Text(layouts)) => {
                let pairs = layouts
                    .split(',')
                    .map(|layout| match layout.split_once('(') {
                        Some((code, variant)) => (code, variant.trim_end_matches(')')),
                        None => (layout, ""),
                    });
                let (codes, variants): (Vec<_>, Vec<_>) = pairs.unzip();
                remove(values, "variant");
                if variants.iter().any(|variant| !variant.is_empty()) {
                    files::set(values, "variant", [KdlEntry::new(variants.join(","))]);
                }
                Some(self.with([codes.join(",").into()]))
            }
            (Shape::Text(_) | Shape::Options, Setting::Text(text)) => {
                Some(self.with([text.as_str().into()]))
            }
            _ => None,
        };
        remove(values, self.child);
        values.nodes_mut().extend(value);
    }

    fn with<const N: usize>(&self, values: [KdlValue; N]) -> KdlNode {
        let mut node = KdlNode::new(self.child);
        values
            .into_iter()
            .for_each(|value| node.push(KdlEntry::new(value)));
        node
    }
}

pub fn edited(sources: &Sources, saved: &str, changes: &SettingChanges) -> Result<String, Error> {
    let (user, now) = (sources.merged(false), sources.merged(true));
    let mut blocks: BTreeMap<&str, KdlNode> = BTreeMap::new();
    for row in &ROWS {
        let before = row.value(&user);
        let wanted = match changes.get(row.name) {
            Some(Some(wanted)) => wanted.clone(),
            Some(None) => before.clone(),
            None => row.value(&now),
        };
        if wanted == before {
            continue;
        }
        if row.fixed(&user) {
            return Err(Error::Refused(format!("config.kdl sets {}", row.name)));
        }
        let block = blocks.entry(row.block).or_insert_with(|| {
            let start = user.get(&row.holder()).filter(|_| row.whole_block());
            start.cloned().unwrap_or_else(|| KdlNode::new(row.block))
        });
        row.put(block.ensure_children(), &wanted);
    }

    let mut input = blocks
        .remove("input")
        .unwrap_or_else(|| KdlNode::new("input"));
    let xkb = blocks.remove("xkb");
    let mut keyboard = blocks.remove("keyboard");
    if xkb.is_some() {
        let keyboard = keyboard.get_or_insert_with(|| KdlNode::new("keyboard"));
        keyboard.ensure_children().nodes_mut().extend(xkb);
    }
    let cursor = blocks.remove("cursor");
    let devices = [keyboard, blocks.remove("touchpad"), blocks.remove("mouse")];
    input
        .ensure_children()
        .nodes_mut()
        .extend(devices.into_iter().flatten());
    let input = Some(input).filter(|input| children(input).next().is_some());
    let binds = parse(body(saved))?.get("binds").cloned();
    files::render(
        HEADER,
        [input, cursor, binds].into_iter().flatten().collect(),
    )
}

pub fn with_binds(saved: &str, binds: Option<KdlNode>) -> Result<String, Error> {
    let mut saved = parse(body(saved))?;
    remove(&mut saved, "binds");
    let nodes = saved.nodes().iter().cloned().chain(binds).collect();
    files::render(HEADER, nodes)
}

fn body(saved: &str) -> &str {
    saved.strip_prefix(HEADER).unwrap_or(saved)
}

pub fn system_xkb(values: [&str; 4]) -> Option<KdlNode> {
    let mut xkb = KdlNode::new("xkb");
    let names = ["model", "layout", "variant", "options"];
    for (name, value) in names.into_iter().zip(values) {
        if !value.is_empty() {
            files::set(xkb.ensure_children(), name, [KdlEntry::new(value)]);
        }
    }
    xkb.children().is_some().then_some(xkb)
}

#[cfg(test)]
#[path = "../../tests/unit/settings.rs"]
mod tests;
