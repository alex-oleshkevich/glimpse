use relm4::ComponentController;

use std::path::PathBuf;

use super::*;
use crate::cli::Compositor;
use crate::search::descend;
use crate::widgets::DialogRow;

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
        Self::start(Sample {
            on: true,
            compositor: Compositor::Niri,
        })
    }

    fn start(sample: Sample) -> Self {
        Self::launch(sample, |_| {})
    }

    fn launch(sample: Sample, prepare: impl Fn(&relm4::component::Controller<App>)) -> Self {
        gtk::init().expect("a display");
        adw::init().expect("libadwaita");
        gio::resources_register_include!("glimpse-settings.gresource").expect("resources");
        crate::ui::load_styles();
        let app = App::builder().launch(sample).detach();
        prepare(&app);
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
        roots.extend(loaded.dialogs.iter().filter_map(|dialog| dialog.child()));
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

    fn answer(&self, row: &str, about: &str, response: &str) {
        let row: adw::ButtonRow = self.row(row);
        row.emit_by_name::<()>("activated", &[]);
        wait(400);
        let question = self.dialog().and_downcast::<adw::AlertDialog>();
        let question = question.expect("a question");
        assert!(question.body().contains(about), "{}", question.body());
        let mut button = None;
        descend(question.upcast_ref(), &mut |widget| {
            let found = widget.downcast_ref::<gtk::Button>();
            let found = found.filter(|button| button.label().is_some_and(|text| text == response));
            button = found.cloned().or(button.take());
            true
        });
        button.expect(response).emit_clicked();
        wait(400);
    }

    fn undo(&self) {
        let mut undo = None;
        descend(self.app.widget().upcast_ref(), &mut |widget| {
            if let Some(button) = widget.downcast_ref::<gtk::Button>()
                && button.label().is_some_and(|label| label == "Undo")
            {
                undo = Some(button.clone());
            }
            true
        });
        undo.expect("a way back").emit_clicked();
        wait(250);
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
fn a_narrow_window_opened_on_a_page_goes_idle() {
    let sample = Sample {
        on: true,
        compositor: Compositor::Hyprland,
    };
    let harness = Harness::launch(sample, |app| {
        app.widget().set_default_size(500, 700);
        app.emit(Input::Open(Page::About, None));
    });
    wait(1500);
    let shell = harness.app.model().shell.clone();
    assert!(shell.split.is_collapsed() && shell.split.shows_content());
    let context = glib::MainContext::default();
    let busy = (0..200)
        .filter(|_| {
            std::thread::sleep(std::time::Duration::from_millis(1));
            context.iteration(false)
        })
        .count();
    assert!(busy < 100, "{busy} of 200 rounds had work");
    assert_eq!(shell.sidebar.selected(), gtk::INVALID_LIST_POSITION);
    harness.app.widget().set_default_size(980, 720);
    wait(500);
    assert!(!shell.split.is_collapsed());
    assert_eq!(shell.sidebar.selected(), Page::About as u32);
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
    harness.send(Input::Reset);
    assert!(!row.is_active());
    harness.undo();
    assert!(row.is_active());
}

#[test]
#[ignore = "needs a display"]
fn layouts_are_removed_reset_and_brought_back() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Keyboard, None));
    let polish = || harness.find(|row: &adw::ActionRow| row.title() == "Polish");
    let row = polish().expect("the sample layout");
    row.activate_action("row.remove", None).expect("the action");
    wait(250);
    assert!(polish().is_none());
    let only: adw::ActionRow = harness.row("English (US)");
    only.activate_action("row.remove", None)
        .expect("the action");
    wait(250);
    assert!(only.is_mapped());
    harness.send(Input::Reset);
    assert!(polish().is_some());
}

#[test]
#[ignore = "needs a display"]
fn an_option_outside_the_list_is_shown_and_kept() {
    let harness = Harness::new();
    let options = |options: &str| {
        let value = glimpse_compositors::model::Setting::Text(options.to_owned());
        let compositor = harness.app.model().compositor.clone();
        compositor.set("keyboard.options", Some(value));
        wait(100);
    };
    harness.send(Input::Open(Page::Keyboard, None));
    options("grp:alt_space_toggle,ctrl:nocaps,foo:bar");
    let switching: adw::ComboRow = harness.row("Switch Layouts With");
    let shown = switching
        .selected_item()
        .and_downcast::<gtk::StringObject>();
    assert_eq!(shown.expect("a choice").string(), "Alt+Space");
    let caps: adw::ComboRow = harness.row("Caps Lock Key");
    assert_eq!(caps.selected(), 2);
    caps.set_selected(1);
    wait(100);
    let compositor = harness.app.model().compositor.clone();
    assert_eq!(
        compositor.text("keyboard.options"),
        "grp:alt_space_toggle,foo:bar,caps:escape"
    );
}

#[test]
#[ignore = "needs a display"]
fn a_page_without_its_compositor_says_so() {
    let harness = Harness::start(Sample {
        on: true,
        compositor: Compositor::Hyprland,
    });
    let banner = || {
        harness
            .find(|banner: &adw::Banner| banner.is_revealed())
            .map(|banner| banner.title().to_string())
    };
    for page in [Page::Mouse, Page::Keyboard] {
        harness.send(Input::Open(page, None));
        assert_eq!(banner().as_deref(), Some("Not available on Hyprland yet"));
    }
    assert!(!harness.row::<adw::ActionRow>("Delay").is_sensitive());
    assert!(
        harness
            .row::<adw::ComboRow>("Remember Layout Per")
            .is_sensitive()
    );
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
    assert!(!harness.button("Apply").get_visible());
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
fn another_wifi_adapter_shows_its_own_networks() {
    let harness = Harness::new();
    let adapter: adw::ComboRow = harness.row("Adapter");
    assert!(adapter.is_mapped());
    adapter.set_selected(1);
    wait(250);
    let maple: adw::ActionRow = harness.row("Maple");
    assert!(maple.is_mapped());
    adapter.set_selected(0);
    wait(250);
    let campus: adw::ActionRow = harness.row("Campus");
    assert!(campus.is_mapped() && !campus.is_sensitive());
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
    for response in ["Cancel", "Forget"] {
        harness.answer("Forget Network", "“Birch”", response);
        wait(300);
        assert_eq!(harness.dialog().is_some(), response == "Cancel");
    }
    let birch: adw::ActionRow = harness.row("Birch");
    assert_eq!(birch.subtitle().as_deref(), Some(""));
}

#[test]
#[ignore = "needs a display"]
fn picking_an_adapter_shows_its_own_name_and_devices() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Bluetooth, None));
    for (at, name, device) in [(1, "USB Dongle", "Gamepad"), (0, "Built-in", "Mouse")] {
        let adapter: adw::ComboRow = harness.row("Adapter");
        adapter.set_selected(at);
        wait(100);
        assert_eq!(adapter.selected(), at);
        assert_eq!(harness.row::<adw::EntryRow>("Bluetooth Name").text(), name);
        assert!(harness.row::<adw::ActionRow>(device).is_mapped());
    }
}

#[test]
#[ignore = "needs a display"]
fn a_nearby_device_is_paired_and_forgetting_it_asks_first() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Bluetooth, None));
    let phone = || harness.row::<adw::ActionRow>("Phone");
    adw::prelude::ActionRowExt::activate(&phone());
    wait(250);
    assert_eq!(phone().subtitle().as_deref(), Some(""));
    assert!(harness.dialog().is_none());
    wait(1800);
    assert_eq!(phone().subtitle().as_deref(), Some("Connected"));

    adw::prelude::ActionRowExt::activate(&phone());
    wait(400);
    assert_eq!(harness.dialog().expect("a dialog").title(), "Phone");
    for response in ["Cancel", "Forget"] {
        harness.answer("Forget Device", "“Phone”", response);
        assert!(harness.dialog().is_some());
    }
    assert!(
        !harness
            .row::<adw::ButtonRow>("Forget Device")
            .is_sensitive()
    );
    wait(2200);
    assert!(harness.dialog().is_none());
    assert!(
        harness
            .find(|row: &adw::ActionRow| row.title() == "Phone")
            .is_none()
    );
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

struct Live {
    harness: Harness,
    file: PathBuf,
    dir: tempfile::TempDir,
}

const CONFIG: &str = "# mine\n[appearance]\nblur = false # glass\n\n[osd]\nduration = 2000\n";

fn live(user: &str, system: &str) -> Live {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (own, below) = (dir.path().join("own"), dir.path().join("home/glimpse"));
    for (root, text) in [(&own, user), (&below, system)] {
        std::fs::create_dir_all(root).expect("creates");
        std::fs::write(root.join("config.toml"), text).expect("writes");
    }
    let nothing = dir.path().join("nothing");
    let nowhere = format!("unix:path={}", nothing.display());
    for (name, value) in [
        ("XDG_CONFIG_HOME", dir.path().join("home").as_os_str()),
        ("XDG_CONFIG_DIRS", nothing.as_os_str()),
        ("PULSE_SERVER", nothing.as_os_str()),
        ("DBUS_SESSION_BUS_ADDRESS", nowhere.as_ref()),
        ("DBUS_SYSTEM_BUS_ADDRESS", nowhere.as_ref()),
        ("GSETTINGS_BACKEND", "memory".as_ref()),
    ] {
        unsafe { std::env::set_var(name, value) };
    }
    glimpse_config::init(Some(own.clone()));
    let harness = Harness::start(Sample {
        on: false,
        compositor: Compositor::Niri,
    });
    wait(500);
    let answered = || harness.app.model().compositor.notice().is_some();
    (0..100).take_while(|_| !answered()).for_each(|_| wait(100));
    Live {
        harness,
        file: own.join("config.toml"),
        dir,
    }
}

impl Live {
    fn text(&self) -> String {
        std::fs::read_to_string(&self.file).expect("reads")
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn banner(&self) -> adw::Banner {
        self.harness.find(|_: &adw::Banner| true).expect("a banner")
    }
}

#[test]
#[ignore = "needs a display"]
fn a_change_is_saved_and_the_rest_of_the_file_is_kept() {
    let live = live(CONFIG, "");
    let blur: adw::SwitchRow = live.harness.row("Blur Behind Panels");
    assert!(!blur.is_active());
    blur.set_active(true);
    wait(1000);
    assert_eq!(live.text(), CONFIG.replace("blur = false", "blur = true"));
    assert!(blur.is_active());
}

#[test]
#[ignore = "needs a display"]
fn a_hand_edit_moves_the_row_and_writes_nothing() {
    let live = live(CONFIG, "");
    let blur: adw::SwitchRow = live.harness.row("Blur Behind Panels");
    let edited = CONFIG.replace("blur = false", "blur = true");
    std::fs::write(&live.file, &edited).expect("writes");
    let written = std::fs::metadata(&live.file).expect("metadata").modified();
    wait(1500);
    assert!(blur.is_active());
    assert_eq!(live.text(), edited);
    let after = std::fs::metadata(&live.file).expect("metadata").modified();
    assert_eq!(after.expect("a time"), written.expect("a time"));
}

#[test]
#[ignore = "needs a display"]
fn dragging_writes_the_last_value_once() {
    use std::os::unix::fs::MetadataExt;
    let live = live(CONFIG, "");
    live.harness.send(Input::Open(Page::Lock, None));
    let row: adw::ActionRow = live.harness.row("Blur");
    let mut scale = None;
    descend(row.upcast_ref(), &mut |widget| {
        scale = scale
            .take()
            .or(widget.downcast_ref::<gtk::Scale>().cloned());
        true
    });
    let scale = scale.expect("a scale");
    let inode = || std::fs::metadata(&live.file).expect("metadata").ino();
    let mut seen = vec![inode()];
    for step in 1..=50 {
        scale.set_value(step.into());
        wait(10);
    }
    for _ in 0..150 {
        wait(10);
        if seen.last() != Some(&inode()) {
            seen.push(inode());
        }
    }
    assert_eq!(seen.len(), 2, "one replacement of the file");
    assert!(live.text().contains("blur-radius = 50"), "{}", live.text());
    assert_eq!(scale.value(), 50.0);
}

#[test]
#[ignore = "needs a display"]
fn closing_the_window_saves_the_last_change() {
    let live = live(CONFIG, "");
    live.harness
        .row::<adw::SwitchRow>("Blur Behind Panels")
        .set_active(true);
    live.harness.app.widget().close();
    assert!(live.text().contains("blur = true"));
}

#[test]
#[ignore = "needs a display"]
fn a_file_name_glimpse_rejects_is_marked_and_not_saved() {
    let live = live(CONFIG, "");
    live.harness.send(Input::Open(
        Page::Services,
        Some("screenshots_dialog".into()),
    ));
    let name: adw::EntryRow = live.harness.row("File Name");
    name.set_text("no-extension");
    name.emit_by_name::<()>("apply", &[]);
    wait(900);
    assert!(name.has_css_class("error"));
    assert_eq!(name.text(), "no-extension");
    assert_eq!(live.text(), CONFIG);
    name.set_text("%Y.png");
    name.emit_by_name::<()>("apply", &[]);
    wait(900);
    assert!(!name.has_css_class("error"));
    assert!(live.text().contains("filename = \"%Y.png\""));
}

#[test]
#[ignore = "needs a display"]
fn a_broken_file_locks_the_rows_until_it_is_fixed() {
    let live = live(CONFIG, "");
    let blur: adw::SwitchRow = live.harness.row("Blur Behind Panels");
    for broken in ["[appearance\n", "[appearance]\nblurr = true\n"] {
        std::fs::write(&live.file, broken).expect("writes");
        wait(1200);
        assert!(live.banner().is_revealed(), "{broken}");
        assert!(!blur.is_sensitive());
        assert_eq!(live.text(), broken);
        std::fs::write(&live.file, CONFIG).expect("writes");
        wait(1200);
        assert!(!live.banner().is_revealed());
        assert!(blur.is_sensitive());
    }
}

#[test]
#[ignore = "needs a display"]
fn a_file_broken_at_startup_recovers_without_a_restart() {
    let live = live("[appearance\n", "");
    let blur: adw::SwitchRow = live.harness.row("Blur Behind Panels");
    assert!(live.banner().is_revealed() && !blur.is_sensitive());
    let fixed = CONFIG.replace("blur = false", "blur = true");
    std::fs::write(&live.file, fixed).expect("writes");
    wait(1200);
    assert!(!live.banner().is_revealed() && blur.is_sensitive() && blur.is_active());
}

#[test]
#[ignore = "needs a display"]
fn a_refused_write_returns_the_row_and_says_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let live = live(CONFIG, "");
    let blur: adw::SwitchRow = live.harness.row("Blur Behind Panels");
    let mode = std::fs::Permissions::from_mode(0o444);
    std::fs::set_permissions(&live.file, mode).expect("a mode");
    blur.set_active(true);
    wait(1200);
    assert_eq!(live.text(), CONFIG);
    assert!(!blur.is_active() && !blur.is_sensitive());
    assert_eq!(live.banner().title(), "Your configuration is read-only");
}

#[test]
#[ignore = "needs a display"]
fn reset_uncovers_the_value_below_and_undo_restores_the_file() {
    let below = "[appearance]\ntheme-variant = \"etc\"\n";
    let own = "[appearance]\ntheme-variant = \"own\" # mine\n\n[osd]\nduration = 2000\n";
    let live = live(own, below);
    let variant: adw::EntryRow = live.harness.row("Variant");
    assert_eq!(variant.text(), "own");
    let undo = live
        .harness
        .app
        .model()
        .store
        .reset(&[&["appearance", "theme-variant"]]);
    wait(1200);
    assert_eq!(live.text(), "[osd]\nduration = 2000\n");
    assert_eq!(variant.text(), "etc");
    undo();
    wait(1200);
    assert!(live.text().contains("theme-variant = \"own\" # mine"));
    assert_eq!(variant.text(), "own");
}

#[test]
#[ignore = "needs a display"]
fn the_page_reset_leaves_other_pages_alone() {
    let live = live(CONFIG, "");
    live.harness.send(Input::Reset);
    wait(1000);
    assert!(!live.text().contains("blur"), "{}", live.text());
    assert!(live.text().contains("duration = 2000"));
}

#[test]
#[ignore = "needs a display"]
fn resetting_a_location_leaves_a_file_that_loads() {
    let place = "[geolocation]\nprovider = \"manual\"\nlatitude = 1.5\nlongitude = 2.5\n";
    let live = live(place, "");
    live.harness
        .send(Input::Open(Page::Services, Some("weather_dialog".into())));
    let automatic: adw::SwitchRow = live.harness.row("Find Location Automatically");
    assert!(!automatic.is_active());
    live.harness.send(Input::Reset);
    wait(1000);
    assert_eq!(live.text(), "");
    assert!(automatic.is_active());
    assert!(glimpse_config::load(glimpse_config::Documents::Config).is_ok());
}

#[test]
#[ignore = "needs a display"]
fn refusing_to_give_a_location_turns_the_switch_back_on() {
    let live = live(CONFIG, "");
    live.harness
        .send(Input::Open(Page::Services, Some("weather_dialog".into())));
    let automatic: adw::SwitchRow = live.harness.row("Find Location Automatically");
    automatic.set_active(false);
    wait(400);
    let dialog = live.harness.dialog().expect("a dialog");
    assert_eq!(dialog.title(), "Your Location");
    dialog.force_close();
    wait(600);
    assert!(automatic.is_active());
    assert_eq!(live.text(), CONFIG);
}

#[test]
#[ignore = "needs a display"]
fn only_finished_pages_are_listed_and_searched() {
    let live = live(CONFIG, "");
    let ready = [
        Page::Wifi,
        Page::Bluetooth,
        Page::Displays,
        Page::Sound,
        Page::Power,
        Page::Appearance,
        Page::Wallpaper,
        Page::Lock,
        Page::Notifications,
        Page::Services,
        Page::Keyboard,
        Page::Mouse,
        Page::Shortcuts,
        Page::Apps,
        Page::Datetime,
        Page::About,
    ];
    let listed = || -> Vec<Page> {
        let titles = live.harness.app.model().titles();
        titles.into_iter().map(|(page, _)| page).collect()
    };
    let radios = |wifi| {
        Input::Radios(Radios {
            wifi,
            ..rfkill::UNKNOWN
        })
    };
    let opened = |page| {
        live.harness.send(Input::Open(page, None));
        live.harness.app.model().current
    };
    live.harness.send(radios(false));
    assert_eq!(listed(), ready[1..]);
    assert_eq!(live.harness.app.model().current, Some(Page::Appearance));
    for page in [Page::Wifi, Page::Network] {
        assert_eq!(opened(page), Some(Page::Appearance));
    }
    live.harness.send(radios(true));
    assert_eq!(listed(), ready);
    assert_eq!(opened(Page::Wifi), Some(Page::Wifi));
    live.harness.send(radios(false));
    assert_eq!(live.harness.app.model().current, Some(Page::Appearance));
    live.harness.send(radios(true));
    for page in ready {
        let at = live.harness.app.model().item(page).expect("listed").index();
        live.harness.send(Input::Picked(at));
        assert_eq!(live.harness.app.model().current, Some(page));
        assert_eq!(live.harness.app.model().shell.sidebar.selected(), at);
    }
    live.harness.send(Input::Search(true));
    let app = live.harness.app.model();
    assert!(!app.targets.is_empty());
    assert!(
        app.targets
            .iter()
            .all(|(_, target)| ready.contains(&target.page))
    );
}

#[test]
#[ignore = "needs a display"]
fn every_number_is_accepted_at_both_ends_of_its_range() {
    let harness = Harness::new();
    let mut tried = 0;
    for page in Page::value_variants().iter().filter(|page| page.ready()) {
        harness.send(Input::Open(*page, None));
        let mut adjustments = Vec::new();
        {
            let app = harness.app.model();
            let loaded = &app.pages[page];
            let mut roots: Vec<gtk::Widget> = vec![loaded.view.clone().upcast()];
            roots.extend(loaded.dialogs.iter().filter_map(|dialog| dialog.child()));
            for root in roots {
                descend(&root, &mut |widget| {
                    if let Some(row) = widget.downcast_ref::<adw::SpinRow>() {
                        adjustments.push((row.title().to_string(), row.adjustment()));
                    } else if let Some(scale) = widget.downcast_ref::<gtk::Scale>() {
                        adjustments.push(("scale".into(), scale.adjustment()));
                    }
                    true
                });
            }
        }
        for (title, adjustment) in adjustments {
            for wanted in [adjustment.lower(), adjustment.upper()] {
                adjustment.set_value(wanted);
                harness.app.model().store.show();
                assert_eq!(adjustment.value(), wanted, "{page:?} {title}");
                tried += 1;
            }
        }
    }
    assert!(tried >= 30, "{tried}");
}

#[test]
#[ignore = "needs a display"]
fn ignored_players_are_tidied_and_still_follow_the_file() {
    let live = live(CONFIG, "");
    live.harness
        .send(Input::Open(Page::Services, Some("media_dialog".into())));
    let players: adw::EntryRow = live.harness.row("Ignored Players, Separated by Commas");
    players.set_text("spotify,,vlc ");
    players.emit_by_name::<()>("apply", &[]);
    wait(1000);
    assert_eq!(players.text(), "spotify, vlc");
    assert!(live.text().contains("ignore = [\"spotify\", \"vlc\"]"));
    live.harness.send(Input::Reset);
    wait(1000);
    assert_eq!(players.text(), "");
}

#[test]
#[ignore = "needs a display"]
fn an_interval_that_is_not_whole_minutes_is_shown_and_left_alone() {
    let place = "[weather]\npoll-interval = 700\n";
    let live = live(place, "");
    live.harness
        .send(Input::Open(Page::Services, Some("weather_dialog".into())));
    let every: adw::SpinRow = live.harness.row("Update Every");
    assert_eq!(every.text().replace(',', "."), "11.67");
    every.update();
    wait(1000);
    assert_eq!(live.text(), place);
    every.set_value(20.0);
    wait(1000);
    assert!(live.text().contains("poll-interval = 1200"));
}

#[test]
#[ignore = "needs a display"]
fn reset_on_a_broken_file_does_not_claim_to_have_worked() {
    let live = live("[appearance\n", "");
    live.harness.send(Input::Reset);
    let mut texts = Vec::new();
    descend(live.harness.app.widget().upcast_ref(), &mut |widget| {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            texts.push(label.text().to_string());
        }
        true
    });
    assert!(
        texts.iter().any(|text| text.contains("can’t be changed")),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|text| text == "Page reset"));
}

#[test]
#[ignore = "needs a display"]
fn a_failed_service_shows_on_about_and_is_restarted_in_the_dialog() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::About, Some("services_dialog".into())));
    wait(400);
    let failed = || harness.find(|label: &gtk::Label| label.label() == "1 failed");
    assert!(failed().is_some());
    let weather: adw::ActionRow = harness.row("Weather");
    assert!(weather.is_mapped());
    assert_eq!(weather.subtitle().as_deref(), Some("Stopped unexpectedly"));
    harness.button("Restart").emit_clicked();
    wait(250);
    assert!(failed().is_none());
    assert_eq!(weather.subtitle().as_deref(), Some(""));
}

#[test]
#[ignore = "needs a display"]
fn filling_a_focused_entry_does_not_offer_to_apply_it() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::About, None));
    let name: adw::EntryRow = harness.row("Device Name");
    name.grab_focus();
    let offered = || {
        let apply = |button: &gtk::Button| button.tooltip_text().is_some_and(|tip| tip == "Apply");
        harness.find(|button: &gtk::Button| apply(button) && button.is_mapped())
    };
    name.set_text("edited");
    wait(200);
    assert!(offered().is_some());
    crate::bind::fill(&name, "from the system");
    wait(200);
    assert!(offered().is_none());
}

#[test]
fn previews_use_the_glimpse_style_and_not_the_desktop_one() {
    let mut config = glimpse_config::Config::default();
    config.appearance.desktop_color_scheme = glimpse_config::DesktopColorScheme::Light;
    assert!(crate::pages::glimpse_is_dark(&config));
    config.appearance.color_scheme = glimpse_config::ColorScheme::Light;
    assert!(!crate::pages::glimpse_is_dark(&config));
}

#[test]
#[ignore = "needs a display"]
fn the_normal_animation_speed_sits_in_the_middle() {
    let live = live("[appearance]\nanimation-speed = 1.0\n", "");
    live.harness.send(Input::Open(Page::Appearance, None));
    let scale: gtk::Scale = live.harness.find(|_: &gtk::Scale| true).expect("a slider");
    let speed = scale.adjustment();
    assert_eq!(speed.value(), (speed.lower() + speed.upper()) / 2.0);
    for (position, written) in [(1.0, "10.0"), (-1.0, "0.1"), (0.3, "2.0"), (0.0, "1.0")] {
        speed.set_value(position);
        wait(1000);
        let line = format!("animation-speed = {written}\n");
        assert!(live.text().contains(&line), "{}", live.text());
    }
}

#[test]
#[ignore = "needs a display"]
fn wallpaper_pictures_keep_their_size_in_a_tall_window() {
    let harness = Harness::new();
    harness.app.widget().set_default_size(1400, 1100);
    harness.send(Input::Open(Page::Wallpaper, None));
    wait(500);
    let picture = |name: &str| {
        harness
            .find(|picture: &gtk::Picture| {
                picture.paintable().is_some()
                    && picture.alternative_text().is_some_and(|text| text == name)
            })
            .unwrap_or_else(|| panic!("no picture {name}"))
    };
    let preview = picture("Current wallpaper");
    assert_eq!((preview.width(), preview.height()), (320, 180));
    assert_eq!(picture("1.jpg").height(), 100);
}

#[test]
#[ignore = "needs a display"]
fn a_single_change_is_saved_without_waiting() {
    let live = live(CONFIG, "");
    live.harness.send(Input::Open(Page::Appearance, None));
    let blur: adw::SwitchRow = live.harness.row("Blur Behind Panels");
    let line = format!("blur = {}", !blur.is_active());
    blur.set_active(!blur.is_active());
    wait(200);
    assert!(live.text().contains(&line), "{}", live.text());
}

#[test]
#[ignore = "needs a display"]
fn a_page_without_config_has_nothing_to_reset_even_when_the_file_is_broken() {
    let live = live("[appearance\n", "");
    live.harness.send(Input::Open(Page::Sound, None));
    assert!(
        live.harness
            .find(|_: &adw::Banner| true)
            .is_some_and(|banner| { banner.title() == "Sound is not available" })
    );
    live.harness.send(Input::Reset);
    let mut texts = Vec::new();
    descend(live.harness.app.widget().upcast_ref(), &mut |widget| {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            texts.push(label.text().to_string());
        }
        true
    });
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("Nothing to reset"))
    );
}

#[test]
#[ignore = "needs a display"]
fn an_idle_step_is_edited_removed_and_brought_back() {
    let own = "[idle]\nenabled = true\n\n[[idle.profiles.ac.listeners]]\n# mine\ntimeout = 90\n\
        on-idle = \"playerctl pause\"\n\n[[idle.profiles.ac.listeners]]\ntimeout = 600\n\
        on-idle = \"loginctl lock-session\"\n";
    let live = live(own, "");
    live.harness
        .send(Input::Open(Page::Power, Some("idle_dialog".into())));
    let lock: adw::ActionRow = live.harness.row("Lock");
    adw::prelude::ActionRowExt::activate(&lock);
    wait(400);
    let dialog = live.harness.dialog().expect("a dialog");
    let (mut minutes, mut accept) = (None, None);
    descend(dialog.upcast_ref(), &mut |widget| {
        if let Some(row) = widget.downcast_ref::<adw::SpinRow>() {
            minutes = Some(row.clone());
        } else if let Some(button) = widget.downcast_ref::<gtk::Button>()
            && button.label().is_some_and(|label| label == "Save")
        {
            accept = Some(button.clone());
        }
        true
    });
    let (minutes, accept) = (minutes.expect("minutes"), accept.expect("Save"));
    minutes.set_value(1.5);
    assert!(!accept.is_sensitive());
    minutes.set_value(20.0);
    assert!(accept.is_sensitive());
    accept.emit_clicked();
    wait(900);
    assert_eq!(live.text(), own.replace("600", "1200"));
    let edited = live.text();
    live.harness
        .row::<adw::ActionRow>("Lock")
        .activate_action("row.remove", None)
        .expect("the action");
    wait(900);
    assert!(!live.text().contains("loginctl"));
    live.harness.button("Undo").emit_clicked();
    wait(900);
    assert_eq!(live.text(), edited);
}

#[test]
#[ignore = "needs a display"]
fn an_app_that_starts_at_login_is_switched_off_in_its_own_file() {
    let live = live(CONFIG, "");
    let app = "[Desktop Entry]\nType=Application\nName=Chat\nExec=/bin/true\n";
    let login = live.home().join("autostart");
    std::fs::create_dir_all(&login).expect("creates");
    std::fs::write(login.join("chat.desktop"), app).expect("writes");
    live.harness
        .send(Input::Open(Page::Apps, Some("startup_dialog".into())));
    let row: adw::ActionRow = live.harness.row("Chat");
    adw::prelude::ActionRowExt::activate(&row);
    wait(300);
    let text = || std::fs::read_to_string(login.join("chat.desktop")).expect("reads");
    assert_eq!(text(), format!("{app}Hidden=true\n"));
    adw::prelude::ActionRowExt::activate(&live.harness.row::<adw::ActionRow>("Chat"));
    wait(300);
    assert_eq!(text(), app);
}

#[test]
#[ignore = "needs a display"]
fn a_login_app_that_cannot_be_switched_shows_its_real_state() {
    use std::os::unix::fs::PermissionsExt;
    let live = live(CONFIG, "");
    let login = live.home().join("autostart");
    std::fs::create_dir_all(&login).expect("creates");
    let app = "[Desktop Entry]\nType=Application\nName=Chat\nExec=/bin/true\n";
    std::fs::write(login.join("chat.desktop"), app).expect("writes");
    let mode = |mode| {
        std::fs::set_permissions(&login, std::fs::Permissions::from_mode(mode)).expect("sets");
    };
    mode(0o555);
    live.harness
        .send(Input::Open(Page::Apps, Some("startup_dialog".into())));
    let row: adw::ActionRow = live.harness.row("Chat");
    adw::prelude::ActionRowExt::activate(&row);
    wait(300);
    mode(0o755);
    let mut on = None;
    descend(row.upcast_ref(), &mut |widget| {
        on = on.or(widget
            .downcast_ref::<gtk::Switch>()
            .map(|switch| switch.is_active()));
        true
    });
    assert_eq!(on, Some(true));
}

#[test]
#[ignore = "needs a display"]
fn an_empty_command_says_why_the_step_cannot_be_added() {
    let live = live(CONFIG, "");
    live.harness
        .send(Input::Open(Page::Power, Some("idle_dialog".into())));
    let add = |button: &gtk::Button| button.tooltip_text().is_some_and(|text| text == "Add Step");
    live.harness.find(add).expect("the button").emit_clicked();
    wait(400);
    let dialog = live.harness.dialog().expect("a dialog");
    let (mut action, mut accept, mut text) = (None, None, String::new());
    descend(dialog.upcast_ref(), &mut |widget| {
        if let Some(row) = widget.downcast_ref::<adw::ComboRow>() {
            action = Some(row.clone());
        } else if let Some(button) = widget.downcast_ref::<gtk::Button>()
            && button.label().is_some_and(|label| label == "Add")
        {
            accept = Some(button.clone());
        }
        true
    });
    let (action, accept) = (action.expect("an action"), accept.expect("Add"));
    action.set_selected(3);
    descend(dialog.upcast_ref(), &mut |widget| {
        if let Some(group) = widget.downcast_ref::<adw::PreferencesGroup>() {
            text.push_str(&group.description().unwrap_or_default());
        }
        true
    });
    assert!(!accept.is_sensitive());
    assert_eq!(text, "Enter a command to run");
}

#[test]
#[ignore = "needs a display"]
fn resetting_power_keeps_the_settings_of_other_pages() {
    let live = live(&format!("{CONFIG}\n[idle]\nenabled = false\n"), "");
    live.harness.send(Input::Open(Page::Power, None));
    live.harness.send(Input::Reset);
    wait(900);
    assert!(!live.text().contains("enabled = false"), "{}", live.text());
    assert!(live.text().contains("blur = false"), "{}", live.text());
}

#[test]
#[ignore = "needs a display"]
fn a_time_that_daylight_saving_skips_cannot_be_set_after_changing_the_month() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Datetime, None));
    let set: adw::ActionRow = harness.row("Set Date & Time…");
    assert!(!set.is_sensitive());
    harness
        .row::<adw::SwitchRow>("Automatic Date and Time")
        .set_active(false);
    wait(200);
    assert!(set.is_sensitive());
    adw::prelude::ActionRowExt::activate(&set);
    wait(400);
    let dialog = harness.dialog().expect("a dialog");
    let (mut calendar, mut accept, mut rows) = (None, None, Vec::new());
    descend(dialog.upcast_ref(), &mut |widget| {
        if let Some(found) = widget.downcast_ref::<gtk::Calendar>() {
            calendar = Some(found.clone());
        } else if let Some(row) = widget.downcast_ref::<adw::SpinRow>() {
            rows.push(row.clone());
        } else if let Some(button) = widget.downcast_ref::<gtk::Button>()
            && button.label().is_some_and(|label| label == "Set")
        {
            accept = Some(button.clone());
        }
        true
    });
    let (calendar, accept) = (calendar.expect("a calendar"), accept.expect("Set"));
    let day = gtk4::glib::DateTime::from_local(2026, 4, 29, 0, 0, 0.0).expect("a day");
    calendar.set_date(&day);
    rows[0].set_value(1.0);
    rows[1].set_value(30.0);
    assert!(accept.is_sensitive());
    calendar.emit_by_name::<()>("prev-month", &[]);
    calendar.set_month(2);
    assert!(!accept.is_sensitive());
    calendar.set_month(3);
    assert!(accept.is_sensitive());
}

#[test]
#[ignore = "needs a display"]
fn a_layout_label_is_saved_under_the_name_of_the_layout() {
    let live = live("", "");
    let compositor = live.harness.app.model().compositor.clone();
    compositor.pretend_ready();
    live.harness.send(Input::Open(Page::Keyboard, None));
    let row: adw::ActionRow = live.harness.row("English (US)");
    adw::prelude::ActionRowExt::activate(&row);
    wait(250);
    let label: adw::EntryRow = live.harness.row("Label in the Panel");
    label.set_text("ENGLISH");
    label.emit_by_name::<()>("apply", &[]);
    wait(700);
    assert!(
        live.text().contains("\"English (US)\" = \"ENGL\""),
        "{}",
        live.text()
    );
    let badge = live
        .harness
        .find(|label: &gtk::Label| label.label() == "ENGL");
    assert!(badge.is_some());
}

#[test]
#[ignore = "needs a display"]
fn a_shortcut_is_added_replaced_removed_and_brought_back() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Shortcuts, None));
    let compositor = harness.app.model().compositor.clone();
    let keys = |title: &str| {
        let shortcuts = compositor.shortcuts();
        let held = shortcuts
            .iter()
            .find(|held| held.title.as_deref() == Some(title));
        held.map(|held| held.keys.clone())
    };
    assert_eq!(keys("Terminal").as_deref(), Some("Super+Return"));
    let lock: adw::ActionRow = harness.row("Lock the Screen");
    assert_eq!(lock.subtitle().as_deref(), Some("Set in config.kdl"));

    let terminal: adw::ActionRow = harness.row("Terminal");
    terminal
        .activate_action("row.remove", None)
        .expect("the action");
    wait(250);
    assert_eq!(keys("Terminal"), None);
    harness.send(Input::Reset);
    assert!(!compositor.shortcuts().iter().any(|held| held.saved));
    let screenshot: adw::ActionRow = harness.row("Take a Screenshot");
    adw::prelude::ActionRowExt::activate(&screenshot);
    wait(400);
    let dialog = harness.dialog().expect("a dialog");
    assert_eq!(dialog.title(), "Take a Screenshot");
}

#[test]
#[ignore = "needs a display"]
fn a_key_from_config_kdl_is_not_copied_and_a_second_one_stays_listed() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Shortcuts, None));
    let compositor = harness.app.model().compositor.clone();
    let saved = || {
        let shortcuts = compositor.shortcuts();
        let saved = shortcuts.iter().filter(|held| held.saved);
        saved.cloned().collect::<Vec<_>>()
    };
    let before = saved();
    let lock: adw::ActionRow = harness.row("Lock the Screen");
    adw::prelude::ActionRowExt::activate(&lock);
    wait(400);
    let dialog = harness.dialog().expect("a dialog");
    let mut accept = None;
    descend(dialog.upcast_ref(), &mut |widget| {
        let button = widget.downcast_ref::<gtk::Button>();
        let button = button.filter(|button| button.label().is_some_and(|text| text == "Save"));
        accept = button.cloned().or(accept.take());
        true
    });
    accept.expect("a button").emit_clicked();
    wait(400);
    assert!(harness.dialog().is_none());
    assert_eq!(saved(), before);

    let mut second = before.clone();
    let screenshot = second.iter().find(|held| held.keys == "Shift+Super+S");
    let screenshot = glimpse_compositors::model::Shortcut {
        keys: "Print".to_owned(),
        title: Some("Second".to_owned()),
        ..screenshot.expect("the sample shortcut").clone()
    };
    second.push(screenshot);
    compositor.save_shortcuts(second, |_| {});
    wait(250);
    let listed = |title: &str| harness.find(|row: &adw::ActionRow| row.title() == title);
    assert!(listed("Take a Screenshot").is_some());
    assert!(listed("Second").is_some());
}

#[test]
#[ignore = "needs a display"]
fn fonts_and_the_pointer_are_changed_reset_and_brought_back() {
    use gtk::pango::FontDescription;
    let harness = Harness::new();
    harness.send(Input::Open(Page::Appearance, None));
    let compositor = harness.app.model().compositor.clone();
    let pointer = || compositor.value("pointer.size");
    let before = pointer();
    let size: adw::ComboRow = harness.row("Pointer Size");
    let text: adw::ComboRow = harness.row("Text Size");
    let font: gtk::FontDialogButton = harness.find(|_| true).expect("a font button");
    let shown = |row: &adw::ComboRow| {
        let item = row.selected_item().and_downcast::<gtk::StringObject>();
        item.expect("a choice").string()
    };
    let first = font.font_desc();
    assert_eq!(shown(&text), "Default");

    size.set_selected(2);
    text.set_selected(3);
    font.set_font_desc(&FontDescription::from_string("Serif Bold 13 @wght=700"));
    wait(250);
    let large = Some(glimpse_compositors::model::Setting::Number(48.0));
    assert_eq!((shown(&size).as_str(), pointer()), ("Large", large.clone()));

    harness.send(Input::Reset);
    assert_eq!((shown(&text).as_str(), pointer()), ("Default", before));
    assert_eq!(font.font_desc(), first);
    harness.undo();
    assert_eq!((shown(&text).as_str(), pointer()), ("Larger", large));
    assert_eq!(font.font_desc().expect("a font").to_str(), "Serif Bold 13");

    let value = harness.find(|label: &gtk::Label| label.label() == "Serif Bold 13");
    assert!(value.expect("the font on the page").is_mapped());
    assert!(!font.is_mapped());
    harness.send(Input::Open(Page::Appearance, Some("fonts_dialog".into())));
    wait(400);
    assert!(font.is_mapped());
}

#[test]
#[ignore = "needs a display"]
fn only_accept_keeps_what_was_typed_and_an_empty_value_takes_no_space() {
    let harness = Harness::new();
    harness.send(Input::Open(Page::Windows, None));
    let add = |button: &gtk::Button| {
        button
            .tooltip_text()
            .is_some_and(|tip| tip == "Add Workspace")
    };
    let listed = |name: &str| harness.find(|row: &adw::ActionRow| row.title() == name);
    for (name, pressed) in [("Dropped", "Cancel"), ("Kept", "Save")] {
        harness.find(add).expect("the button").emit_clicked();
        wait(400);
        let dialog = harness.dialog().expect("a dialog");
        let (mut entry, mut buttons) = (None, Vec::new());
        descend(dialog.upcast_ref(), &mut |widget| {
            if let Some(row) = widget.downcast_ref::<adw::EntryRow>() {
                entry = Some(row.clone());
            } else if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                buttons.push(button.clone());
            }
            true
        });
        let button = |label: &str| {
            let named = |button: &&gtk::Button| button.label().is_some_and(|text| text == label);
            buttons.iter().find(named).expect("a button").clone()
        };
        let accept = button("Save");
        assert_eq!(dialog.default_widget().as_ref(), Some(accept.upcast_ref()));
        assert!(!accept.is_sensitive());
        entry.expect("the name").set_text(name);
        assert!(accept.is_sensitive());
        button(pressed).emit_clicked();
        wait(600);
        assert!(harness.dialog().is_none());
        assert_eq!(listed(name).is_some(), pressed == "Save");
    }

    harness.send(Input::Open(Page::Appearance, None));
    let theme: DialogRow = harness.row("Theme");
    let value = harness.find(|label: &gtk::Label| label.label() == theme.value());
    let value = value.expect("the value");
    assert!(value.is_mapped());
    theme.set_value("");
    wait(100);
    assert!(!value.is_mapped());
}
