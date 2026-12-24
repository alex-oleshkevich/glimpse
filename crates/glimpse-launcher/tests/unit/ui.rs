use gtk4::prelude::*;

use super::{ActionsMenu, AnswerRow, GridPage, ListPage};
use crate::host::{
    ActionSpec, Effect, Empty, Kind, PageKind, QueryId, RowKey, RowSpec, Scope, SectionView, View,
};

fn start() {
    gtk4::init().expect("display");
    crate::register_resources().expect("resources");
    crate::ensure_types();
}

fn view(kind: PageKind, rows: Vec<RowSpec>, selected: &str) -> View {
    View {
        scope: Scope::Root,
        query: QueryId(0),
        title: None,
        placeholder: None,
        text: String::new(),
        kind,
        sections: vec![SectionView {
            plugin: "test",
            title: Some("Quick settings".into()),
            rows,
            loading: false,
        }],
        selected: Some(RowKey {
            plugin: "test",
            key: selected.into(),
        }),
        busy: false,
        empty: Empty::None,
    }
}

fn toggle(key: &str, on: bool) -> RowSpec {
    RowSpec::new(
        key,
        Kind::Toggle {
            on,
            busy: false,
            reason: None,
        },
        key,
    )
}

fn settle(done: impl Fn() -> bool) {
    let context = gtk4::glib::MainContext::default();
    for _ in 0..200 {
        if done() {
            return;
        }
        if !context.iteration(false) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

fn children(widget: &gtk4::Widget) -> Vec<gtk4::Widget> {
    let mut found = Vec::new();
    let mut child = widget.first_child();
    while let Some(next) = child {
        child = next.next_sibling();
        found.push(next);
    }
    found
}

fn find(widget: &gtk4::Widget, class: &str) -> Option<gtk4::Widget> {
    if widget.has_css_class(class) {
        return Some(widget.clone());
    }
    children(widget).iter().find_map(|child| find(child, class))
}

#[test]
#[ignore = "needs a display"]
fn a_live_toggle_update_keeps_every_row_widget_and_the_selection() {
    start();
    let page = ListPage::new();
    let rows = vec![toggle("night", true), toggle("dark", true)];
    page.show(&view(PageKind::List, rows, "dark"));
    let before = children(&page.list());
    let selected = page.selected_widget().expect("selected");
    assert!(selected.has_css_class("row--selected"));
    page.show(&view(
        PageKind::List,
        vec![toggle("night", true), toggle("dark", false)],
        "dark",
    ));
    assert_eq!(children(&page.list()), before);
    assert_eq!(page.selected_widget(), Some(selected));
    assert_eq!(page.list().accessible_role(), gtk4::AccessibleRole::ListBox);
}

#[test]
#[ignore = "needs a display"]
fn the_list_scrolls_only_to_reveal_and_reopens_at_the_top() {
    start();
    let page = ListPage::new();
    let rows = || {
        (0..30)
            .map(|n| toggle(&format!("r{n}"), false))
            .collect::<Vec<_>>()
    };
    let scroller = page
        .list()
        .ancestor(gtk4::ScrolledWindow::static_type())
        .and_downcast::<gtk4::ScrolledWindow>()
        .expect("scroller");
    let value = || scroller.vadjustment().value();
    page.show(&view(PageKind::List, rows(), "r0"));
    let window = gtk4::Window::new();
    window.set_default_size(320, 240);
    window.set_child(Some(&page));
    window.present();
    settle(|| scroller.vadjustment().upper() > scroller.vadjustment().page_size());
    page.show(&view(PageKind::List, rows(), "r1"));
    assert_eq!(value(), 0.0);
    let layout = || {
        let clock = page.frame_clock().expect("frame clock");
        clock.emit_by_name::<()>("layout", &[]);
        clock.emit_by_name::<()>("layout", &[]);
    };
    page.show(&view(PageKind::List, rows(), "r29"));
    layout();
    let bottom = value();
    assert_eq!(
        bottom,
        scroller.vadjustment().upper() - scroller.vadjustment().page_size()
    );
    page.show(&view(PageKind::List, rows(), "r28"));
    layout();
    assert_eq!(value(), bottom);
    scroller.vadjustment().set_value(0.0);
    page.show(&view(PageKind::List, rows(), "r28"));
    assert_eq!(value(), 0.0);
    let mut moved = rows();
    let row = moved.remove(28);
    moved.push(row);
    page.show(&view(PageKind::List, moved, "r28"));
    layout();
    assert_eq!(value(), bottom);
    page.show(&view(PageKind::List, rows(), "r0"));
    scroller.vadjustment().set_value(bottom);
    let next = View {
        query: QueryId(1),
        ..view(PageKind::List, rows(), "r0")
    };
    page.show(&next);
    assert_eq!(value(), 0.0);
    let mut empty = view(PageKind::List, Vec::new(), "r0");
    empty.sections.clear();
    page.show(&empty);
    page.show(&view(PageKind::List, rows(), "r0"));
    assert_eq!(value(), 0.0);
}

#[test]
#[ignore = "needs a display"]
fn a_long_list_builds_the_rows_near_the_screen_and_asks_for_more() {
    start();
    let page = ListPage::new();
    let show = |page: &ListPage| {
        let rows = (0..300).map(|n| RowSpec::new(format!("r{n}"), Kind::Menu, "Row"));
        page.show(&view(PageKind::List, rows.collect(), "r0"));
    };
    let built = |page: &ListPage| {
        let mut count = 0;
        let mut row = page.list().first_child();
        while let Some(next) = row {
            count += 1;
            row = next.next_sibling();
        }
        count
    };
    show(&page);
    assert_eq!(built(&page), 17);
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = asked.clone();
    page.connect_more(move || seen.set(seen.get() + 1));
    let window = gtk4::Window::new();
    window.set_default_size(320, 240);
    window.set_child(Some(&page));
    window.present();
    let scroller = page
        .list()
        .ancestor(gtk4::ScrolledWindow::static_type())
        .and_downcast::<gtk4::ScrolledWindow>()
        .expect("scroller");
    let adjustment = scroller.vadjustment();
    settle(|| adjustment.upper() > adjustment.page_size());
    adjustment.set_value(adjustment.upper());
    assert_eq!(asked.get(), 1);
    show(&page);
    assert_eq!(built(&page), 33);
}

#[test]
#[ignore = "needs a display"]
fn a_long_marked_up_title_renders_literal_and_capped() {
    start();
    let title = format!("<b>{}</b>", "é".repeat(2000));
    let row = crate::host::admit(RowSpec::new("long", Kind::Menu, title)).expect("admitted");
    let page = ListPage::new();
    page.show(&view(PageKind::List, vec![row], "long"));
    let shown = page
        .selected_widget()
        .and_downcast::<glimpse_widgets::Row>()
        .and_then(|row| row.title())
        .expect("title");
    assert!(shown.starts_with("<b>éé"));
    assert_eq!(shown.chars().count(), 128);
}

#[test]
#[ignore = "needs a display"]
fn the_answer_row_writes_only_a_changed_value() {
    start();
    let row = AnswerRow::new();
    row.set_value("4");
    let label = row
        .first_child()
        .and_then(|column| column.first_child())
        .and_downcast::<gtk4::Label>()
        .expect("value label");
    let writes = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = writes.clone();
    label.connect_notify_local(Some("label"), move |_, _| counted.set(counted.get() + 1));
    row.set_value("4");
    assert_eq!(writes.get(), 0);
    row.set_value("5");
    assert_eq!(writes.get(), 1);
}

#[test]
#[ignore = "needs a display"]
fn the_actions_menu_keeps_its_selection_until_the_action_goes() {
    start();
    let menu = ActionsMenu::new();
    let action = |id: &str| ActionSpec::new(id, id, Effect::Run);
    menu.set_actions(&[action("open"), action("copy"), action("pin")]);
    assert_eq!(menu.selected().as_deref(), Some("open"));
    let list = menu
        .child()
        .expect("list")
        .downcast::<gtk4::ListBox>()
        .expect("listbox");
    list.select_row(list.row_at_index(2).as_ref());
    menu.set_actions(&[action("open"), action("pin")]);
    assert_eq!(menu.selected().as_deref(), Some("pin"));
    menu.set_actions(&[action("open")]);
    assert_eq!(menu.selected().as_deref(), Some("open"));
    let destructive = ActionSpec {
        destructive: true,
        ..action("open")
    };
    menu.set_actions(&[destructive]);
    let row = list.row_at_index(0).expect("row");
    assert!(row.has_css_class("launcher-actions__destructive"));
}

#[test]
#[ignore = "needs a display"]
fn the_grid_names_the_selected_cell() {
    start();
    let page = GridPage::new();
    let cell = |glyph: &str, name: &str| RowSpec {
        subtitle: Some(name.into()),
        ..RowSpec::new(name.replace(' ', "-"), Kind::Menu, glyph)
    };
    page.show(&view(
        PageKind::Grid { columns: 8 },
        vec![cell("🙂", "slightly smiling face"), cell("🔥", "fire")],
        "fire",
    ));
    let name = children(page.upcast_ref())
        .into_iter()
        .find_map(|child| child.downcast::<gtk4::Label>().ok())
        .expect("name label");
    assert_eq!(name.text(), "fire");
    let grid = page.grid().downcast::<gtk4::GridView>().expect("grid view");
    let selection = grid
        .model()
        .and_downcast::<gtk4::SingleSelection>()
        .expect("selection");
    assert_eq!(selection.selected(), 1);
    let described = std::rc::Rc::new(std::cell::RefCell::new(None));
    let seen = described.clone();
    page.connect_described(move |cell| *seen.borrow_mut() = cell);
    let window = gtk4::Window::new();
    window.set_child(Some(&page));
    window.present();
    settle(|| page.selected_widget().is_some());
    assert_eq!(*described.borrow(), page.selected_widget());
    let cell = page
        .selected_widget()
        .and_downcast::<super::GridCell>()
        .expect("the selected cell is realized");
    assert_eq!(cell.position(), 1);
    let clicked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = clicked.clone();
    page.connect_activated(move |key| seen.borrow_mut().push(key.key));
    settle(|| cell.width() > 0);
    let center = cell.compute_bounds(&page.grid()).expect("bounds").center();
    assert!(page.activate_at(center.x().into(), center.y().into()));
    assert_eq!(*clicked.borrow(), ["fire"]);
    assert!(!grid.grab_focus() && !cell.parent().expect("item").grab_focus());
}

#[test]
fn a_grid_replaces_only_the_cells_that_changed() {
    let cells = |titles: &[&str]| -> Vec<super::grid_page::Cell> {
        let rows = titles.iter().enumerate();
        let rows = rows.map(|(at, title)| RowSpec::new(at.to_string(), Kind::Menu, *title));
        super::grid_page::cells(&view(PageKind::Grid { columns: 8 }, rows.collect(), "0"))
    };
    let held = cells(&["a", "b", "c", "d"]);
    let changed = |titles: &[&str]| super::grid_page::changed(&held, &cells(titles));
    assert_eq!(changed(&["a", "b", "c", "d"]), 4..4);
    assert_eq!(changed(&["a", "x", "c", "d"]), 1..2);
    assert_eq!(changed(&["a", "x", "c", "y"]), 1..4);
    assert_eq!(changed(&["a", "b"]), 0..2);
}

#[test]
#[ignore = "needs a display"]
fn a_grid_shows_icons_and_keeps_its_width_under_a_long_title() {
    start();
    let page = GridPage::new();
    let icon = RowSpec {
        icon: Some("edit-copy-symbolic".into()),
        ..RowSpec::new("icon", Kind::Menu, "Copy")
    };
    let long = RowSpec::new(
        "long",
        Kind::Menu,
        "A title much longer than one cell is wide",
    );
    page.show(&view(
        PageKind::Grid { columns: 8 },
        vec![icon, long],
        "icon",
    ));
    let window = gtk4::Window::new();
    window.set_default_size(480, 300);
    window.set_child(Some(&page));
    window.present();
    settle(|| page.selected_widget().is_some_and(|cell| cell.width() > 0));
    let cell = page.selected_widget().expect("the icon cell");
    let image = cell
        .first_child()
        .and_downcast::<gtk4::Image>()
        .expect("image");
    assert_eq!(image.icon_name().as_deref(), Some("edit-copy-symbolic"));
    assert!(image.is_visible() && !cell.last_child().expect("glyph").is_visible());
    assert!(page.width() <= 480, "{}", page.width());
    let long = page.grid().last_child().and_then(|item| item.first_child());
    let long = long.expect("the long cell");
    let glyph = long.last_child().and_downcast::<gtk4::Label>();
    let glyph = glyph.expect("glyph");
    assert!(glyph.is_visible() && glyph.layout().is_ellipsized());
    assert_eq!(long.width(), cell.width());
    let cell = cell.downcast::<super::GridCell>().expect("a cell");
    cell.set_face(None, "Copy");
    assert!(!image.is_visible() && cell.last_child().expect("glyph").is_visible());
}

#[test]
#[ignore = "needs a display"]
fn a_row_value_leaves_the_title_whole() {
    start();
    let title = "A title that is well past twenty four";
    let row = RowSpec {
        accessory: Some("Restart".into()),
        ..RowSpec::new("long", Kind::Menu, title)
    };
    let page = ListPage::new();
    page.show(&view(PageKind::List, vec![row], "long"));
    let window = gtk4::Window::new();
    window.set_default_size(700, 240);
    window.set_child(Some(&page));
    window.present();
    let row = page.selected_widget().expect("row");
    settle(|| row.width() > 0);
    let label = find(&row, "row__title")
        .and_downcast::<gtk4::Label>()
        .expect("title");
    assert!(!label.layout().is_ellipsized());
}
