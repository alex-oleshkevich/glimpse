use gettextrs::gettext;
use glimpse_config::ColorFormat;
use gtk4::gdk;

use crate::host::{ActionSpec, Effect, Kind, Manifest, Plugin, Query, RowSpec, Sink};

pub struct Color;

pub fn parse(text: &str) -> Option<[u8; 3]> {
    let text = text.trim().to_ascii_lowercase();
    let css = match text.split_once('(') {
        Some((function @ ("rgb" | "hsl"), rest)) => {
            let arguments: Vec<&str> = rest
                .strip_suffix(')')?
                .split([' ', ','])
                .filter(|argument| !argument.is_empty())
                .collect();
            let valid = arguments.iter().enumerate().all(|(index, argument)| {
                let (number, max) = match argument.strip_suffix('%') {
                    Some(number) => (number, 100.0),
                    None if function == "rgb" => (*argument, 255.0),
                    None if index == 0 => (*argument, f32::MAX),
                    None => (*argument, 100.0),
                };
                number
                    .parse::<f32>()
                    .is_ok_and(|value| (0.0..=max).contains(&value))
            });
            if arguments.len() != 3 || !valid {
                return None;
            }
            format!("{function}({})", arguments.join(","))
        }
        Some(_) => return None,
        None => text,
    };
    let color = gdk::RGBA::parse(css.as_str()).ok()?;
    let channels = [color.red(), color.green(), color.blue()];
    (color.alpha() >= 1.0).then(|| channels.map(|channel| (channel * 255.0).round() as u8))
}

pub fn row(rgb: [u8; 3]) -> RowSpec {
    let hex = ColorFormat::Hex.render(rgb);
    let actions = ColorFormat::ALL
        .into_iter()
        .map(|format| {
            let title = match format {
                ColorFormat::Hex => gettext("Copy"),
                _ => gettext("Copy as {format}").replace("{format}", format.label()),
            };
            ActionSpec::new(format.name(), title, Effect::Copy(format.render(rgb)))
        })
        .collect();
    RowSpec {
        swatch: Some(rgb),
        actions,
        ..RowSpec::new(hex.clone(), Kind::Menu, hex)
    }
}

impl Plugin for Color {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "color",
            title: gettext("Color"),
            icon: "color-select-symbolic".to_owned(),
            prefix: None,
            priority: 88,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let rows = parse(&query.text).map(|rgb| RowSpec {
            keywords: vec![query.text.clone()],
            ..row(rgb)
        });
        sink.answer(&query, rows.into_iter().collect());
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/color.rs"]
pub(crate) mod tests;
