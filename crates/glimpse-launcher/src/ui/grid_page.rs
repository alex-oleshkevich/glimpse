use std::ops::Range;

use gtk4::{gio, glib, prelude::*, subclass::prelude::*};

use super::grid_cell::GridCell;
use crate::host::{PageKind, RowKey, View};

#[derive(PartialEq)]
pub struct Cell {
    key: RowKey,
    icon: Option<String>,
    glyph: String,
    name: String,
}

mod imp {
    use std::cell::RefCell;

    use glimpse_widgets::Placeholder;
    use gtk4::{CompositeTemplate, TemplateChild, gio, glib, subclass::prelude::*};

    use super::Cell;
    use crate::host::RowKey;

    #[derive(Default, CompositeTemplate)]
    #[template(resource = "/me/aresa/GlimpseShell/launcher/grid_page.ui")]
    pub struct GridPage {
        #[template_child]
        pub stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub scroller: TemplateChild<gtk4::ScrolledWindow>,
        #[template_child]
        pub grid: TemplateChild<gtk4::GridView>,
        #[template_child]
        pub placeholder: TemplateChild<Placeholder>,
        #[template_child]
        pub name: TemplateChild<gtk4::Label>,
        pub store: RefCell<Option<gio::ListStore>>,
        pub selection: RefCell<Option<gtk4::SingleSelection>>,
        pub cells: RefCell<Vec<Cell>>,
        pub columns: std::cell::Cell<usize>,
        pub activated: crate::ui::Callback<RowKey>,
        pub described: crate::ui::Callback<Option<gtk4::Widget>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridPage {
        const NAME: &'static str = "GridPage";
        type Type = super::GridPage;
        type ParentType = gtk4::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GridPage {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }

        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for GridPage {}
}

glib::wrapper! {
    pub struct GridPage(ObjectSubclass<imp::GridPage>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for GridPage {
    fn default() -> Self {
        Self::new()
    }
}

impl GridPage {
    pub fn new() -> Self {
        glib::Object::new()
    }

    fn setup(&self) {
        let imp = self.imp();
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk4::SingleSelection::new(Some(store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let factory = gtk4::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk4::ListItem>() {
                item.set_child(Some(&GridCell::new()));
            }
        });
        let page = self.downgrade();
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let (Some(page), Some(cell)) = (
                page.upgrade(),
                item.child()
                    .and_then(|child| child.downcast::<GridCell>().ok()),
            ) else {
                return;
            };
            let cells = page.imp().cells.borrow();
            let Some(shown) = usize::try_from(item.position())
                .ok()
                .and_then(|position| cells.get(position))
            else {
                return;
            };
            cell.set_face(shown.icon.as_deref(), &shown.glyph);
            cell.set_label(&shown.name);
            cell.set_position(item.position());
            drop(cells);
            page.describe();
        });
        let page = self.downgrade();
        factory.connect_unbind(move |_, item| {
            if let Some(cell) = item
                .downcast_ref::<gtk4::ListItem>()
                .and_then(|item| item.child())
                .and_downcast::<GridCell>()
            {
                cell.set_position(gtk4::INVALID_LIST_POSITION);
            }
            if let Some(page) = page.upgrade() {
                page.describe();
            }
        });
        imp.grid.set_factory(Some(&factory));
        imp.grid.set_model(Some(&selection));
        let page = self.downgrade();
        let click = gtk4::GestureClick::new();
        click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        click.connect_released(move |gesture, _, x, y| {
            if let Some(page) = page.upgrade()
                && page.activate_at(x, y)
            {
                gesture.set_state(gtk4::EventSequenceState::Claimed);
            }
        });
        imp.grid.add_controller(click);
        imp.store.replace(Some(store));
        imp.selection.replace(Some(selection));
    }

    pub fn connect_activated(&self, f: impl Fn(RowKey) + 'static) {
        if self.imp().activated.set(Box::new(f)).is_err() {
            tracing::warn!("the page already has an activation handler");
        }
    }

    pub fn connect_described(&self, f: impl Fn(Option<gtk4::Widget>) + 'static) {
        if self.imp().described.set(Box::new(f)).is_err() {
            tracing::warn!("the page already has a description handler");
        }
    }

    pub(super) fn activate_at(&self, x: f64, y: f64) -> bool {
        let imp = self.imp();
        let grid = imp.grid.upcast_ref::<gtk4::Widget>();
        let mut hit = grid.pick(x, y, gtk4::PickFlags::DEFAULT);
        while let Some(widget) = hit.as_ref()
            && widget.parent().as_ref() != Some(grid)
        {
            hit = widget.parent();
        }
        let key = hit
            .and_then(|item| item.first_child())
            .and_downcast::<GridCell>()
            .and_then(|cell| usize::try_from(cell.position()).ok())
            .and_then(|at| imp.cells.borrow().get(at).map(|cell| cell.key.clone()));
        let (Some(key), Some(callback)) = (key, imp.activated.get()) else {
            return false;
        };
        callback(key);
        true
    }

    fn describe(&self) {
        if let Some(callback) = self.imp().described.get() {
            callback(self.selected_widget());
        }
    }

    pub fn selected_widget(&self) -> Option<gtk4::Widget> {
        let imp = self.imp();
        let selected = imp.selection.borrow().as_ref()?.selected();
        let mut child = imp.grid.first_child();
        while let Some(item) = child {
            if let Some(cell) = item.first_child().and_downcast::<GridCell>()
                && cell.position() == selected
            {
                return Some(cell.upcast());
            }
            child = item.next_sibling();
        }
        None
    }

    pub fn grid(&self) -> gtk4::Widget {
        self.imp().grid.get().upcast()
    }

    pub fn show(&self, view: &View) {
        let imp = self.imp();
        let columns = match view.kind {
            PageKind::Grid { columns } => u32::from(columns.max(1)),
            PageKind::List => 1,
        };
        imp.columns.set(usize::try_from(columns).unwrap_or(1));
        imp.grid.set_min_columns(columns);
        imp.grid.set_max_columns(columns);
        let cells = cells(view);
        let selected = view
            .selected
            .as_ref()
            .and_then(|key| cells.iter().position(|cell| cell.key == *key));
        let name = selected
            .map(|at| cells[at].name.clone())
            .unwrap_or_default();
        let count = cells.len();
        let held = imp.cells.replace(cells);
        let changed = changed(&held, &imp.cells.borrow());
        let removed = held.len() + changed.len() - count;
        if let Some(store) = imp.store.borrow().as_ref()
            && removed + changed.len() > 0
        {
            let start = changed.start;
            let items: Vec<glib::BoxedAnyObject> = changed.map(glib::BoxedAnyObject::new).collect();
            store.splice(start as u32, removed as u32, &items);
        }
        if let Some(selection) = imp.selection.borrow().as_ref() {
            let position = selected
                .and_then(|at| u32::try_from(at).ok())
                .unwrap_or(gtk4::INVALID_LIST_POSITION);
            if selection.selected() != position {
                selection.set_selected(position);
                if position != gtk4::INVALID_LIST_POSITION {
                    imp.grid
                        .scroll_to(position, gtk4::ListScrollFlags::NONE, None);
                }
            }
        }
        if imp.name.text() != name {
            imp.name.set_text(&name);
        }
        super::show_empty(&imp.stack, &imp.placeholder, view.empty);
    }

    pub fn page_step(&self) -> usize {
        let imp = self.imp();
        let cell = imp
            .grid
            .first_child()
            .map_or(0, |child| child.height())
            .max(1);
        let rows = (imp.scroller.vadjustment().page_size() / f64::from(cell)).max(1.0);
        imp.columns.get() * rows as usize
    }
}

pub(super) fn cells(view: &View) -> Vec<Cell> {
    view.rows()
        .map(|(key, row)| Cell {
            key,
            icon: row.icon.clone(),
            glyph: row.title.clone(),
            name: row.subtitle.clone().unwrap_or_else(|| row.title.clone()),
        })
        .collect()
}

pub(super) fn changed(held: &[Cell], cells: &[Cell]) -> Range<usize> {
    if held.len() != cells.len() {
        return 0..cells.len();
    }
    let differs = |at: &usize| held[*at] != cells[*at];
    let start = (0..cells.len()).find(differs).unwrap_or(cells.len());
    let end = (start..cells.len())
        .rfind(differs)
        .map_or(start, |at| at + 1);
    start..end
}
