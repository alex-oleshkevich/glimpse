use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gdk, glib};

const AREA: (f64, f64) = (310.0, 200.0);
const ALIGN: i32 = 120;
const THRESHOLD: f64 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub id: usize,
    pub name: String,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Select(usize),
    Place(usize, i32, i32),
}

fn align(at: i32, length: i32, other: i32, other_length: i32) -> i32 {
    let kept = at.clamp(other - length + 1, other + other_length - 1);
    let (start, end) = (other, other + other_length - length);
    if (kept - start).abs() <= ALIGN {
        start
    } else if (kept - end).abs() <= ALIGN {
        end
    } else {
        kept
    }
}

pub fn snap(moving: Rect, others: &[Rect]) -> (i32, i32) {
    others
        .iter()
        .flat_map(|other| {
            let y = align(moving.y, moving.h, other.y, other.h);
            let x = align(moving.x, moving.w, other.x, other.w);
            [
                (other.x - moving.w, y),
                (other.x + other.w, y),
                (x, other.y - moving.h),
                (x, other.y + other.h),
            ]
        })
        .filter(|(x, y)| {
            let placed = Rect {
                x: *x,
                y: *y,
                ..moving
            };
            !others.iter().any(|other| placed.overlaps(*other))
        })
        .min_by_key(|(x, y)| {
            let (dx, dy) = (i64::from(x - moving.x), i64::from(y - moving.y));
            dx * dx + dy * dy
        })
        .unwrap_or((moving.x, moving.y))
}

fn beside(key: gdk::Key, moving: Rect, others: &[Rect]) -> Option<(i32, i32)> {
    let left = others.iter().map(|other| other.x).min()?;
    let right = others.iter().map(|other| other.x + other.w).max()?;
    let top = others.iter().map(|other| other.y).min()?;
    let bottom = others.iter().map(|other| other.y + other.h).max()?;
    let (x, y) = match key {
        gdk::Key::Left => (left - moving.w, top),
        gdk::Key::Right => (right, top),
        gdk::Key::Up => (left, top - moving.h),
        gdk::Key::Down => (left, bottom),
        _ => return None,
    };
    Some(snap(Rect { x, y, ..moving }, others))
}

#[derive(Debug, Default)]
struct Shown {
    tiles: Vec<(Tile, gtk4::ToggleButton)>,
    handlers: Vec<glib::SignalHandlerId>,
    scale: f64,
    origin: (f64, f64),
    dragged: Option<usize>,
}

impl Shown {
    fn place(&self, rect: Rect) -> (f64, f64) {
        (
            self.origin.0 + f64::from(rect.x) * self.scale,
            self.origin.1 + f64::from(rect.y) * self.scale,
        )
    }

    fn others(&self, at: usize) -> Vec<Rect> {
        self.tiles
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != at)
            .map(|(_, (tile, _))| tile.rect)
            .collect()
    }
}

#[derive(Clone)]
pub struct Arrangement {
    area: gtk4::Fixed,
    shown: Rc<RefCell<Shown>>,
    moved: Rc<dyn Fn(Move)>,
}

impl Arrangement {
    pub fn new(slot: &adw::Bin, moved: impl Fn(Move) + 'static) -> Self {
        let area = gtk4::Fixed::builder()
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .width_request(AREA.0 as i32)
            .height_request(AREA.1 as i32)
            .build();
        slot.set_child(Some(&area));
        let shown = Rc::new(RefCell::new(Shown::default()));
        let moved: Rc<dyn Fn(Move)> = Rc::new(moved);

        let drag = gtk4::GestureDrag::new();
        drag.set_propagation_phase(gtk4::PropagationPhase::Capture);
        drag.connect_drag_begin({
            let shown = Rc::clone(&shown);
            move |_, x, y| {
                let mut shown = shown.borrow_mut();
                let hit = shown.tiles.iter().position(|(tile, button)| {
                    let (left, top) = shown.place(tile.rect);
                    (left..left + f64::from(button.width_request())).contains(&x)
                        && (top..top + f64::from(button.height_request())).contains(&y)
                });
                shown.dragged = hit;
            }
        });
        drag.connect_drag_update({
            let (shown, area) = (Rc::clone(&shown), area.downgrade());
            move |drag, dx, dy| {
                let shown = shown.borrow();
                let (Some(at), Some(area)) = (shown.dragged, area.upgrade()) else {
                    return;
                };
                if dx.hypot(dy) < THRESHOLD {
                    return;
                }
                drag.set_state(gtk4::EventSequenceState::Claimed);
                let (tile, button) = &shown.tiles[at];
                let (x, y) = shown.place(tile.rect);
                area.move_(button, x + dx, y + dy);
            }
        });
        drag.connect_drag_end({
            let (shown, moved) = (Rc::clone(&shown), Rc::clone(&moved));
            move |_, dx, dy| {
                let place = {
                    let mut shown = shown.borrow_mut();
                    let Some(at) = shown.dragged.take() else {
                        return;
                    };
                    if dx.hypot(dy) < THRESHOLD {
                        return;
                    }
                    let tile = &shown.tiles[at].0;
                    let rect = Rect {
                        x: tile.rect.x + (dx / shown.scale) as i32,
                        y: tile.rect.y + (dy / shown.scale) as i32,
                        ..tile.rect
                    };
                    let (x, y) = snap(rect, &shown.others(at));
                    Move::Place(tile.id, x, y)
                };
                moved(place);
            }
        });
        area.add_controller(drag);

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let (shown, moved) = (Rc::clone(&shown), Rc::clone(&moved));
            move |_, key, _, _| {
                let place = {
                    let shown = shown.borrow();
                    let Some(at) = shown.tiles.iter().position(|(_, tile)| tile.has_focus()) else {
                        return glib::Propagation::Proceed;
                    };
                    let tile = &shown.tiles[at].0;
                    beside(key, tile.rect, &shown.others(at))
                        .map(|(x, y)| Move::Place(tile.id, x, y))
                };
                match place {
                    Some(place) => {
                        moved(place);
                        glib::Propagation::Stop
                    }
                    None => glib::Propagation::Proceed,
                }
            }
        });
        area.add_controller(keys);
        Self { area, shown, moved }
    }

    pub fn show(&self, tiles: Vec<Tile>, selected: usize) {
        let left = tiles.iter().map(|tile| tile.rect.x).min().unwrap_or(0);
        let top = tiles.iter().map(|tile| tile.rect.y).min().unwrap_or(0);
        let width = tiles.iter().map(|tile| tile.rect.x + tile.rect.w).max();
        let height = tiles.iter().map(|tile| tile.rect.y + tile.rect.h).max();
        let width = f64::from(width.unwrap_or(1) - left).max(1.0);
        let height = f64::from(height.unwrap_or(1) - top).max(1.0);
        let scale = (AREA.0 / width).min(AREA.1 / height) * 0.9;
        let origin = (
            (AREA.0 - width * scale) / 2.0 - f64::from(left) * scale,
            (AREA.1 - height * scale) / 2.0 - f64::from(top) * scale,
        );

        let mut shown = self.shown.borrow_mut();
        if tiles.len() != shown.tiles.len() {
            shown.dragged = None;
        }
        shown.scale = scale;
        shown.origin = origin;
        let handlers = std::mem::take(&mut shown.handlers);
        let mut spare: Vec<_> = shown.tiles.drain(..).map(|(_, button)| button).collect();
        for (button, handler) in spare.iter().zip(handlers) {
            button.disconnect(handler);
        }
        spare.reverse();
        for tile in tiles {
            let button = spare.pop().unwrap_or_else(|| {
                let button = gtk4::ToggleButton::builder()
                    .css_classes(["monitor"])
                    .build();
                self.area.put(&button, 0.0, 0.0);
                button
            });
            button.set_label(&(tile.id + 1).to_string());
            button.set_tooltip_text(Some(&tile.name));
            button.set_size_request(
                (f64::from(tile.rect.w) * scale) as i32 - 2,
                (f64::from(tile.rect.h) * scale) as i32 - 2,
            );
            button.set_active(tile.id == selected);
            let (x, y) = shown.place(tile.rect);
            self.area.move_(&button, x, y);
            let (select, id) = (Rc::clone(&self.moved), tile.id);
            let handler = button.connect_clicked(move |button| {
                button.set_active(true);
                select(Move::Select(id));
            });
            shown.handlers.push(handler);
            shown.tiles.push((tile, button));
        }
        for button in spare {
            self.area.remove(&button);
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/arrangement.rs"]
pub(crate) mod tests;
