use std::sync::LazyLock;

use gettextrs::dgettext;

const RULES: &str = "/usr/share/X11/xkb/rules/evdev.lst";

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Default)]
struct Rules {
    layouts: Vec<Layout>,
    options: Vec<(String, String)>,
}

static KNOWN: LazyLock<Rules> = LazyLock::new(|| match std::fs::read_to_string(RULES) {
    Ok(text) => parse(&text),
    Err(error) => {
        tracing::warn!(%error, "cannot read the list of keyboard layouts");
        Rules::default()
    }
});

fn parse(text: &str) -> Rules {
    let mut rules = Rules::default();
    let mut section = "";
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('!') {
            section = name.trim();
            continue;
        }
        let Some((code, rest)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let name = rest.trim().to_owned();
        match section {
            "layout" if code != "custom" => rules.layouts.push(Layout {
                code: code.to_owned(),
                name,
            }),
            "variant" => {
                if let Some((layout, name)) = name.split_once(": ") {
                    rules.layouts.push(Layout {
                        code: format!("{layout}({code})"),
                        name: name.to_owned(),
                    });
                }
            }
            "option" => rules.options.push((code.to_owned(), name)),
            _ => {}
        }
    }
    rules
        .layouts
        .sort_by(|left, right| left.name.cmp(&right.name));
    rules
}

pub fn translated(name: &str) -> String {
    match name.is_empty() {
        true => String::new(),
        false => dgettext("xkeyboard-config", name),
    }
}

pub fn layout(code: &str) -> Layout {
    let known = KNOWN.layouts.iter().find(|layout| layout.code == code);
    known.cloned().unwrap_or_else(|| Layout {
        code: code.to_owned(),
        name: code.to_owned(),
    })
}

pub fn option(code: &str) -> String {
    let known = KNOWN.options.iter().find(|(option, _)| option == code);
    known.map_or_else(|| code.to_owned(), |(_, name)| translated(name))
}

pub fn matches(search: &str, most: usize) -> Vec<Layout> {
    let wanted = search.trim().to_lowercase();
    let found = |text: &str| text.to_lowercase().contains(&wanted);
    KNOWN
        .layouts
        .iter()
        .filter(|layout| {
            found(&layout.code) || found(&layout.name) || found(&translated(&layout.name))
        })
        .take(most)
        .cloned()
        .collect()
}

#[cfg(test)]
#[path = "../tests/unit/xkb.rs"]
mod tests;
