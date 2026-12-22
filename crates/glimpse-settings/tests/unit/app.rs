use relm4::ComponentController;

use super::*;
use crate::cli::Compositor;
use crate::search::descend;

struct Harness {
    app: relm4::component::Controller<App>,
}

fn wait(milliseconds: u64) {
    let context = glib::MainContext::default();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(milliseconds);
    while std::time::Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

impl Harness {
    fn new() -> Self {
        Self::with_adapters(1)
    }

    fn with_adapters(adapters: u8) -> Self {
        gtk::init().expect("a display");
        adw::init().expect("libadwaita");
        gio::resources_register_include!("glimpse-settings.gresource").expect("resources");
        crate::ui::load_styles();
        let app = App::builder()
            .launch(Sample {
                compositor: Compositor::Hyprland,
                adapters,
            })
            .detach();
        app.widget().present();
        wait(200);
        Self { app }
    }

    fn send(&self, input: Input) {
        self.app.emit(input);
        wait(250);
    }

    fn dialog(&self) -> Option<adw::Dialog> {
        self.app.widget().visible_dialog()
    }

    fn find<T: IsA<gtk::Widget>>(&self, test: impl Fn(&T) -> bool) -> Option<T> {
        let app = self.app.model();
        let loaded = &app.pages[&app.current.expect("a page")];
        let mut roots: Vec<gtk::Widget> = vec![loaded.view.clone().upcast()];
        roots.extend(loaded.dialogs.iter().map(|dialog| dialog.clone().upcast()));
        let mut found = None;
        for root in roots {
            descend(&root, &mut |widget| {
                if found.is_none()
                    && let Some(widget) = widget.downcast_ref::<T>()
                    && test(widget)
                {
                    found = Some(widget.clone());
                }
                found.is_none()
            });
        }
        found
    }

    fn row<T: IsA<adw::PreferencesRow> + IsA<gtk::Widget>>(&self, title: &str) -> T {
        self.find(|row: &T| row.title() == title)
            .unwrap_or_else(|| panic!("no row {title}"))
    }

    fn button(&self, label: &str) -> gtk::Button {
        self.find(|button: &gtk::Button| button.label().is_some_and(|text| text == label))
            .unwrap_or_else(|| panic!("no button {label}"))
    }
}

#[test]
#[ignore = "needs a display"]
fn the_sidebar_opens_every_page() {
    let harness = Harness::new();
    let sidebar = harness.app.model().shell.sidebar.clone();
    assert!(sidebar.item(Page::About as u32).is_some());
    for page in Page::value_variants() {
        harness.send(Input::Picked(*page as u32));
        assert_eq!(harness.app.model().current, Some(*page));
        assert_eq!(sidebar.selected(), *page as u32);
    }
    let count = page_items(&sidebar).len();
    assert_eq!(count, Page::value_variants().len());
}

#[test]
#[ignore = "needs a display"]
fn search_opens_the_dialog_that_holds_a_setting() {
    let harness = Harness::new();
    harness.send(Input::Search(true));
    let at = {
        let app = harness.app.model();
        let (item, _) = app
            .targets
            .iter()
            .find(|(_, target)| target.title == "Color Temperature")
            .expect("the night light setting is indexed");
        (0..).find(|at| app.shell.sidebar.item(*at).as_ref() == Some(item))
    };
    harness.send(Input::Picked(at.expect("a sidebar position")));
    assert_eq!(harness.app.model().current, Some(Page::Displays));
    let shown = harness.dialog().and_then(|dialog| dialog.buildable_id());
    assert_eq!(shown.as_deref(), Some("night_light_dialog"));
    harness.send(Input::Search(false));
    assert!(harness.app.model().targets.is_empty());
}

#[test]
#[ignore = "needs a display"]
fn reset_restores_a_page_and_undo_brings_the_change_back() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Mouse, None));
    let row: adw::SwitchRow = harness.row("Natural Scrolling");
    row.set_active(true);
    let before = harness.app.model().pages[&Page::Mouse].defaults.current();
    harness.send(Input::Reset);
    assert!(!row.is_active());
    before.restore();
    assert!(row.is_active());
}

#[test]
#[ignore = "needs a display"]
fn reset_restores_lists_and_choice_buttons_and_undo_brings_them_back() {
    let harness = Harness::new();
    let lists_changed = |page: Page| {
        let app = harness.app.model();
        app.pages[&page].lists.as_ref().expect("lists").changed()
    };
    harness.send(Input::Open(Page::Keyboard, None));
    let polish: adw::ActionRow = harness.row("Polish");
    polish
        .activate_action("row.remove", None)
        .expect("the action");
    wait(250);
    assert!(lists_changed(Page::Keyboard));
    harness.send(Input::Reset);
    assert!(!lists_changed(Page::Keyboard));

    harness.send(Input::Open(Page::Power, None));
    let modes = || {
        let mut active = Vec::new();
        descend(
            harness.app.model().pages[&Page::Power].view.upcast_ref(),
            &mut |widget| {
                if let Some(button) = widget.downcast_ref::<gtk::CheckButton>() {
                    active.push(button.clone());
                }
                true
            },
        );
        active
    };
    let before: Vec<bool> = modes().iter().map(|mode| mode.is_active()).collect();
    let other = before.iter().position(|on| !on).expect("an inactive mode");
    modes()[other].set_active(true);
    let changed = harness.app.model().pages[&Page::Power].defaults.changed();
    let titles: Vec<String> = changed
        .split()
        .into_iter()
        .map(|(title, _)| title)
        .collect();
    assert_eq!(titles, ["Power Mode"]);
    harness.send(Input::Reset);
    let after: Vec<bool> = modes().iter().map(|mode| mode.is_active()).collect();
    assert_eq!(after, before);
}

#[test]
#[ignore = "needs a display"]
fn undoing_a_reset_brings_a_list_back() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Keyboard, None));
    harness
        .row::<adw::ActionRow>("Polish")
        .activate_action("row.remove", None)
        .expect("the action");
    wait(250);
    let current = {
        let app = harness.app.model();
        app.pages[&Page::Keyboard]
            .lists
            .as_ref()
            .expect("lists")
            .current()
    };
    harness.send(Input::Reset);
    harness.row::<adw::ActionRow>("Polish");
    current();
    wait(250);
    let gone = harness.find(|row: &adw::ActionRow| row.title() == "Polish");
    assert!(gone.is_none());
}

#[test]
#[ignore = "needs a display"]
fn looking_at_another_display_is_not_a_change_and_brightness_is_kept() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Displays, None));
    let open = |title: &str| {
        adw::prelude::ActionRowExt::activate(&harness.row::<adw::ActionRow>(title));
        wait(250);
    };
    open("2  Built-in Display");
    let changed = harness.app.model().pages[&Page::Displays]
        .defaults
        .changed();
    assert!(changed.is_empty());
    let brightness: adw::ActionRow = harness.row("Brightness");
    let mut scale = None;
    descend(brightness.upcast_ref(), &mut |widget| {
        if let Some(found) = widget.downcast_ref::<gtk::Scale>() {
            scale = Some(found.clone());
        }
        true
    });
    let scale = scale.expect("the brightness scale");
    scale.set_value(20.0);
    wait(250);
    assert!(!harness.button("Apply").get_visible());
    open("1  Desk Display");
    assert_eq!(scale.value(), 70.0);
    open("2  Built-in Display");
    assert_eq!(scale.value(), 20.0);
}

#[test]
#[ignore = "needs a display"]
fn search_reaches_a_setting_behind_a_tab() {
    let harness = Harness::new();
    harness.send(Input::Search(true));
    let at = {
        let app = harness.app.model();
        let (item, _) = app
            .targets
            .iter()
            .find(|(_, target)| target.title == "Tap to Click")
            .expect("the touchpad setting is indexed");
        (0..).find(|at| app.shell.sidebar.item(*at).as_ref() == Some(item))
    };
    harness.send(Input::Picked(at.expect("a sidebar position")));
    assert!(harness.row::<adw::SwitchRow>("Tap to Click").is_mapped());
}

#[test]
#[ignore = "needs a display"]
fn editing_a_wireguard_vpn_opens_its_values() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Network, None));
    harness
        .row::<adw::ActionRow>("Home")
        .activate_action("row.edit", None)
        .expect("the action");
    wait(400);
    let dialog = harness.dialog().expect("a dialog");
    assert_eq!(dialog.title(), "Edit VPN");
}

#[test]
#[ignore = "needs a display"]
fn moving_an_app_volume_unmutes_it() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Sound, Some("apps_dialog".into())));
    let row: adw::ActionRow = harness.row("Spotify");
    let (mut mute, mut scale) = (None, None);
    descend(row.upcast_ref(), &mut |widget| {
        if let Some(found) = widget.downcast_ref::<gtk::Scale>() {
            scale = Some(found.clone());
        } else if let Some(found) = widget.downcast_ref::<gtk::ToggleButton>()
            && found.has_css_class("flat")
            && mute.is_none()
        {
            mute = Some(found.clone());
        }
        true
    });
    let (mute, scale) = (mute.expect("mute"), scale.expect("volume"));
    assert!(mute.is_active() && scale.value() == 55.0);
    scale.set_value(30.0);
    wait(250);
    assert!(!mute.is_active() && scale.value() == 30.0);
}

#[test]
#[ignore = "needs a display"]
fn an_unanswered_display_change_is_reverted() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Displays, Some("detail".into())));
    let scale: adw::ComboRow = harness.row("Scale");
    assert_eq!(scale.selected(), 1);
    scale.set_selected(3);
    wait(250);
    let apply = harness.button("Apply");
    assert!(apply.get_visible());
    apply.emit_clicked();
    wait(21_500);
    assert_eq!(scale.selected(), 1);
    assert!(!apply.get_visible());
}

#[test]
#[ignore = "needs a display"]
fn the_last_display_cannot_be_turned_off() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Displays, Some("detail".into())));
    let first: adw::SwitchRow = harness.row("Use This Display");
    first.set_active(false);
    wait(250);
    let list: adw::ActionRow = harness.row("2  Built-in Display");
    adw::prelude::ActionRowExt::activate(&list);
    wait(250);
    assert!(first.is_active() && !first.is_sensitive());
}

#[test]
#[ignore = "needs a display"]
fn joining_a_network_drops_the_old_one_and_airplane_mode_hides_the_list() {
    let harness = Harness::new();
    let cedar: adw::ActionRow = harness.row("Cedar");
    adw::prelude::ActionRowExt::activate(&cedar);
    wait(1900);
    assert_eq!(cedar.subtitle().as_deref(), Some("Connected"));
    let birch: adw::ActionRow = harness.row("Birch");
    assert_eq!(birch.subtitle().as_deref(), Some("Saved"));
    let airplane: adw::SwitchRow = harness.row("Airplane Mode");
    airplane.set_active(true);
    wait(250);
    assert!(!cedar.is_mapped());
    airplane.set_active(false);
    wait(250);
    assert!(cedar.is_mapped());
}

#[test]
#[ignore = "needs a display"]
fn an_applet_moves_to_another_lane_from_its_menu() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Panel, None));
    let clock: adw::ActionRow = harness.row("Clock");
    let center = clock.ancestor(adw::PreferencesGroup::static_type());
    clock
        .activate_action("row.first", None)
        .expect("the action");
    wait(250);
    let clock: adw::ActionRow = harness.row("Clock");
    let left = clock.ancestor(adw::PreferencesGroup::static_type());
    assert_ne!(left, center);
}

#[test]
#[ignore = "needs a display"]
fn the_adapter_choice_shows_only_with_two_adapters() {
    let one = Harness::new();
    let two = Harness::with_adapters(2);
    for page in [Page::Wifi, Page::Bluetooth] {
        for (harness, shown) in [(&one, false), (&two, true)] {
            harness.send(Input::Open(page, None));
            assert_eq!(harness.row::<adw::ComboRow>("Adapter").is_mapped(), shown);
        }
    }
}

#[test]
#[ignore = "needs a display"]
fn a_network_opens_in_a_dialog_and_forgetting_it_closes_the_dialog() {
    let harness = Harness::new();
    let birch: adw::ActionRow = harness.row("Birch");
    adw::prelude::ActionRowExt::activate(&birch);
    wait(400);
    let dialog = harness.dialog().expect("a dialog");
    assert_eq!(dialog.title(), "Birch");
    let mut forget = None;
    descend(dialog.upcast_ref(), &mut |widget| {
        if let Some(row) = widget.downcast_ref::<adw::ButtonRow>()
            && row.title() == "Forget Network"
        {
            forget = Some(row.clone());
        }
        true
    });
    forget
        .expect("the button")
        .emit_by_name::<()>("activated", &[]);
    wait(600);
    assert!(harness.dialog().is_none());
}

#[test]
#[ignore = "needs a display"]
fn a_step_removed_inside_a_dialog_offers_undo_inside_that_dialog() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Power, Some("idle_dialog".into())));
    let step: adw::ActionRow = harness.row("Suspend");
    step.activate_action("row.remove", None)
        .expect("the action");
    wait(400);
    let undo = harness.button("Undo");
    assert!(undo.is_mapped());
    undo.emit_clicked();
    wait(400);
    assert!(harness.row::<adw::ActionRow>("Suspend").is_mapped());
}

#[test]
#[ignore = "needs a display"]
fn every_row_that_opens_a_dialog_opens_one() {
    let harness = Harness::new();
    let mut opened = 0;
    for page in Page::value_variants() {
        harness.send(Input::Open(*page, None));
        let view = harness.app.model().pages[page].view.clone();
        let mut rows = Vec::new();
        descend(view.upcast_ref(), &mut |widget| {
            if let Some(row) = widget.downcast_ref::<adw::ActionRow>()
                && row.action_name().is_some_and(|name| name == "dialog.open")
            {
                rows.push(row.clone());
            }
            true
        });
        for row in rows {
            row.emit_by_name::<()>("activate", &[]);
            wait(100);
            let dialog = harness
                .dialog()
                .unwrap_or_else(|| panic!("{}", row.title()));
            dialog.force_close();
            wait(100);
            opened += 1;
        }
    }
    assert!(opened > 20, "{opened}");
}
