use gettextrs::gettext;
use glimpse_compositors::model::{Mode, Output, OutputLayout, Transform};

use crate::arrangement::Rect;

pub const TURNS: [Transform; 4] = [
    Transform::Normal,
    Transform::Rotated90,
    Transform::Rotated270,
    Transform::Rotated180,
];
const UNKNOWN: (i32, i32) = (1920, 1080);

#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    pub output: Output,
    pub name: String,
    pub on: bool,
    pub mode: Option<Mode>,
    pub scale: Option<f64>,
    pub position: Option<(i32, i32)>,
    pub transform: Transform,
    pub vrr: Option<bool>,
}

pub fn displays(outputs: &[Output]) -> Vec<Display> {
    let mut displays: Vec<Display> = outputs.iter().map(Display::new).collect();
    let names: Vec<String> = displays.iter().map(|it| it.name.clone()).collect();
    for display in &mut displays {
        if names.iter().filter(|name| **name == display.name).count() > 1 {
            display.name = format!("{} ({})", display.name, display.output.connector);
        }
    }
    displays
}

fn name(output: &Output) -> String {
    if output.built_in() {
        return gettext("Built-in Display");
    }
    let parts: Vec<&str> = [&output.make, &output.model]
        .into_iter()
        .filter_map(Option::as_deref)
        .collect();
    match parts.is_empty() {
        true => output.connector.clone(),
        false => glimpse_utils::clean(&parts.join(" "), 80),
    }
}

pub fn rate(refresh_mhz: u32) -> String {
    let hertz = format!("{:.2}", f64::from(refresh_mhz) / 1000.0);
    let hertz = hertz.trim_end_matches('0').trim_end_matches('.');
    gettext("{hertz} Hz").replace("{hertz}", hertz)
}

pub fn percent(scale: f64) -> String {
    gettext("{percent} %").replace("{percent}", &format!("{:.0}", scale * 100.0))
}

impl Display {
    fn new(output: &Output) -> Self {
        Self {
            name: name(output),
            on: output.enabled,
            mode: output.mode,
            scale: output.logical.map(|logical| logical.scale),
            position: output.logical.map(|logical| (logical.x, logical.y)),
            transform: output.transform.unwrap_or_default(),
            vrr: output.vrr,
            output: output.clone(),
        }
    }

    pub fn size(&self) -> (i32, i32) {
        let preferred = || self.output.modes.iter().find(|it| it.preferred);
        let mode = self
            .mode
            .or_else(|| preferred().or(self.output.modes.first()).map(|it| it.mode));
        mode.map_or(UNKNOWN, |mode| {
            mode.logical_size(self.scale.unwrap_or(1.0), self.transform)
        })
    }

    fn modes(&self) -> Vec<Mode> {
        let mut modes: Vec<Mode> = self.output.modes.iter().map(|it| it.mode).collect();
        modes.extend(self.output.mode.filter(|_| self.output.custom_mode));
        modes.sort_by_key(|mode| {
            let area = u64::from(mode.width) * u64::from(mode.height);
            std::cmp::Reverse((area, mode.width, mode.refresh_mhz))
        });
        modes.dedup();
        modes
    }

    pub fn resolutions(&self) -> Vec<(u32, u32)> {
        let mut sizes: Vec<_> = self
            .modes()
            .iter()
            .map(|mode| (mode.width, mode.height))
            .collect();
        sizes.dedup();
        sizes
    }

    pub fn rates(&self) -> Vec<u32> {
        let Some(present) = self.mode else {
            return Vec::new();
        };
        self.modes()
            .iter()
            .filter(|mode| (mode.width, mode.height) == (present.width, present.height))
            .map(|mode| mode.refresh_mhz)
            .collect()
    }

    pub fn choose_resolution(&mut self, at: usize) {
        let Some(size) = self.resolutions().get(at).copied() else {
            return;
        };
        let wanted = self.mode.map_or(u32::MAX, |mode| mode.refresh_mhz);
        self.mode = self
            .modes()
            .into_iter()
            .filter(|mode| (mode.width, mode.height) == size)
            .min_by_key(|mode| mode.refresh_mhz.abs_diff(wanted));
    }

    pub fn choose_rate(&mut self, at: usize) {
        if let (Some(refresh_mhz), Some(mode)) = (self.rates().get(at).copied(), &mut self.mode) {
            mode.refresh_mhz = refresh_mhz;
        }
    }

    pub fn scales(&self) -> Vec<f64> {
        let mut scales: Vec<f64> = (4..=12).map(|quarter| f64::from(quarter) / 4.0).collect();
        let present = self.output.logical.map(|logical| logical.scale);
        if let Some(present) = present
            && !scales.contains(&present)
        {
            scales.push(present);
            scales.sort_by(f64::total_cmp);
        }
        scales
    }

    pub fn turns(&self) -> Vec<Transform> {
        let mut turns = TURNS.to_vec();
        let present = self.output.transform.unwrap_or_default();
        if !turns.contains(&present) {
            turns.push(present);
        }
        turns
    }

    pub fn layout(&self, before: &Self) -> Option<OutputLayout> {
        let custom = self.output.custom_mode && self.mode == before.mode;
        (self.on || before.on).then(|| OutputLayout {
            connector: self.output.connector.clone(),
            on: (self.on != before.on).then_some(self.on),
            mode: self.mode.filter(|_| !custom),
            scale: self.scale,
            position: self.position,
            transform: (self.transform != before.transform).then_some(self.transform),
            vrr: self.vrr.filter(|_| self.vrr != before.vrr),
        })
    }
}

pub fn rects(displays: &[Display]) -> Vec<(usize, Rect)> {
    let mut rects = Vec::new();
    let lit = || displays.iter().enumerate().filter(|(_, it)| it.on);
    for (at, display) in lit() {
        let (w, h) = display.size();
        if let Some((x, y)) = display.position {
            rects.push((at, Rect { x, y, w, h }));
        }
    }
    for (at, display) in lit().filter(|(_, it)| it.position.is_none()) {
        let (w, h) = display.size();
        let right = rects.iter().map(|(_, rect)| rect.x + rect.w).max();
        let x = right.unwrap_or_default();
        rects.push((at, Rect { x, y: 0, w, h }));
    }
    rects.sort_by_key(|(at, _)| *at);
    rects
}

#[cfg(test)]
#[path = "../../../tests/unit/pages/displays/monitor.rs"]
mod tests;
