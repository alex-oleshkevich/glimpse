use gtk4::{AccessibleRole, glib, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use super::{PagerItem, Shape, Slot, step};

#[derive(Debug, Default)]
pub struct Pager {
    pub strip: gtk4::Box,
    sample: gtk4::Box,
    pub slots: RefCell<Vec<Slot>>,
    pub items: RefCell<Vec<PagerItem>>,
    pub shape: Cell<Shape>,
    pub pressed: glib::WeakRef<PagerItem>,
}

#[glib::object_subclass]
impl ObjectSubclass for Pager {
    const NAME: &'static str = "Pager";
    type Type = super::Pager;
    type ParentType = gtk4::Widget;

    fn class_init(klass: &mut Self::Class) {
        klass.set_accessible_role(AccessibleRole::Group);
    }
}

impl ObjectImpl for Pager {
    fn signals() -> &'static [glib::subclass::Signal] {
        static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
        SIGNALS.get_or_init(|| {
            vec![
                glib::subclass::Signal::builder("pressed").build(),
                glib::subclass::Signal::builder("stepped")
                    .param_types([bool::static_type(), bool::static_type()])
                    .build(),
            ]
        })
    }

    fn constructed(&self) {
        self.parent_constructed();
        let pager = self.obj();
        pager.add_css_class("pager");
        self.strip.set_parent(&*pager);
        self.strip.set_halign(gtk4::Align::Center);
        self.strip.set_valign(gtk4::Align::Center);
        self.sample.add_css_class("pager-sample");
        self.sample
            .set_accessible_role(AccessibleRole::Presentation);
        self.sample.set_parent(&*pager);
        self.sample.set_child_visible(false);
        pager.set_orientation(gtk4::Orientation::Horizontal);
        pager.set_visible(false);
        pager.apply_shape();

        let click = gtk4::GestureClick::new();
        click.set_button(gtk4::gdk::BUTTON_PRIMARY);
        click.connect_released(glib::clone!(
            #[weak]
            pager,
            move |_, _, x, y| {
                pager.imp().pressed.set(pager.item_at(x, y).as_ref());
                pager.emit_by_name::<()>("pressed", &[]);
            }
        ));
        pager.add_controller(click);

        let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
        scroll.connect_scroll(glib::clone!(
            #[weak]
            pager,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, dx, dy| {
                let Some((horizontal, forward)) = step(dx, dy) else {
                    return glib::Propagation::Proceed;
                };
                pager.emit_by_name::<()>("stepped", &[&horizontal, &forward]);
                glib::Propagation::Stop
            }
        ));
        pager.add_controller(scroll);
    }

    fn dispose(&self) {
        self.strip.unparent();
        self.sample.unparent();
    }
}

impl WidgetImpl for Pager {
    fn measure(&self, axis: gtk4::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
        if self.shape.get() == Shape::Labels || axis != self.strip.orientation() {
            return self.strip.measure(axis, for_size);
        }
        let dot = self.sample.measure(gtk4::Orientation::Vertical, -1).0;
        let wide = self.sample.measure(gtk4::Orientation::Horizontal, -1).0;
        let count = self.items.borrow().len() as i32;
        let size = dot * (count - 1) + wide.max(dot);
        (size, size, -1, -1)
    }

    fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
        self.strip.allocate(width, height, baseline, None);
    }
}
