use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use glimpse_widgets::{ActionRow, Row, RowTone, Swatch, ToggleRow, rgba};
use gtk4::{gdk, gio, glib, prelude::*, subclass::prelude::*};

use super::answer_row::AnswerRow;
use crate::host::{Kind, PluginId, RowKey, RowSpec, SectionView, Tone, View};

const SELECTED: &str = "row--selected";
const TITLE_CHARS: i32 = 56;
const HEADER: &str = "section__header";
const AHEAD: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Row(RowKey, char),
    Loading(PluginId),
    Header(usize),
}

enum Line<'a> {
    Row(&'a RowSpec),
    Loading(&'a SectionView),
    Header(&'a str),
}

mod imp {
    use std::cell::{Cell, RefCell};

    use glimpse_widgets::Placeholder;
    use gtk4::{CompositeTemplate, TemplateChild, glib, subclass::prelude::*};

    use super::Item;
    use crate::host::{QueryId, RowKey};

    #[derive(Default, CompositeTemplate)]
    #[template(resource = "/me/aresa/GlimpseShell/launcher/list_page.ui")]
    pub struct ListPage {
        #[template_child]
        pub stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub scroller: TemplateChild<gtk4::ScrolledWindow>,
        #[template_child]
        pub list: TemplateChild<gtk4::Box>,
        #[template_child]
        pub placeholder: TemplateChild<Placeholder>,
        pub(super) held: RefCell<Vec<(Item, gtk4::Widget)>>,
        pub selected: RefCell<Option<gtk4::Widget>>,
        pub activated: crate::ui::Callback<RowKey>,
        pub more: Cell<bool>,
        pub place: Cell<Option<(QueryId, Option<usize>)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ListPage {
        const NAME: &'static str = "ListPage";
        type Type = super::ListPage;
        type ParentType = gtk4::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ListPage {
        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for ListPage {}
}

glib::wrapper! {
    pub struct ListPage(ObjectSubclass<imp::ListPage>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for ListPage {
    fn default() -> Self {
        Self::new()
    }
}

impl ListPage {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn connect_activated(&self, f: impl Fn(RowKey) + 'static) {
        if self.imp().activated.set(Box::new(f)).is_err() {
            tracing::warn!("the page already has an activation handler");
        }
    }

    pub fn connect_more(&self, f: impl Fn() + 'static) {
        let page = self.downgrade();
        let adjustment = self.imp().scroller.vadjustment();
        adjustment.connect_value_changed(move |_| {
            if let Some(page) = page.upgrade()
                && page.imp().more.get()
                && page.reached() + AHEAD / 2 > page.imp().held.borrow().len()
            {
                f();
            }
        });
    }

    fn reached(&self) -> usize {
        let adjustment = self.imp().scroller.vadjustment();
        let bottom = adjustment.value() + adjustment.page_size();
        let share = (bottom / adjustment.upper().max(1.0)).min(1.0);
        (share * self.imp().held.borrow().len() as f64).ceil() as usize
    }

    pub fn list(&self) -> gtk4::Widget {
        self.imp().list.get().upcast()
    }

    pub fn selected_widget(&self) -> Option<gtk4::Widget> {
        self.imp().selected.borrow().clone()
    }

    pub fn show(&self, view: &View) {
        let imp = self.imp();
        let mut lines = lines(view);
        let mut rows = lines
            .iter()
            .enumerate()
            .filter_map(|(at, (item, _))| match item {
                Item::Row(key, _) => Some((at, key)),
                _ => None,
            });
        let first = rows.clone().next().map(|(at, _)| at);
        let selected = rows
            .find(|(_, key)| view.selected.as_ref() == Some(key))
            .map(|(at, _)| at);
        let wanted = self.reached().max(selected.unwrap_or(0)) + AHEAD;
        imp.more.set(lines.len() > wanted);
        lines.truncate(wanted);
        let mut held = imp.held.take();
        glimpse_widgets::reconcile::by_key_instant(
            &*imp.list,
            &mut held,
            &lines,
            |(item, _)| item.clone(),
            |(item, line)| self.build(item, line),
            |widget, (_, line)| apply(widget, line),
        );
        let widget = selected.map(|at| held[at].1.clone());
        imp.held.replace(held);
        self.mark(widget);
        let place = Some((view.query, selected));
        if imp.place.replace(place) != place {
            if selected == first {
                imp.scroller.vadjustment().set_value(0.0);
            } else {
                self.reveal_after_layout();
            }
        }
        super::show_empty(&imp.stack, &imp.placeholder, view.empty);
    }

    pub fn page_step(&self) -> usize {
        let imp = self.imp();
        let adjustment = imp.scroller.vadjustment();
        let (top, bottom) = (
            adjustment.value(),
            adjustment.value() + adjustment.page_size(),
        );
        imp.held
            .borrow()
            .iter()
            .filter(|(item, _)| matches!(item, Item::Row(..)))
            .filter_map(|(_, widget)| widget.compute_bounds(&*imp.list))
            .filter(|bounds| {
                f64::from(bounds.y()) >= top - 0.5
                    && f64::from(bounds.y() + bounds.height()) <= bottom + 0.5
            })
            .count()
            .max(1)
    }

    fn mark(&self, widget: Option<gtk4::Widget>) {
        let previous = self.imp().selected.replace(widget.clone());
        if previous == widget {
            return;
        }
        if let Some(previous) = previous {
            previous.remove_css_class(SELECTED);
        }
        if let Some(widget) = widget {
            widget.add_css_class(SELECTED);
        }
    }

    fn reveal_after_layout(&self) {
        let Some(clock) = self.frame_clock() else {
            return;
        };
        let page = self.downgrade();
        let handler = Rc::new(Cell::new(None));
        let held = handler.clone();
        handler.set(Some(clock.connect_layout(move |clock| {
            if let Some(handler) = held.take() {
                clock.disconnect(handler);
            }
            if let Some(page) = page.upgrade() {
                page.reveal();
            }
        })));
        clock.request_phase(gdk::FrameClockPhase::LAYOUT);
    }

    fn reveal(&self) {
        let imp = self.imp();
        let adjustment = imp.scroller.vadjustment();
        let bounds = |widget: &gtk4::Widget| {
            widget
                .compute_bounds(&*imp.list)
                .filter(|bounds| bounds.height() > 0.0)
        };
        let Some(widget) = self.selected_widget() else {
            return;
        };
        let Some(row) = bounds(&widget) else {
            return;
        };
        let padding = bounds(imp.list.upcast_ref()).map_or(0.0, |list| -list.y());
        let header = widget
            .prev_sibling()
            .filter(|above| above.has_css_class(HEADER));
        let first = header.as_ref().and_then(bounds).unwrap_or(row);
        let (start, end) = (
            f64::from(padding + first.y()),
            f64::from(padding + row.y() + row.height()),
        );
        if start < adjustment.value() {
            adjustment.set_value(start);
        } else if end > adjustment.value() + adjustment.page_size() {
            adjustment.set_value(end - adjustment.page_size());
        }
    }

    fn build(&self, item: &Item, line: &Line) -> gtk4::Widget {
        let page = self.downgrade();
        let activate = move |key: RowKey| {
            if let Some(page) = page.upgrade()
                && let Some(callback) = page.imp().activated.get()
            {
                callback(key);
            }
        };
        let key = match item {
            Item::Row(key, _) => Some(key.clone()),
            _ => None,
        };
        let widget = match (line, key) {
            (Line::Header(_), _) => {
                let label = gtk4::Label::new(None);
                label.set_xalign(0.0);
                label.add_css_class(HEADER);
                label.add_css_class("section__title");
                label.upcast()
            }
            (Line::Loading(_), _) => {
                let row = Row::new();
                row.set_busy(true);
                row.add_css_class("launcher-loading");
                row.upcast()
            }
            (Line::Row(spec), Some(key)) => match &spec.kind {
                Kind::Toggle { .. } => {
                    let row = ToggleRow::new();
                    row.connect_toggled(move |_, _| activate(key.clone()));
                    row.upcast()
                }
                Kind::Answer { .. } => {
                    let row = AnswerRow::new();
                    let click = gtk4::GestureClick::new();
                    click.connect_released(move |_, _, _, _| activate(key.clone()));
                    row.add_controller(click);
                    row.upcast()
                }
                Kind::Menu | Kind::Status { .. } => {
                    let row = ActionRow::new();
                    show_start(row.upcast_ref(), spec);
                    row.connect_activated(move |_| activate(key.clone()));
                    if spec.pushes() {
                        let chevron = gtk4::Image::from_icon_name("go-next-symbolic");
                        chevron.set_accessible_role(gtk4::AccessibleRole::Presentation);
                        chevron.add_css_class("row__chevron");
                        row.upcast_ref::<Row>().set_end(&chevron);
                    }
                    row.upcast()
                }
            },
            (Line::Row(_), None) => gtk4::Label::new(None).upcast(),
        };
        widen_title(&widget);
        widget
    }
}

fn widen_title(widget: &gtk4::Widget) {
    if let Some(label) = widget.downcast_ref::<gtk4::Label>()
        && label.has_css_class("row__title")
    {
        label.set_max_width_chars(TITLE_CHARS);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        widen_title(&next);
        child = next.next_sibling();
    }
}

fn lines(view: &View) -> Vec<(Item, Line<'_>)> {
    let mut lines = Vec::new();
    let mut headers = 0;
    for section in &view.sections {
        if section.loading {
            lines.push((Item::Loading(section.plugin), Line::Loading(section)));
            continue;
        }
        if let Some(title) = &section.title {
            lines.push((Item::Header(headers), Line::Header(title)));
            headers += 1;
        }
        for row in &section.rows {
            let shape = match row.kind {
                Kind::Toggle { .. } => 't',
                Kind::Answer { .. } => 'n',
                _ if row.pushes() => 'p',
                _ if row.swatch.is_some() => 's',
                _ if row.running => 'r',
                _ => 'a',
            };
            let key = RowKey {
                plugin: section.plugin,
                key: row.key.clone(),
            };
            lines.push((Item::Row(key, shape), Line::Row(row)));
        }
    }
    lines
}

fn apply(widget: &gtk4::Widget, line: &Line) {
    match line {
        Line::Loading(section) => {
            if let Some(row) = widget.downcast_ref::<Row>() {
                row.set_title(section.title.as_deref());
            }
        }
        Line::Row(spec) => apply_row(widget, spec),
        Line::Header(title) => {
            if let Some(label) = widget.downcast_ref::<gtk4::Label>() {
                label.set_label(title);
            }
        }
    }
}

fn apply_row(widget: &gtk4::Widget, spec: &RowSpec) {
    if let Some(row) = widget.downcast_ref::<AnswerRow>() {
        if let Kind::Answer { value, .. } = &spec.kind {
            row.set_expression(&spec.title);
            row.set_value(value);
        }
        return;
    }
    let Some(row) = widget.downcast_ref::<Row>() else {
        return;
    };
    row.set_title(Some(spec.title.as_str()));
    match &spec.kind {
        Kind::Toggle { on, busy, reason } => {
            row.set_value(reason.as_deref());
            row.set_icon_name(spec.icon.as_deref());
            row.set_inactive(reason.is_some());
            if let Some(toggle) = widget.downcast_ref::<ToggleRow>() {
                let changed = toggle.active() != *on || row.busy();
                toggle.set_locked(*busy || reason.is_some());
                row.set_busy(*busy);
                toggle.set_active(*on);
                if changed && !busy && widget.is_mapped() {
                    let state = if *on { gettext("on") } else { gettext("off") };
                    widget.announce(
                        &format!("{} {state}", spec.title),
                        gtk4::AccessibleAnnouncementPriority::Medium,
                    );
                }
            }
        }
        Kind::Status { tone } => {
            let (tone, icon) = match tone {
                Tone::Error => (RowTone::Error, Some("dialog-error-symbolic")),
                Tone::Warning => (RowTone::Warning, Some("dialog-warning-symbolic")),
                Tone::Info => (RowTone::Normal, spec.icon.as_deref()),
            };
            row.set_tone(tone);
            row.set_icon_name(icon);
            row.set_value(spec.accessory.as_deref());
        }
        _ => {
            show_icon(row, spec.icon.as_deref());
            row.set_value(spec.accessory.as_deref());
        }
    }
}

fn show_start(row: &Row, spec: &RowSpec) {
    if let Some(color) = spec.swatch {
        let swatch = Swatch::default();
        swatch.set_valign(gtk4::Align::Center);
        swatch.set_color(Some(rgba(color)));
        row.set_start(&swatch);
    } else if spec.running {
        let icon = gtk4::Image::new();
        icon.set_accessible_role(gtk4::AccessibleRole::Presentation);
        icon.add_css_class("row__icon");
        if let Some(gicon) = spec
            .icon
            .as_deref()
            .and_then(|icon| gio::Icon::for_string(icon).ok())
        {
            icon.set_from_gicon(&gicon);
        }
        let dot = gtk4::Box::builder()
            .halign(gtk4::Align::End)
            .valign(gtk4::Align::End)
            .css_classes(["row__dot"])
            .build();
        let overlay = gtk4::Overlay::builder().child(&icon).build();
        overlay.add_overlay(&dot);
        row.set_start(&overlay);
    }
}

fn show_icon(row: &Row, icon: Option<&str>) {
    if icon.is_some_and(|name| !name.ends_with("-symbolic")) {
        row.add_css_class("row--app");
    } else {
        row.remove_css_class("row--app");
    }
    row.set_gicon(
        icon.and_then(|icon| gio::Icon::for_string(icon).ok())
            .as_ref(),
    );
}
