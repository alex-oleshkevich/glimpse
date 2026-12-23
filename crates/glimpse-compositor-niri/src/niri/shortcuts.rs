use glimpse_compositors::contract::Error;
use glimpse_compositors::model::{Run, Shortcut};
use glimpse_compositors::shortcuts::{canonical, same};
use kdl::{KdlEntry, KdlNode, KdlValue};

use super::files::argument;
use super::settings::{self, Sources};

const TITLE: &str = "hotkey-overlay-title";

struct Bind<'a> {
    ours: bool,
    exact: (bool, String),
    press: String,
    node: &'a KdlNode,
}

impl<'a> Bind<'a> {
    fn read(ours: bool, node: &'a KdlNode, mod_key: &str) -> Option<Self> {
        let name = node.name().value();
        let is_mod = |part: &&str| part.trim().eq_ignore_ascii_case("mod");
        let parts: Vec<&str> = name.split('+').collect();
        let plain: Vec<&str> = parts.iter().copied().filter(|it| !is_mod(it)).collect();
        let resolved: Vec<&str> = parts
            .iter()
            .map(|part| if is_mod(part) { mod_key } else { part })
            .collect();
        Some(Self {
            ours,
            exact: (
                plain.len() < parts.len(),
                canonical(&plain.join("+"))?.to_ascii_lowercase(),
            ),
            press: canonical(&resolved.join("+"))?,
            node,
        })
    }

    fn shortcut(&self) -> Option<Shortcut> {
        let run = self.node.children()?.nodes().first()?;
        let words: Vec<String> = run
            .entries()
            .iter()
            .filter(|entry| entry.name().is_none())
            .map(|entry| word(entry.value()))
            .collect();
        let title = argument(self.node, TITLE).and_then(KdlValue::as_string);
        Some(Shortcut {
            keys: self.press.clone(),
            title: title.map(str::to_owned),
            run: match run.name().value() {
                "spawn" => Run::Program(words),
                "spawn-sh" => Run::Shell(words.join(" ")),
                action => Run::Compositor([&[action.to_owned()], &words[..]].concat().join(" ")),
            },
            saved: self.ours,
        })
    }
}

fn word(value: &KdlValue) -> String {
    match value.as_string() {
        Some(text) => text.to_owned(),
        None => value.to_string(),
    }
}

fn binds(sources: &Sources, with_ours: bool) -> Vec<Bind<'_>> {
    let mod_key = sources.mod_key();
    let mut all: Vec<Bind> = Vec::new();
    for (ours, section) in sources.sections("binds") {
        if ours && !with_ours {
            continue;
        }
        let nodes = section.children().into_iter().flat_map(|it| it.nodes());
        let new: Vec<_> = nodes
            .filter_map(|node| Bind::read(ours, node, &mod_key))
            .collect();
        all.retain(|bind| !new.iter().any(|new| new.exact == bind.exact));
        all.extend(new);
    }
    all
}

pub fn list(sources: &Sources) -> Vec<Shortcut> {
    let mut shortcuts: Vec<Shortcut> = Vec::new();
    for shortcut in binds(sources, true).iter().filter_map(Bind::shortcut) {
        let repeated = shortcuts
            .iter()
            .any(|listed| listed.saved && shortcut.saved && same(&listed.keys, &shortcut.keys));
        if !repeated {
            shortcuts.push(shortcut.capped());
        }
    }
    shortcuts
}

pub fn edited(sources: &Sources, saved: &str, shortcuts: &[Shortcut]) -> Result<String, Error> {
    let user = binds(sources, false);
    let mut section = KdlNode::new("binds");
    for shortcut in shortcuts {
        let mut names: Vec<&str> = user
            .iter()
            .filter(|bind| same(&bind.press, &shortcut.keys))
            .map(|bind| bind.node.name().value())
            .collect();
        if names.is_empty() {
            names.push(&shortcut.keys);
        }
        for name in names {
            section
                .ensure_children()
                .nodes_mut()
                .push(bind(name, shortcut));
        }
    }
    settings::with_binds(saved, (!shortcuts.is_empty()).then_some(section))
}

fn bind(name: &str, shortcut: &Shortcut) -> KdlNode {
    let mut node = KdlNode::new(name);
    if let Some(title) = &shortcut.title {
        node.push(KdlEntry::new_prop(TITLE, title.as_str()));
    }
    let (action, words) = match &shortcut.run {
        Run::Program(words) => ("spawn", words.clone()),
        Run::Shell(command) => ("spawn-sh", vec![command.clone()]),
        Run::Compositor(action) => (action.as_str(), Vec::new()),
    };
    let mut run = KdlNode::new(action);
    words
        .into_iter()
        .for_each(|word| run.push(KdlEntry::new(word)));
    node.ensure_children().nodes_mut().push(run);
    node
}

#[cfg(test)]
#[path = "../../tests/unit/shortcuts.rs"]
mod tests;
