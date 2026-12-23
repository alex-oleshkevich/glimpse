use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use chrono::{DateTime, Local};
use gettextrs::gettext;
use glimpse_config::{NotificationEdge, ScreenshotConfig};
use glimpse_shot::doc::document::{Document, Mark, Source, Style, Tool};
use glimpse_shot::doc::esc::EscOutcome;
use glimpse_shot::doc::naming::file_name;
use glimpse_shot::doc::wire::{self, RectV1, ResultV1, TargetV1};
use glimpse_shot::ports::{Clipboard as _, Windows};
use glimpse_shot::session::{self, Effect, Event, Face, FinishKey, Outcome, Phase, Target};
use glimpse_wayland::capture::CaptureError;
use glimpse_wayland::selection::Entry;
use glimpse_widgets::{
    ShotBanner, ShotCountdown, ShotRegion, ShotToolbar, ShotWindowEntry, ShotWindowList,
    duration_ms,
};
use gtk4::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use super::canvas::{
    Canvas, Editor, ZoomLevel, palette, palette_index, pressed_spring_tool, resize_text_entry,
    set_cursor, stroke, text_entry, tool_name, tool_named,
};
use super::{barrier, desktop_entry};
use crate::adapters::clipboard::HoldClipboard;
use crate::adapters::clock::SystemClock;
use crate::adapters::files::Disk;
use crate::adapters::screens::{self, WaylandScreens};
use crate::adapters::windows::{CompositorWindows, cropped, visible_crop};
use crate::cli::ScaleMode;
use crate::errors::OutputGone;
use crate::finish::{self, Destination};
use crate::headless::{self, Layout, Shot};
use crate::render::{self, Png};

const NAMESPACE: &str = "glimpse-shot";
const PROMPT_MAX: usize = 200;
const PORTAL_APP_MAX: usize = 200;
const FLASH_ALPHA: f64 = 0.6;
const TICK: Duration = Duration::from_millis(200);

#[derive(Clone)]
pub struct Options {
    pub target: Target,
    pub in_window: bool,
    pub delay: u32,
    pub cursor: bool,
    pub flash: bool,
    pub notify: bool,
    pub style: Style,
    pub prompt: Option<String>,
    pub portal: Option<String>,
    pub timeout: Option<u32>,
    pub json: bool,
    pub scale: ScaleMode,
    pub marks: Vec<Mark>,
    pub output: Option<PathBuf>,
    pub config: ScreenshotConfig,
    pub snapshot: Option<Layout>,
    pub tool: Option<Tool>,
    pub osd_edge: NotificationEdge,
}

pub enum Ended {
    Finished {
        outcome: Outcome,
        json: Option<String>,
    },
    HandedOff(Box<Handoff>),
    Failed(anyhow::Error),
}

pub struct Handoff {
    pub editor: Editor,
    pub target: Option<TargetV1>,
    pub taken: Option<DateTime<Local>>,
}

#[derive(Clone)]
struct Ui {
    window: gtk4::Window,
    canvas: Canvas,
    toolbar: ShotToolbar,
    revealer: gtk4::Revealer,
    list: ShotWindowList,
    region: ShotRegion,
    readout: gtk4::Label,
    text: gtk4::TextView,
    text_scroller: gtk4::ScrolledWindow,
    busy: adw::Spinner,
    toasts: adw::ToastOverlay,
}

struct Run {
    app: adw::Application,
    options: Options,
    clipboard: HoldClipboard,
    phase: RefCell<Phase>,
    target: RefCell<Option<TargetV1>>,
    taken: Cell<Option<DateTime<Local>>>,
    frozen: RefCell<Option<Source>>,
    png: RefCell<Option<Png>>,
    destination: RefCell<Option<Destination>>,
    error: RefCell<Option<anyhow::Error>>,
    ui: RefCell<Option<Ui>>,
    pill: RefCell<Option<gtk4::Window>>,
    watched: RefCell<Option<(gdk::Monitor, glib::SignalHandlerId)>>,
    animation: RefCell<Option<adw::TimedAnimation>>,
    flashed: Cell<bool>,
    enter_held: Cell<bool>,
    picking: Cell<Option<u64>>,
    ask_app: Cell<bool>,
    awake: Cell<u32>,
    over: Cell<bool>,
    ended: RefCell<Option<Finished>>,
}

type Finished = Box<dyn FnOnce(Ended)>;

pub struct Running(Rc<Run>);

impl Running {
    pub fn cancel(&self) {
        self.0.end(Outcome::Cancelled);
    }
}

pub fn start(
    app: &adw::Application,
    options: Options,
    ended: impl FnOnce(Ended) + 'static,
) -> Running {
    let face = Face {
        headless: options.portal.is_some(),
        notify: options.notify,
    };
    let until =
        (options.delay > 0).then(|| Instant::now() + Duration::from_secs(options.delay.into()));
    let (phase, effects) = session::start(options.target.clone(), until, face);
    let run = Rc::new(Run {
        app: app.clone(),
        clipboard: HoldClipboard,
        options,
        phase: RefCell::new(phase),
        target: RefCell::default(),
        taken: Cell::default(),
        frozen: RefCell::default(),
        png: RefCell::default(),
        destination: RefCell::default(),
        error: RefCell::default(),
        ui: RefCell::default(),
        pill: RefCell::default(),
        watched: RefCell::default(),
        animation: RefCell::default(),
        flashed: Cell::new(false),
        enter_held: Cell::new(false),
        picking: Cell::default(),
        ask_app: Cell::new(false),
        awake: Cell::new(0),
        over: Cell::new(false),
        ended: RefCell::new(Some(Box::new(ended))),
    });
    if let Some(seconds) = run.options.timeout {
        let weak = Rc::downgrade(&run);
        glib::timeout_add_seconds_local_once(seconds, move || {
            if let Some(run) = weak.upgrade() {
                run.send(Event::Timeout);
            }
        });
    }
    if let Some(until) = until {
        run.countdown(until);
    }
    run.effects(effects);
    Running(run)
}

impl Run {
    fn ui(&self) -> Option<Ui> {
        self.ui.borrow().clone()
    }

    fn send(self: &Rc<Self>, event: Event) {
        if self.over.get() {
            return;
        }
        let phase = self.phase.replace(Phase::Done(Outcome::Cancelled));
        let (phase, effects) = session::step(phase, event);
        self.phase.replace(phase);
        self.effects(effects);
    }

    fn effects(self: &Rc<Self>, effects: Vec<Effect>) {
        let events: Vec<Event> = effects
            .into_iter()
            .filter_map(|effect| self.perform(effect))
            .collect();
        for event in events {
            self.send(event);
        }
        let done = match &*self.phase.borrow() {
            Phase::Done(outcome) => Some(outcome.clone()),
            _ => None,
        };
        if let Some(outcome) = done {
            self.end(outcome);
        }
    }

    fn perform(self: &Rc<Self>, effect: Effect) -> Option<Event> {
        if self.over.get() {
            return None;
        }
        match effect {
            Effect::Capture(target) => Some(Event::Captured(self.capture(target))),
            Effect::Encode => {
                let weak = Rc::downgrade(self);
                super::encode(self.doc(), self.options.scale, move |encoded| {
                    if let Some(overlay) = weak.upgrade() {
                        let result = encoded.map(|png| drop(overlay.png.replace(Some(png))));
                        overlay.send(Event::Effected(Effect::Encode, result));
                    }
                });
                None
            }
            Effect::Write(requested) => {
                let written = match (&*self.png.borrow(), &*self.destination.borrow()) {
                    (Some(png), Some(destination)) => finish::write(
                        destination,
                        &requested,
                        &Disk,
                        &png.bytes,
                        &mut std::io::stdout().lock(),
                    )
                    .map_err(|error| format!("{error:#}")),
                    _ => Err("nothing was encoded".to_owned()),
                };
                let ask = self.ask_app.replace(false);
                Some(match written {
                    Ok(actual) => {
                        if ask {
                            super::result::open_with(&actual, None);
                        }
                        Event::Effected(Effect::Write(actual), Ok(()))
                    }
                    Err(reason) => Event::Effected(Effect::Write(requested), Err(reason)),
                })
            }
            Effect::Copy => {
                let entry = self.png.borrow().as_ref().map(|png| Entry {
                    mime: "image/png".to_owned(),
                    data: Arc::from(png.bytes.as_slice()),
                });
                let copied = match entry {
                    Some(entry) => self.clipboard.copy(vec![entry]),
                    None => Err("nothing was encoded".to_owned()),
                };
                Some(Event::Effected(Effect::Copy, copied))
            }
            Effect::Notify(notice) => {
                if let Err(error) = self.clipboard.notify(notice) {
                    tracing::warn!("{error:#}");
                }
                None
            }
            Effect::ShowToast(text) => {
                self.toast(&toast_text(&text));
                None
            }
            Effect::OpenInWindow if self.options.json => {
                self.error.replace(Some(OutputGone.into()));
                self.end(Outcome::Failed(OutputGone.to_string()));
                None
            }
            Effect::OpenInWindow => {
                self.hand_off();
                None
            }
            Effect::Share(path) => Some(Event::Effected(Effect::Share(path), Ok(()))),
        }
    }

    fn doc(&self) -> Option<Document> {
        self.ui()?.canvas.read(|editor| editor.exported())
    }

    fn toast(&self, text: &str) {
        if let Some(ui) = self.ui() {
            let toast = adw::Toast::new(text);
            toast.set_use_markup(false);
            ui.toasts.add_toast(toast);
        }
    }

    fn take(&self, target: Target) -> anyhow::Result<Shot> {
        self.taker().take(target)
    }

    fn taker(&self) -> Taker {
        Taker {
            snapshot: self.options.snapshot.clone(),
            cursor: self.options.cursor,
            scale: self.options.scale,
            marks: self.options.marks.clone(),
            clipboard: self.clipboard.clone(),
            frozen: self.frozen.borrow().clone(),
        }
    }

    fn capture(self: &Rc<Self>, target: Target) -> Result<Source, CaptureError> {
        let _hold = self.app.hold();
        self.wake();
        if let Some(pill) = self.pill.take() {
            pill.destroy();
            barrier();
        }
        let frozen = match &target {
            Target::PickWindow | Target::PickRegion => Target::CurrentScreen,
            other => other.clone(),
        };
        match self.take(frozen) {
            Ok(shot) => {
                let source = shot.doc.source.clone();
                self.target.replace(Some(shot.target));
                self.taken.set(Some(shot.taken));
                if matches!(source, Source::Output { .. }) {
                    self.frozen.replace(Some(source.clone()));
                }
                match self.options.in_window
                    && !matches!(target, Target::PickWindow | Target::PickRegion)
                {
                    true => self.flash_then_hand_off(
                        Editor::new(shot.doc, self.options.style).starting_with(self.options.tool),
                    ),
                    false => self.open(shot.doc, &target),
                }
                Ok(source)
            }
            Err(error) => {
                let reason = format!("{error:#}");
                self.error.replace(Some(error));
                Err(CaptureError::Failed(reason))
            }
        }
    }

    fn countdown(self: &Rc<Self>, until: Instant) {
        let window = layer_window(KeyboardMode::None);
        window.add_css_class("shot-countdown-surface");
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, false);
        }
        for edge in anchors(self.options.osd_edge) {
            window.set_anchor(*edge, true);
        }
        let output = match &self.options.target {
            Target::Screen(name) => Some(name.clone()),
            _ => self
                .options
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.focused_output.clone()),
        };
        window.set_monitor(output.as_deref().and_then(monitor_named).as_ref());
        let pill = ShotCountdown::new();
        pill.set_seconds(remaining(until));
        let weak = Rc::downgrade(self);
        pill.connect_cancelled(move |_| {
            if let Some(run) = weak.upgrade() {
                run.send(Event::Esc);
            }
        });
        window.set_child(Some(&pill));
        window.present();
        self.pill.replace(Some(window));
        self.awake.set(self.app.inhibit(
            None::<&gtk4::Window>,
            gtk4::ApplicationInhibitFlags::IDLE,
            Some(&gettext("Waiting to take a screenshot")),
        ));
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(run) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !matches!(*run.phase.borrow(), Phase::Countdown { .. }) {
                return glib::ControlFlow::Break;
            }
            pill.set_seconds(remaining(until));
            run.send(Event::Tick(Instant::now()));
            glib::ControlFlow::Continue
        });
    }

    fn open(self: &Rc<Self>, doc: Document, target: &Target) {
        let connector = headless::output_of(&doc);
        let mut editor = Editor::new(doc, self.options.style).starting_with(self.options.tool);
        editor.list_open = *target == Target::PickWindow;
        editor.picking_region = *target == Target::PickRegion;
        let canvas = Canvas::new(editor);

        let toolbar = ShotToolbar::new();
        toolbar.set_can_focus(false);
        toolbar.set_color(palette_index(self.options.style.color));
        toolbar.set_stroke(self.options.style.stroke as u32);
        toolbar.set_target_visible(self.options.portal.is_none() && self.frozen.borrow().is_some());
        toolbar.set_finish_actions(finish_actions(self.options.json));
        toolbar.set_finish_visible(self.options.portal.is_none());
        let revealer = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::SlideDown)
            .transition_duration(duration_ms())
            .child(&toolbar)
            .build();

        let banner = ShotBanner::new();
        banner.set_can_focus(false);
        match (&self.options.portal, &self.options.prompt) {
            (Some(app), _) => {
                banner.set_portal_request(&glimpse_utils::text::clean(app, PORTAL_APP_MAX));
            }
            (None, Some(prompt)) => {
                banner.set_prompt(&glimpse_utils::text::clean(prompt, PROMPT_MAX));
            }
            (None, None) => banner.set_visible(false),
        }

        let list = ShotWindowList::new();
        list.set_windows(&self.entries());

        let column = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Start)
            .margin_top(14)
            .build();
        column.append(&revealer);
        column.append(&banner);
        column.append(&list);

        let region = ShotRegion::new();
        region.set_can_target(false);

        let readout = gtk4::Label::builder()
            .halign(gtk4::Align::End)
            .valign(gtk4::Align::End)
            .margin_end(16)
            .margin_bottom(16)
            .can_target(false)
            .build();
        readout.add_css_class("shot-readout");

        let (text_scroller, text) = overlay_text_entry();

        let busy = adw::Spinner::builder()
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .width_request(48)
            .height_request(48)
            .can_target(false)
            .visible(false)
            .build();

        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(&canvas));
        overlay.add_overlay(&busy);
        overlay.add_overlay(&region);
        overlay.add_overlay(&readout);
        overlay.add_overlay(&text_scroller);
        overlay.add_overlay(&column);
        toolbar.set_movable(true);
        let placed = Rc::new(Cell::new(None));
        toolbar.connect_moved(glib::clone!(
            #[weak]
            overlay,
            #[weak]
            column,
            #[strong]
            placed,
            move |_, dx, dy| move_column(&overlay, &column, &placed, dx, dy)
        ));
        overlay.connect_get_child_position(glib::clone!(
            #[weak]
            column,
            #[upgrade_or]
            None,
            move |overlay, child| {
                let origin = placed
                    .get()
                    .filter(|_| child == column.upcast_ref::<gtk4::Widget>())?;
                let (x, y) = clamp_column(overlay, &column, origin);
                let (_, natural) = column.preferred_size();
                Some(gdk::Rectangle::new(
                    x.round() as i32,
                    y.round() as i32,
                    natural.width(),
                    natural.height(),
                ))
            }
        ));
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&overlay));

        let window = layer_window(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
        let monitor = monitor_named(&connector);
        window.set_monitor(monitor.as_ref());
        window.set_child(Some(&toasts));

        let ui = Ui {
            window,
            canvas,
            toolbar,
            revealer,
            list,
            region,
            readout,
            text,
            text_scroller,
            busy,
            toasts,
        };
        self.ui.replace(Some(ui.clone()));
        let weak = Rc::downgrade(self);
        ui.window.connect_destroy(move |_| {
            if let Some(run) = weak.upgrade()
                && !run.over.get()
            {
                run.ui.take();
                run.end(Outcome::Cancelled);
            }
        });
        self.wire(&ui);
        if let Some(monitor) = monitor {
            let weak = Rc::downgrade(self);
            let handler = monitor.connect_invalidate(move |_| {
                if let Some(run) = weak.upgrade() {
                    run.send(Event::OutputGone(connector.clone()));
                }
            });
            self.watched.replace(Some((monitor, handler)));
        }
        self.sync();
        ui.window.present();
    }

    fn wire(self: &Rc<Self>, ui: &Ui) {
        let weak = Rc::downgrade(self);
        ui.window.connect_map(move |_| {
            if let Some(run) = weak.upgrade() {
                run.flash();
            }
        });

        let pan = gtk4::GestureDrag::new();
        pan.set_button(gdk::BUTTON_PRIMARY);
        pan.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let last = Rc::new(Cell::new((0.0, 0.0)));
        let weak = Rc::downgrade(self);
        let origin = Rc::clone(&last);
        pan.connect_drag_begin(move |gesture, _, _| {
            let panning = weak
                .upgrade()
                .and_then(|run| run.ui())
                .and_then(|ui| ui.canvas.read(|editor| editor.panning).map(|p| (ui, p)))
                .filter(|(_, panning)| *panning);
            let Some((ui, _)) = panning else {
                gesture.set_state(gtk4::EventSequenceState::Denied);
                return;
            };
            gesture.set_state(gtk4::EventSequenceState::Claimed);
            origin.set((0.0, 0.0));
            set_cursor(&ui.canvas, "grabbing");
        });
        let weak = Rc::downgrade(self);
        let delta = Rc::clone(&last);
        pan.connect_drag_update(move |_, dx, dy| {
            let (lx, ly) = delta.replace((dx, dy));
            if let Some(run) = weak.upgrade()
                && let Some(ui) = run.ui()
                && ui.canvas.with(|editor| editor.pan_by(dx - lx, dy - ly)) == Some(true)
            {
                run.sync();
            }
        });
        let weak = Rc::downgrade(self);
        pan.connect_drag_end(move |_, _, _| {
            if let Some(run) = weak.upgrade()
                && let Some(ui) = run.ui()
            {
                let panning = ui.canvas.read(|editor| editor.panning).unwrap_or(false);
                set_cursor(&ui.canvas, if panning { "grab" } else { "crosshair" });
            }
        });
        ui.canvas.add_controller(pan);

        let drag = gtk4::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |_, x, y| {
            with_run(&weak, |run, ui| {
                run.commit_text();
                ui.canvas.with(|editor| editor.press(x, y));
            })
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |gesture, dx, dy| {
            let shift = shifted(gesture);
            if let Some((x, y)) = gesture.start_point() {
                with_run(&weak, |_, ui| {
                    ui.canvas
                        .with(|editor| editor.motion(x + dx, y + dy, shift));
                })
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |gesture, dx, dy| {
            let shift = shifted(gesture);
            if let Some((x, y)) = gesture.start_point() {
                with_run(&weak, |run, ui| {
                    let picked = ui.canvas.with(|editor| {
                        let picking = editor.picking_region;
                        editor.release(x + dx, y + dy, shift);
                        picking && !editor.picking_region
                    });
                    if picked == Some(true)
                        && let Some(Source::Output { name, .. }) = &*run.frozen.borrow()
                    {
                        run.target
                            .replace(Some(TargetV1::Region { name: name.clone() }));
                    }
                    if picked == Some(true) && run.options.in_window {
                        run.hand_off_later_from_canvas();
                    }
                })
            }
        });
        ui.canvas.add_controller(drag);

        let hover = gtk4::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        hover.connect_motion(move |controller, x, y| {
            if controller
                .current_event_state()
                .intersects(gdk::ModifierType::BUTTON1_MASK | gdk::ModifierType::BUTTON3_MASK)
            {
                return;
            }
            if let Some(run) = weak.upgrade()
                && let Some(ui) = run.ui()
            {
                let name = ui.canvas.hover(x, y).unwrap_or("crosshair");
                set_cursor(&ui.canvas, name);
            }
        });
        hover.connect_leave(|controller| {
            if let Some(widget) = controller.widget() {
                set_cursor(&widget, "crosshair");
            }
        });
        ui.canvas.add_controller(hover);

        let resize = gtk4::GestureDrag::new();
        resize.set_button(gdk::BUTTON_SECONDARY);
        let weak = Rc::downgrade(self);
        resize.connect_drag_begin(move |gesture, x, y| {
            if shifted(gesture) {
                with_run(&weak, |run, ui| {
                    run.commit_text();
                    ui.canvas.with(|editor| editor.press_resize(x, y));
                    ui.canvas.grab_focus();
                });
            }
        });
        let weak = Rc::downgrade(self);
        resize.connect_drag_update(move |gesture, dx, dy| {
            if let Some((x, y)) = gesture.start_point() {
                with_run(&weak, |_, ui| {
                    ui.canvas.with(|editor| {
                        if editor.resizing_mark() {
                            editor.motion(x + dx, y + dy, false);
                        }
                    });
                });
            }
        });
        let weak = Rc::downgrade(self);
        resize.connect_drag_end(move |gesture, dx, dy| {
            if let Some((x, y)) = gesture.start_point() {
                with_run(&weak, |_, ui| {
                    ui.canvas.with(|editor| {
                        if editor.resizing_mark() {
                            editor.release(x + dx, y + dy, false);
                        }
                    });
                });
            }
        });
        ui.canvas.add_controller(resize.clone());

        let undo = gtk4::GestureClick::new();
        undo.set_button(gdk::BUTTON_SECONDARY);
        let weak = Rc::downgrade(self);
        undo.connect_pressed(move |gesture, _, _, _| {
            if gesture
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK)
            {
                return;
            }
            with_run(&weak, |run, ui| {
                run.commit_text();
                run.edit(Editor::undo);
                ui.canvas.grab_focus();
            });
        });
        ui.canvas.add_controller(undo.clone());
        undo.group_with(&resize);

        let scroll = gtk4::EventControllerScroll::new(
            gtk4::EventControllerScrollFlags::VERTICAL | gtk4::EventControllerScrollFlags::DISCRETE,
        );
        let weak = Rc::downgrade(self);
        scroll.connect_scroll(move |controller, _, dy| {
            let state = controller.current_event_state();
            let Some(run) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if state.contains(gdk::ModifierType::CONTROL_MASK) {
                if state.intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::ALT_MASK)
                    || run.listing()
                {
                    return glib::Propagation::Proceed;
                }
                let Some(ui) = run.ui() else {
                    return glib::Propagation::Proceed;
                };
                if ui
                    .canvas
                    .read(|editor| editor.picking_region)
                    .unwrap_or(false)
                {
                    return glib::Propagation::Proceed;
                }
                run.commit_text();
                let changed = ui
                    .canvas
                    .with(|editor| {
                        let (px, py) = editor.pointer();
                        editor.zoom_at(-dy, px, py)
                    })
                    .unwrap_or(false);
                return if changed {
                    run.sync();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                };
            }
            if state.intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            let handled = run
                .ui()
                .and_then(|ui| ui.canvas.with(|editor| editor.scroll_stroke(dy)))
                .unwrap_or(false);
            if handled {
                run.sync();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        ui.canvas.add_controller(scroll);

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(run) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gdk::Key::Return | gdk::Key::KP_Enter
                    if !state.contains(gdk::ModifierType::SHIFT_MASK) =>
                {
                    run.commit_text();
                    run.enter_held.set(true);
                    run.sync();
                }
                gdk::Key::Escape => run.escape(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        ui.text.add_controller(keys);

        if self.options.portal.is_some() {
            let portal_keys = gtk4::EventControllerKey::new();
            portal_keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let weak = Rc::downgrade(self);
            portal_keys.connect_key_pressed(move |_, key, _, state| {
                let Some(run) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                run.portal_key_pressed(key, state)
            });
            ui.window.add_controller(portal_keys);
        }

        let weak = Rc::downgrade(self);
        ui.list.connect_window_picked(move |_, id| {
            if let Some(run) = weak.upgrade() {
                run.pick_window(id);
            }
        });

        let weak = Rc::downgrade(self);
        ui.toolbar.connect_tool_selected(move |_, name| {
            if let Some(tool) = tool_named(&name) {
                with_run(&weak, |run, ui| {
                    run.commit_text();
                    ui.canvas.with(|editor| editor.set_tool(tool));
                    ui.canvas.grab_focus();
                })
            }
        });
        let weak = Rc::downgrade(self);
        ui.toolbar.connect_target_selected(move |_, target| {
            if let Some(run) = weak.upgrade() {
                match target.as_str() {
                    "window" => run.open_list(),
                    _ => run.back_to_screen(),
                }
            }
        });
        let weak = Rc::downgrade(self);
        ui.toolbar.connect_color_selected(move |_, color| {
            with_run(&weak, |_, ui| {
                ui.canvas.with(|editor| editor.style.color = palette(color));
            })
        });
        let weak = Rc::downgrade(self);
        ui.toolbar.connect_stroke_selected(move |_, width| {
            with_run(&weak, |_, ui| {
                ui.canvas.with(|editor| editor.style.stroke = stroke(width));
            })
        });
        let weak = Rc::downgrade(self);
        ui.toolbar.connect_action(move |_, action| {
            let Some(run) = weak.upgrade() else {
                return;
            };
            run.commit_text();
            run.sync();
            match action.as_str() {
                "undo" => run.edit(Editor::undo),
                "redo" => run.edit(Editor::redo),
                "save" => run.finish(FinishKey::SaveAsClose),
                "save-as" => run.save_as(),
                "open-with" => run.open_with(),
                "open-window" => run.finish(FinishKey::OpenInWindow),
                "copy-close" => run.finish(FinishKey::CopyClose),
                "apply-crop" => run.edit(|editor| {
                    editor.apply_crop();
                }),
                _ => run.send(Event::Esc),
            }
            if let Some(ui) = run.ui() {
                ui.canvas.grab_focus();
            }
        });

        let shortcuts = gtk4::ShortcutController::new();
        let bind = |trigger: &str, letter: bool, act: fn(&Rc<Run>)| {
            let weak = Rc::downgrade(self);
            let enter = matches!(
                trigger,
                "Return" | "KP_Enter" | "<Shift>Return" | "<Shift>KP_Enter" | "<Shift>space"
            );
            let action = gtk4::CallbackAction::new(move |_, _| {
                let Some(run) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if (letter && run.typing()) || (enter && run.listing()) {
                    return glib::Propagation::Proceed;
                }
                act(&run);
                glib::Propagation::Stop
            });
            shortcuts.add_shortcut(gtk4::Shortcut::new(
                gtk4::ShortcutTrigger::parse_string(trigger),
                Some(action),
            ));
        };
        bind("c", true, |run| run.pick_tool("crop"));
        bind("a", true, |run| run.pick_tool("arrow"));
        bind("l", true, |run| run.pick_tool("line"));
        bind("p", true, |run| run.pick_tool("freehand"));
        bind("h", true, |run| run.pick_tool("highlighter"));
        bind("f", true, |run| run.pick_tool("filled-rect"));
        bind("o", true, |run| run.pick_tool("oval"));
        bind("d", true, |run| run.pick_tool("line"));
        bind("q", true, |run| run.pick_tool("freehand"));
        bind("g", true, |run| run.pick_tool("highlighter"));
        bind("e", true, |run| run.pick_tool("oval"));
        bind("t", true, |run| run.pick_tool("text"));
        bind("s", true, Run::back_to_screen);
        bind("space", true, |run| {
            let Some(ui) = run.ui() else {
                return;
            };
            let zoomed = ui.canvas.read(|editor| editor.zoomed()).unwrap_or(false);
            if zoomed {
                ui.canvas.with(|editor| editor.panning = true);
                set_cursor(&ui.canvas, "grab");
                run.sync();
            } else {
                run.whole_screen();
            }
        });
        if self.options.portal.is_none() {
            bind("w", true, Run::open_list);
        }
        bind("1", true, |run| run.pick_color(0));
        bind("2", true, |run| run.pick_color(1));
        bind("3", true, |run| run.pick_color(2));
        bind("4", true, |run| run.pick_color(3));
        bind("5", true, |run| run.pick_color(4));
        bind("bracketleft", true, |run| run.step_stroke(-1));
        bind("bracketright", true, |run| run.step_stroke(1));
        bind("grave", true, |run| run.step_stroke(-1));
        bind("asciitilde", true, |run| run.step_stroke(1));
        bind("<Control>z", true, |run| run.edit(Editor::undo));
        bind("<Control><Shift>z", true, |run| run.edit(Editor::redo));
        bind("Delete", true, |run| run.edit(Editor::delete));
        bind("x", true, |run| run.edit(Editor::delete));
        bind("BackSpace", true, |run| run.edit(Editor::delete));
        if self.options.portal.is_none() {
            bind("Escape", false, Run::escape);
            bind("Return", true, Run::enter);
            bind("KP_Enter", true, Run::enter);
            bind("<Shift>space", true, Run::enter);
            bind("<Shift>Return", true, |run| {
                run.finish(FinishKey::SaveAsClose)
            });
            bind("<Shift>KP_Enter", true, |run| {
                run.finish(FinishKey::SaveAsClose)
            });
            bind("<Alt>s", true, |run| run.finish(FinishKey::SaveAsClose));
            bind("<Control><Shift>s", true, Run::save_as);
            bind("<Control>c", true, |run| run.finish(FinishKey::CopyClose));
            bind("<Control>s", true, |run| run.finish(FinishKey::Save));
            bind("<Control>e", true, |run| {
                run.finish(FinishKey::OpenInWindow)
            });
        }
        for trigger in ["<Control>0", "<Control>grave"] {
            bind(trigger, true, |run| {
                run.zoom(|editor| editor.zoom_to(ZoomLevel::Fit))
            });
        }
        bind("<Control>1", true, |run| {
            run.zoom(|editor| editor.zoom_to(ZoomLevel::Actual))
        });
        for trigger in [
            "<Control>plus",
            "<Control>equal",
            "<Control>KP_Add",
            "<Control>3",
        ] {
            bind(trigger, true, |run| {
                run.zoom(|editor| editor.zoom_by_center(1.0))
            });
        }
        for trigger in ["<Control>minus", "<Control>KP_Subtract", "<Control>2"] {
            bind(trigger, true, |run| {
                run.zoom(|editor| editor.zoom_by_center(-1.0))
            });
        }
        ui.window.add_controller(shortcuts);

        let released = gtk4::EventControllerKey::new();
        released.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        released.connect_key_pressed(move |controller, _, _, state| {
            let Some(tool) = pressed_spring_tool(controller) else {
                return glib::Propagation::Proceed;
            };
            if state.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SHIFT_MASK
                    | gdk::ModifierType::SUPER_MASK
                    | gdk::ModifierType::META_MASK,
            ) {
                return glib::Propagation::Proceed;
            }
            let Some(run) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if run.typing() || run.listing() {
                return glib::Propagation::Proceed;
            }
            if let Some(ui) = run.ui()
                && ui.canvas.with(|editor| editor.tool_key_down(tool)) == Some(true)
            {
                run.sync();
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(self);
        released.connect_key_released(move |controller, key, _, _| {
            if let Some(run) = weak.upgrade() {
                if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space) {
                    run.enter_held.set(false);
                }
                if key == gdk::Key::space
                    && let Some(ui) = run.ui()
                    && ui
                        .canvas
                        .with(|editor| std::mem::replace(&mut editor.panning, false))
                        == Some(true)
                {
                    run.restore_cursor(&ui);
                    run.sync();
                }
                if let Some(tool) = pressed_spring_tool(controller)
                    && let Some(ui) = run.ui()
                    && ui.canvas.with(|editor| editor.tool_key_up(tool)) == Some(true)
                {
                    run.sync();
                }
            }
        });
        ui.window.add_controller(released);

        let weak = Rc::downgrade(self);
        ui.window.connect_is_active_notify(move |window| {
            if !window.is_active()
                && let Some(run) = weak.upgrade()
                && let Some(ui) = run.ui()
            {
                let cancelled = ui.canvas.with(Editor::cancel_tool_key).unwrap_or(false);
                let was_panning = ui
                    .canvas
                    .with(|editor| std::mem::replace(&mut editor.panning, false))
                    .unwrap_or(false);
                if was_panning {
                    run.restore_cursor(&ui);
                }
                if cancelled || was_panning {
                    run.sync();
                }
            }
        });
    }

    fn restore_cursor(&self, ui: &Ui) {
        let (x, y) = ui
            .canvas
            .read(|editor| editor.pointer())
            .unwrap_or((0.0, 0.0));
        set_cursor(&ui.canvas, ui.canvas.hover(x, y).unwrap_or("crosshair"));
    }

    fn zoom(self: &Rc<Self>, change: fn(&mut Editor) -> bool) {
        self.commit_text();
        if let Some(ui) = self.ui() {
            ui.canvas.with(change);
        }
        self.sync();
    }

    fn listing(&self) -> bool {
        self.ui()
            .and_then(|ui| ui.canvas.read(|editor| editor.list_open))
            .unwrap_or(false)
    }

    fn typing(&self) -> bool {
        self.ui()
            .and_then(|ui| ui.canvas.read(|editor| editor.typing.is_some()))
            .unwrap_or(false)
    }

    fn edit(self: &Rc<Self>, change: fn(&mut Editor)) {
        if let Some(ui) = self.ui() {
            ui.canvas.with(change);
        }
        self.sync();
    }

    fn enter(self: &Rc<Self>) {
        if self.enter_held.get() {
            return;
        }
        let applied = self
            .ui()
            .and_then(|ui| ui.canvas.with(Editor::apply_crop))
            .unwrap_or(false);
        match applied {
            true => {
                self.enter_held.set(true);
                self.sync();
            }
            false => self.finish(if self.options.portal.is_some() {
                FinishKey::Share
            } else {
                FinishKey::CopyClose
            }),
        }
    }

    fn portal_key_pressed(
        self: &Rc<Self>,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space) && self.listing()
            || key == gdk::Key::space && self.typing()
        {
            return glib::Propagation::Proceed;
        }
        let pending_crop = self
            .ui()
            .and_then(|ui| ui.canvas.read(|editor| editor.pending_crop.is_some()))
            .unwrap_or(false);
        match portal_key(key, state, pending_crop) {
            Some(PortalKey::Share | PortalKey::ApplyCrop) => {
                self.commit_text();
                self.enter();
            }
            Some(PortalKey::Refuse) => self.send(Event::Esc),
            None => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn pick_tool(self: &Rc<Self>, name: &str) {
        if let Some(tool) = tool_named(name) {
            self.edit_with(|editor| editor.set_tool(tool));
        }
    }

    fn pick_color(self: &Rc<Self>, index: u32) {
        self.edit_with(|editor| editor.style.color = palette(index));
    }

    fn step_stroke(self: &Rc<Self>, by: i32) {
        self.edit_with(|editor| editor.step_stroke(by));
    }

    fn edit_with(self: &Rc<Self>, change: impl FnOnce(&mut Editor)) {
        if let Some(ui) = self.ui() {
            ui.canvas.with(change);
        }
        self.sync();
    }

    fn commit_text(&self) {
        let Some(ui) = self.ui() else {
            return;
        };
        let buffer = ui.text.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        ui.canvas.with(|editor| editor.commit_text(&text));
    }

    fn escape(self: &Rc<Self>) {
        let Some(ui) = self.ui() else {
            self.send(Event::Esc);
            return;
        };
        if self.picking.take().is_some() {
            ui.busy.set_visible(false);
            return;
        }
        match ui.canvas.with(Editor::escape) {
            Some(EscOutcome::Cancel) | None => self.send(Event::Esc),
            Some(_) => self.sync(),
        }
    }

    fn finish(self: &Rc<Self>, key: FinishKey) {
        if self.options.portal.is_some() && key != FinishKey::Share {
            return;
        }
        if key == FinishKey::OpenInWindow && self.options.json {
            return;
        }
        let destination =
            match Destination::of(self.options.output.as_deref(), false, &self.options.config) {
                Ok(destination) => destination,
                Err(error) => {
                    if self.options.portal.is_some() {
                        self.end(Outcome::Failed(format!("{error:#}")));
                    } else {
                        self.toast(&format!("{error:#}"));
                    }
                    return;
                }
            };
        let requested = self
            .taken
            .get()
            .and_then(|taken| destination.requested(&self.options.config, taken));
        let path = if key == FinishKey::Share {
            requested
        } else {
            finish_path(key, requested, self.options.json)
        };
        self.destination.replace(Some(destination));
        self.send(Event::Finish(key, path));
    }

    fn open_with(self: &Rc<Self>) {
        self.ask_app.set(true);
        self.finish(FinishKey::SaveAsClose);
    }

    fn save_as(self: &Rc<Self>) {
        let Some(ui) = self.ui() else {
            return;
        };
        ui.window.set_visible(false);
        barrier();
        let dialog = gtk4::FileDialog::builder()
            .title(gettext("Save Screenshot"))
            .modal(true)
            .build();
        let taken = self.taken.get().unwrap_or_else(Local::now);
        match Destination::of(self.options.output.as_deref(), false, &self.options.config) {
            Ok(Destination::File(path)) => {
                dialog.set_initial_file(Some(&gio::File::for_path(path)))
            }
            Ok(Destination::Directory(dir)) => {
                if dir.is_dir() {
                    dialog.set_initial_folder(Some(&gio::File::for_path(dir)));
                }
                dialog.set_initial_name(Some(&file_name(&self.options.config.filename, taken)));
            }
            _ => dialog.set_initial_name(Some(&file_name(&self.options.config.filename, taken))),
        }
        let weak = Rc::downgrade(self);
        dialog.save(
            None::<&gtk4::Window>,
            None::<&gio::Cancellable>,
            move |chosen| {
                let Some(run) = weak.upgrade() else {
                    return;
                };
                if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                    run.destination
                        .replace(Some(Destination::File(path.clone())));
                    run.send(Event::Finish(FinishKey::SaveAsClose, Some(path)));
                }
                if let Some(ui) = run.ui() {
                    ui.window.present();
                    ui.canvas.grab_focus();
                }
            },
        );
    }

    fn whole_screen(self: &Rc<Self>) {
        let Some(ui) = self.ui() else {
            return;
        };
        if ui.canvas.read(|editor| editor.picking_region) != Some(true) {
            return;
        }
        ui.canvas.with(|editor| editor.picking_region = false);
        if let Some(Source::Output { name, .. }) = &*self.frozen.borrow() {
            self.target
                .replace(Some(TargetV1::Screen { name: name.clone() }));
        }
        self.sync();
        if self.options.in_window {
            self.hand_off_later_from_canvas();
        }
    }

    fn open_list(self: &Rc<Self>) {
        if self.options.portal.is_some() {
            return;
        }
        let Some(ui) = self.ui() else {
            return;
        };
        if self.frozen.borrow().is_some() && ui.canvas.read(|editor| !editor.drawn()) == Some(true)
        {
            ui.list.set_windows(&self.entries());
            ui.canvas.with(|editor| editor.list_open = true);
        }
        self.sync();
    }

    fn back_to_screen(self: &Rc<Self>) {
        let Some(ui) = self.ui() else {
            return;
        };
        let frozen = self.frozen.borrow().clone();
        let showing_window = ui
            .canvas
            .read(|editor| matches!(editor.doc.source, Source::Window { .. }));
        if let Some(frozen) = frozen
            && showing_window == Some(true)
            && ui.canvas.read(|editor| editor.drawn()) == Some(false)
        {
            if let Source::Output { name, .. } = &frozen {
                self.target
                    .replace(Some(TargetV1::Screen { name: name.clone() }));
            }
            ui.canvas.with(|editor| editor.replace_source(frozen));
        }
        ui.canvas.with(|editor| editor.list_open = false);
        self.sync();
    }

    fn pick_window(self: &Rc<Self>, id: u64) {
        if self.options.portal.is_some() {
            return;
        }
        let Some(ui) = self.ui() else {
            return;
        };
        if self.picking.get().is_some() {
            return;
        }
        self.picking.set(Some(id));
        ui.busy.set_visible(true);
        let taker = self.taker();
        let started = Instant::now();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let source = gio::spawn_blocking(move || taker.window_source(id)).await;
            let Some(run) = weak.upgrade() else {
                return;
            };
            if run.picking.get() != Some(id) || run.over.get() {
                return;
            }
            run.picking.set(None);
            tracing::debug!(elapsed = ?started.elapsed(), id, "the picked window arrived");
            match source {
                Ok(Ok(source)) => run.picked(source),
                Ok(Err(error)) => run.pick_failed(&format!("{error:#}")),
                Err(_) => run.pick_failed("the window capture stopped unexpectedly"),
            }
        });
    }

    fn picked(self: &Rc<Self>, source: Source) {
        let Some(ui) = self.ui() else {
            return;
        };
        ui.busy.set_visible(false);
        if let Source::Window {
            id, app_id, title, ..
        } = &source
        {
            self.target.replace(Some(TargetV1::Window {
                id: *id,
                app_id: app_id.clone(),
                title: title.clone(),
            }));
        }
        ui.canvas.with(|editor| {
            editor.replace_source(source);
            editor.list_open = false;
        });
        self.sync();
        if self.options.in_window {
            self.hand_off_later_from_canvas();
            return;
        }
        ui.canvas.grab_focus();
    }

    fn pick_failed(self: &Rc<Self>, reason: &str) {
        if let Some(ui) = self.ui() {
            ui.busy.set_visible(false);
        }
        self.toast(reason);
        self.sync();
    }

    fn entries(&self) -> Vec<ShotWindowEntry> {
        let (Some(snapshot), Some(Source::Output { name, .. })) =
            (&self.options.snapshot, &*self.frozen.borrow())
        else {
            return Vec::new();
        };
        let active = snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.active && workspace.output.as_deref() == Some(name))
            .map(|workspace| workspace.id.0);
        snapshot
            .windows
            .iter()
            .map(|window| {
                let info = window.app_id.as_deref().and_then(desktop_entry);
                let here = active.is_some() && window.workspace == active;
                ShotWindowEntry {
                    id: window.id,
                    app_id: window.app_id.clone(),
                    title: window.title.clone().unwrap_or_default(),
                    name: info.as_ref().map(|info| info.name().to_string()),
                    icon: info
                        .and_then(|info| info.icon())
                        .and_then(|icon| icon.downcast::<gio::ThemedIcon>().ok())
                        .and_then(|icon| icon.names().first().map(ToString::to_string)),
                    this_workspace: here,
                    focused: window.focused,
                    captured_when_picked: !(here
                        && window.floating
                        && window.output.as_deref() == Some(name)),
                }
            })
            .collect()
    }

    fn flash(self: &Rc<Self>) {
        let Some(ui) = self.ui() else {
            return;
        };
        if !self.listing() {
            ui.canvas.grab_focus();
        }
        if self.flashed.replace(true) {
            return;
        }
        if !(self.options.flash && animations_enabled()) {
            ui.revealer.set_reveal_child(true);
            return;
        }
        let canvas = ui.canvas.clone();
        let target = adw::CallbackAnimationTarget::new(move |alpha| {
            canvas.with(|editor| editor.flash = alpha);
        });
        let animation = flash_animation(&ui.canvas, &target);
        let revealer = ui.revealer.clone();
        animation.connect_done(move |_| revealer.set_reveal_child(true));
        animation.play();
        self.animation.replace(Some(animation));
    }

    fn sync(&self) {
        let Some(ui) = self.ui() else {
            return;
        };
        let Some(state) = ui.canvas.read(|editor| {
            let exported = editor.doc.exported_rect();
            let shown = match editor.doc.source {
                Source::Window { scale, .. } => {
                    Some((editor.view().factor * scale.0 * 100.0).round() as u32)
                }
                _ => None,
            };
            (
                editor.tool,
                editor.style,
                editor.history.can_undo(),
                editor.history.can_redo(),
                editor.typing.map(|at| editor.view().to_logical(at)),
                editor.list_open,
                editor.picking_region,
                editor.region(),
                matches!(editor.doc.source, Source::Window { .. }),
                readout(exported.width.0, exported.height.0, shown),
                editor.drawn(),
                editor.pending_crop.is_some(),
                editor.cursor(),
            )
        }) else {
            return;
        };
        let (
            tool,
            style,
            undo,
            redo,
            typing,
            list,
            picking,
            region,
            window,
            size,
            drawn,
            pending,
            cursor,
        ) = state;
        set_cursor(&ui.canvas, cursor);
        ui.toolbar.set_apply_visible(pending);
        ui.toolbar.set_tool(tool_name(tool));
        ui.toolbar.set_color(palette_index(style.color));
        ui.toolbar.set_stroke(style.stroke as u32);
        ui.toolbar.set_can_undo(undo);
        ui.toolbar.set_can_redo(redo);
        ui.toolbar
            .set_target(if list || window { "window" } else { "screen" });
        ui.toolbar.set_target_sensitive(!drawn);
        ui.list.set_visible(list);
        ui.revealer.set_visible(!picking);
        ui.region.set_visible(picking);
        ui.region
            .set_selection(region.map(|(selection, _)| selection));
        if let Some((_, crop)) = region {
            ui.region
                .set_size_text(&format!("{} × {}", crop.width.0, crop.height.0));
        }
        ui.readout.set_visible(!picking);
        ui.readout.set_text(&size);
        match typing {
            Some((x, y)) if !ui.text_scroller.is_visible() => {
                ui.text_scroller.set_margin_start(x.round() as i32);
                ui.text_scroller.set_margin_top(y.round() as i32);
                ui.text_scroller
                    .set_max_content_height((ui.canvas.height() - y.round() as i32 - 16).max(40));
                ui.text.buffer().set_text("");
                ui.text_scroller.set_visible(true);
                ui.text.grab_focus();
            }
            None if ui.text_scroller.is_visible() => {
                ui.text_scroller.set_visible(false);
                ui.canvas.grab_focus();
            }
            _ => {}
        }
    }

    fn hand_off(self: &Rc<Self>) {
        let Some(editor) = self.ui().and_then(|ui| ui.canvas.take_editor()) else {
            return;
        };
        self.give(editor);
    }

    fn hand_off_later_from_canvas(self: &Rc<Self>) {
        if let Some(editor) = self.ui().and_then(|ui| ui.canvas.take_editor()) {
            self.hand_off_later(editor);
        }
    }

    fn flash_then_hand_off(self: &Rc<Self>, editor: Editor) {
        if !flashes(self.options.flash, animations_enabled(), &editor.doc.source) {
            return self.hand_off_later(editor);
        }
        let window = layer_window(KeyboardMode::None);
        window.add_css_class("shot-flash");
        window.set_exclusive_zone(-1);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
        window.set_monitor(monitor_named(&headless::output_of(&editor.doc)).as_ref());
        let alpha = Rc::new(Cell::new(FLASH_ALPHA));
        let area = gtk4::DrawingArea::new();
        area.set_can_target(false);
        let shade = Rc::clone(&alpha);
        area.set_draw_func(move |_, cairo, _, _| {
            cairo.set_source_rgba(1.0, 1.0, 1.0, shade.get());
            if let Err(error) = cairo.paint() {
                tracing::warn!("cannot paint the flash: {error}");
            }
        });
        window.set_child(Some(&area));
        let slot = Rc::new(RefCell::new(Some(editor)));
        let weak = Rc::downgrade(self);
        window.connect_map(move |window| play_flash(window, &weak, &slot, &alpha));
        self.pill.replace(Some(window.clone()));
        window.present();
    }

    fn hand_off_later(self: &Rc<Self>, editor: Editor) {
        let weak = Rc::downgrade(self);
        let slot = RefCell::new(Some(editor));
        glib::idle_add_local_once(move || {
            if let (Some(run), Some(editor)) = (weak.upgrade(), slot.take()) {
                run.give(editor);
            }
        });
    }

    fn give(self: &Rc<Self>, mut editor: Editor) {
        if self.over.replace(true) {
            return;
        }
        editor.list_open = false;
        editor.picking_region = false;
        let handoff = Handoff {
            editor,
            target: self.target.take(),
            taken: self.taken.get(),
        };
        self.close();
        if let Some(ended) = self.ended.take() {
            ended(Ended::HandedOff(Box::new(handoff)));
        }
    }

    fn end(&self, outcome: Outcome) {
        if self.over.replace(true) {
            return;
        }
        let ended = match (outcome, self.error.take()) {
            (Outcome::Failed(_), Some(error)) => Ended::Failed(error),
            (outcome, _) => Ended::Finished {
                json: self.json_line(&outcome),
                outcome,
            },
        };
        self.close();
        if let Some(callback) = self.ended.take() {
            callback(ended);
        }
    }

    fn wake(&self) {
        let cookie = self.awake.replace(0);
        if cookie != 0 {
            self.app.uninhibit(cookie);
        }
    }

    fn close(&self) {
        self.wake();
        if let Some(pill) = self.pill.take() {
            pill.destroy();
        }
        if let Some((monitor, handler)) = self.watched.take() {
            monitor.disconnect(handler);
        }
        if let Some(ui) = self.ui.take() {
            ui.window.destroy();
        }
    }

    fn json_line(&self, outcome: &Outcome) -> Option<String> {
        if !self.options.json {
            return None;
        }
        let doc = self.doc()?;
        let png = self.png.borrow();
        result_line(outcome, &doc, png.as_ref()?, self.target.take()?)
    }
}

struct Taker {
    snapshot: Option<Layout>,
    cursor: bool,
    scale: ScaleMode,
    marks: Vec<Mark>,
    clipboard: HoldClipboard,
    frozen: Option<Source>,
}

impl Taker {
    fn take(&self, target: Target) -> anyhow::Result<Shot> {
        let screens = WaylandScreens {
            compositor: if self.snapshot.is_some() {
                screens::session()?
            } else {
                None
            },
            counted: RefCell::default(),
        };
        let windows = self.snapshot.clone().map(|layout| CompositorWindows {
            layout: RefCell::new(layout),
            clipboard: &self.clipboard,
            restore: true,
        });
        let deps = headless::Deps {
            screens: &screens,
            windows: windows.as_ref().map(|windows| windows as &dyn Windows),
            clipboard: &self.clipboard,
            files: &Disk,
            clock: &SystemClock,
            outputs: self
                .snapshot
                .as_ref()
                .map(headless::placed)
                .unwrap_or_default(),
            encode: &render::export,
            step: session::step,
        };
        headless::take(target, self.cursor, self.scale, &self.marks, &deps)
    }

    fn window_source(&self, id: u64) -> anyhow::Result<Source> {
        let window = self
            .snapshot
            .as_ref()
            .and_then(|layout| layout.windows.iter().find(|window| window.id == id));
        if let (Some(window), Some(layout), Some(Source::Output { name, scale, frame })) =
            (window, self.snapshot.as_ref(), &self.frozen)
            && window.floating
            && window.output.as_deref() == Some(name.as_str())
            && let Some(crop) = visible_crop(window, layout)
        {
            return Ok(Source::Window {
                id,
                app_id: window.app_id.clone(),
                title: window.title.clone(),
                scale: *scale,
                frame: cropped(frame, crop),
            });
        }
        Ok(self.take(Target::Window(id))?.doc.source)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortalKey {
    Share,
    ApplyCrop,
    Refuse,
}

fn portal_key(key: gdk::Key, state: gdk::ModifierType, pending_crop: bool) -> Option<PortalKey> {
    let others = state.intersects(
        gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK
            | gdk::ModifierType::HYPER_MASK
            | gdk::ModifierType::META_MASK,
    );
    if others {
        return None;
    }
    if state.contains(gdk::ModifierType::SHIFT_MASK) {
        return match key {
            gdk::Key::space if pending_crop => Some(PortalKey::ApplyCrop),
            gdk::Key::space => Some(PortalKey::Share),
            _ => None,
        };
    }
    match key {
        gdk::Key::Return | gdk::Key::KP_Enter if pending_crop => Some(PortalKey::ApplyCrop),
        gdk::Key::Return | gdk::Key::KP_Enter => Some(PortalKey::Share),
        gdk::Key::Escape => Some(PortalKey::Refuse),
        _ => None,
    }
}

fn finish_actions(json: bool) -> &'static [&'static str] {
    match json {
        true => &["save", "save-as", "open-with"],
        false => &["save", "save-as", "open-with", "open-window"],
    }
}

fn finish_path(key: FinishKey, requested: Option<PathBuf>, json: bool) -> Option<PathBuf> {
    match key {
        FinishKey::CopyClose | FinishKey::Copy => requested.filter(|_| json),
        FinishKey::Save | FinishKey::SaveAsClose => requested,
        FinishKey::OpenInWindow | FinishKey::Share => None,
    }
}

pub fn result_line(
    outcome: &Outcome,
    doc: &Document,
    png: &Png,
    target: TargetV1,
) -> Option<String> {
    let (path, copied) = match outcome {
        Outcome::Saved { path, copied } => (Some(path.clone()), *copied),
        Outcome::Shared(path) => (Some(path.clone()), false),
        Outcome::Copied => (None, true),
        _ => return None,
    };
    let (annotations, dropped) = wire::annotations(doc);
    let result = ResultV1 {
        version: 1,
        path: path
            .filter(|path| path != Path::new(finish::STDOUT))
            .map(|path| std::path::absolute(&path).unwrap_or(path)),
        copied,
        width: png.width,
        height: png.height,
        scale: headless::scale_of(doc),
        output: (!matches!(doc.source, Source::File { .. })).then(|| headless::output_of(doc)),
        target,
        crop: doc.crop.map(RectV1::from),
        dropped,
        annotations,
    };
    serde_json::to_string(&result).ok()
}

fn readout(width: i32, height: i32, shown: Option<u32>) -> String {
    let size = format!("{width} × {height}");
    match shown {
        Some(percent) if percent < 100 => gettext("{size} · scaled {percent}%")
            .replace("{size}", &size)
            .replace("{percent}", &percent.to_string()),
        _ => size,
    }
}

fn with_run(weak: &Weak<Run>, act: impl FnOnce(&Rc<Run>, &Ui)) {
    let Some(run) = weak.upgrade() else {
        return;
    };
    if let Some(ui) = run.ui() {
        act(&run, &ui);
    }
    run.sync();
}

fn shifted(gesture: &gtk4::GestureDrag) -> bool {
    gesture
        .current_event_state()
        .contains(gdk::ModifierType::SHIFT_MASK)
}

fn flashes(flash: bool, animated: bool, source: &Source) -> bool {
    flash && animated && matches!(source, Source::Output { .. })
}

fn animations_enabled() -> bool {
    duration_ms() > 0
        && gtk4::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations())
}

fn play_flash(
    window: &gtk4::Window,
    run: &std::rc::Weak<Run>,
    slot: &Rc<RefCell<Option<Editor>>>,
    alpha: &Rc<Cell<f64>>,
) {
    let painted = window.child();
    let shade = Rc::clone(alpha);
    let target = adw::CallbackAnimationTarget::new(move |value| {
        shade.set(value);
        if let Some(area) = &painted {
            area.queue_draw();
        }
    });
    let animation = flash_animation(window, &target);
    let (done, slot) = (run.clone(), Rc::clone(slot));
    animation.connect_done(move |_| {
        let (Some(run), Some(editor)) = (done.upgrade(), slot.take()) else {
            return;
        };
        if let Some(flash) = run.pill.take() {
            flash.destroy();
        }
        run.give(editor);
    });
    animation.play();
    if let Some(run) = run.upgrade() {
        run.animation.replace(Some(animation));
    }
}

fn flash_animation(
    widget: &impl IsA<gtk4::Widget>,
    target: &impl IsA<adw::AnimationTarget>,
) -> adw::TimedAnimation {
    adw::TimedAnimation::builder()
        .widget(widget)
        .value_from(FLASH_ALPHA)
        .value_to(0.0)
        .duration(duration_ms())
        .easing(adw::Easing::EaseInCubic)
        .target(target)
        .build()
}

fn layer_window(keyboard: KeyboardMode) -> gtk4::Window {
    let window = gtk4::Window::new();
    window.init_layer_shell();
    window.set_namespace(Some(NAMESPACE));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(keyboard);
    window
}

fn anchors(edge: NotificationEdge) -> &'static [Edge] {
    match edge {
        NotificationEdge::TopLeft => &[Edge::Top, Edge::Left],
        NotificationEdge::TopCenter => &[Edge::Top],
        NotificationEdge::TopRight => &[Edge::Top, Edge::Right],
        NotificationEdge::BottomLeft => &[Edge::Bottom, Edge::Left],
        NotificationEdge::BottomCenter => &[Edge::Bottom],
        NotificationEdge::BottomRight => &[Edge::Bottom, Edge::Right],
    }
}

fn monitor_named(connector: &str) -> Option<gdk::Monitor> {
    let display = gdk::Display::default()?;
    display
        .monitors()
        .iter::<gdk::Monitor>()
        .flatten()
        .find(|monitor| monitor.connector().is_some_and(|name| name == connector))
}

fn move_column(
    overlay: &gtk4::Overlay,
    column: &gtk4::Box,
    placed: &Cell<Option<(f64, f64)>>,
    dx: f64,
    dy: f64,
) {
    let (x, y) = match placed.get() {
        Some(origin) => clamp_column(overlay, column, origin),
        None => {
            let Some(bounds) = column.compute_bounds(overlay) else {
                return;
            };
            (
                f64::from(bounds.x()) - f64::from(column.margin_start()),
                f64::from(bounds.y()) - f64::from(column.margin_top()),
            )
        }
    };
    placed.set(Some(clamp_column(overlay, column, (x + dx, y + dy))));
    overlay.queue_allocate();
}

fn clamp_column(overlay: &gtk4::Overlay, column: &gtk4::Box, (x, y): (f64, f64)) -> (f64, f64) {
    let (_, natural) = column.preferred_size();
    let max_x = f64::from((overlay.width() - natural.width()).max(0));
    let max_y = f64::from((overlay.height() - natural.height()).max(0));
    (x.clamp(0.0, max_x), y.clamp(0.0, max_y))
}

fn remaining(until: Instant) -> u32 {
    until
        .saturating_duration_since(Instant::now())
        .as_secs_f64()
        .ceil() as u32
}

fn overlay_text_entry() -> (gtk4::ScrolledWindow, gtk4::TextView) {
    let (scroller, text) = text_entry();
    scroller.set_halign(gtk4::Align::Start);
    scroller.set_valign(gtk4::Align::Start);
    scroller.set_visible(false);
    scroller.add_css_class("pill-surface");
    text.buffer().connect_changed(glib::clone!(
        #[weak]
        text,
        #[weak]
        scroller,
        move |_| {
            let text = text.clone();
            let scroller = scroller.clone();
            glib::idle_add_local_once(move || {
                let max_height = scroller
                    .parent()
                    .map(|parent| parent.height() - scroller.margin_top() - 16)
                    .unwrap_or(600)
                    .max(40);
                scroller.set_max_content_height(max_height);
                resize_text_entry(&text, &scroller, max_height);
            });
        }
    ));
    (scroller, text)
}

fn toast_text(text: &str) -> String {
    match text {
        "Saved" => gettext("Saved"),
        "Copied" => gettext("Copied"),
        other => other.to_owned(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/gui/overlay.rs"]
pub(crate) mod tests;
