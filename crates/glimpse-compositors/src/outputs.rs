use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use crate::client::get;
use crate::contract::{Error, Item, key};
use crate::model::{Logical, Mode, Output, OutputLayout, Transform};
use crate::provider::{item, maybe, some};

const SCALES: RangeInclusive<f64> = 0.5..=4.0;
const FARTHEST: u32 = 1 << 20;

pub fn encode(layout: &OutputLayout) -> Item {
    item([
        (key::CONNECTOR, some(layout.connector.clone())),
        (key::ENABLED, maybe(layout.on)),
        (
            key::MODE,
            maybe(
                layout
                    .mode
                    .map(|mode| (mode.width, mode.height, mode.refresh_mhz)),
            ),
        ),
        (key::SCALE, maybe(layout.scale)),
        (key::POSITION, maybe(layout.position)),
        (
            key::TRANSFORM,
            maybe(layout.transform.map(Transform::as_str)),
        ),
        (key::VRR, maybe(layout.vrr)),
    ])
}

pub fn decode(item: &Item) -> Result<OutputLayout, Error> {
    let mut layout = OutputLayout::default();
    for key in item.keys() {
        let read = match key.as_str() {
            key::CONNECTOR => get(item, key).map(|connector| layout.connector = connector),
            key::ENABLED => get(item, key).map(|on| layout.on = Some(on)),
            key::MODE => get(item, key).map(|(width, height, refresh_mhz)| {
                layout.mode = Some(Mode {
                    width,
                    height,
                    refresh_mhz,
                });
            }),
            key::SCALE => get(item, key).map(|scale| layout.scale = Some(scale)),
            key::POSITION => get(item, key).map(|position| layout.position = Some(position)),
            key::TRANSFORM => get::<String>(item, key)
                .and_then(|name| Transform::parse(&name))
                .map(|transform| layout.transform = Some(transform)),
            key::VRR => get(item, key).map(|vrr| layout.vrr = Some(vrr)),
            _ => None,
        };
        read.ok_or_else(|| Error::Refused(format!("a layout cannot take this {key:?}")))?;
    }
    Ok(layout)
}

pub fn check(outputs: &[Output], layout: &[OutputLayout]) -> Result<(), Error> {
    let refuse = |reason: &str| Err(Error::Refused(reason.to_owned()));
    for (index, entry) in layout.iter().enumerate() {
        let Some(output) = outputs
            .iter()
            .find(|output| output.connector == entry.connector)
        else {
            return refuse("there is no such output");
        };
        if layout[..index]
            .iter()
            .any(|earlier| earlier.connector == entry.connector)
        {
            return refuse("an output is listed twice");
        }
        if entry
            .mode
            .is_some_and(|mode| output.modes.iter().all(|known| known.mode != mode))
        {
            return refuse("the output does not have this mode");
        }
        let present = output.logical.map(|logical| logical.scale);
        if entry
            .scale
            .is_some_and(|scale| !SCALES.contains(&scale) && present != Some(scale))
        {
            return refuse("the scale is out of range");
        }
        if entry
            .position
            .is_some_and(|(x, y)| x.unsigned_abs() > FARTHEST || y.unsigned_abs() > FARTHEST)
        {
            return refuse("the position is out of range");
        }
        if entry.vrr == Some(true) && output.vrr.is_none() {
            return refuse("the output has no variable refresh rate");
        }
    }

    let planned = |output: &Output| {
        layout
            .iter()
            .find(|entry| entry.connector == output.connector)
            .cloned()
            .unwrap_or_default()
    };
    if !outputs
        .iter()
        .any(|output| planned(output).on.unwrap_or(output.enabled))
    {
        return refuse("one output has to stay on");
    }
    let areas: Vec<_> = outputs
        .iter()
        .filter_map(|output| area(output, &planned(output)))
        .collect();
    let overlaps = areas.iter().enumerate().any(|(index, (x, y, w, h))| {
        areas[..index].iter().any(|(left, top, width, height)| {
            *x < left + width && *left < x + w && *y < top + height && *top < y + h
        })
    });
    match overlaps {
        true => refuse("two outputs overlap"),
        false => Ok(()),
    }
}

fn area(output: &Output, entry: &OutputLayout) -> Option<(i32, i32, i32, i32)> {
    if !entry.on.unwrap_or(output.enabled) {
        return None;
    }
    let (x, y) = entry
        .position
        .or_else(|| output.logical.map(|logical| (logical.x, logical.y)))?;
    let scale = entry
        .scale
        .or_else(|| output.logical.map(|logical| logical.scale))?;
    let transform = entry.transform.or(output.transform).unwrap_or_default();
    let (width, height) = entry.mode.or(output.mode)?.logical_size(scale, transform);
    Some((x, y, width, height))
}

pub fn settled(outputs: &[Output], layout: &[OutputLayout]) -> bool {
    layout.iter().all(|entry| {
        let Some(output) = outputs
            .iter()
            .find(|output| output.connector == entry.connector)
        else {
            return false;
        };
        if entry.on == Some(false) {
            return !output.enabled;
        }
        let logical =
            |matches: &dyn Fn(&Logical) -> bool| output.logical.as_ref().is_some_and(matches);
        (entry.on.is_none() || output.enabled)
            && (entry.mode.is_none() || entry.mode == output.mode)
            && entry
                .scale
                .is_none_or(|scale| logical(&|it| (it.scale - scale).abs() < 0.01))
            && entry
                .position
                .is_none_or(|position| logical(&|it| (it.x, it.y) == position))
    })
}

pub fn restored(outputs: &[Output], before: &[Output]) -> bool {
    let shown = |output: &Output| (output.enabled, output.mode, output.logical);
    outputs.iter().any(|output| output.enabled)
        && outputs.iter().all(|output| {
            before
                .iter()
                .find(|old| old.connector == output.connector)
                .is_none_or(|old| shown(old) == shown(output))
        })
}

#[derive(Debug, Default)]
pub struct Rescue {
    tried: BTreeSet<String>,
    lit: Option<String>,
}

impl Rescue {
    pub fn next(&mut self, outputs: &[Output]) -> Option<OutputLayout> {
        let (connector, on) = if outputs.iter().any(|output| output.enabled) {
            self.tried.clear();
            let lit = self.lit.as_ref()?;
            let on = |output: &&Output| output.enabled;
            outputs
                .iter()
                .filter(on)
                .find(|output| output.connector != *lit)?;
            let lit = self.lit.take()?;
            outputs
                .iter()
                .filter(on)
                .find(|output| output.connector == lit)?;
            (lit, false)
        } else {
            let dark = outputs
                .iter()
                .filter(|output| !self.tried.contains(&output.connector))
                .min_by_key(|output| !output.built_in())?;
            self.tried.insert(dark.connector.clone());
            self.lit = Some(dark.connector.clone());
            (dark.connector.clone(), true)
        };
        Some(OutputLayout {
            connector,
            on: Some(on),
            ..OutputLayout::default()
        })
    }
}

#[cfg(test)]
#[path = "../tests/unit/outputs.rs"]
mod tests;
