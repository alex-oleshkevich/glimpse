use relm4::{ComponentController, Controller};

use super::*;
use crate::compositor::Compositor;
use crate::store::Store;

fn device(at: usize, name: &str) -> Device {
    let mut devices = sample(at).devices.into_iter();
    devices.find(|device| device.name == name).expect(name)
}

#[test]
fn nearby_devices_keep_their_place_and_new_ones_come_last() {
    let near = |names: &[&str]| -> Vec<Device> {
        let named = names.iter().map(|name| Device {
            id: DeviceId::new(*name),
            ..device(0, "Phone")
        });
        named.collect()
    };
    let ids = |names: &[&str]| -> Vec<DeviceId> {
        names.iter().map(|name| DeviceId::new(*name)).collect()
    };
    let held = arrange(&[], &near(&["a", "b", "c"]));
    assert_eq!(held, ids(&["a", "b", "c"]));
    assert_eq!(
        arrange(&held, &near(&["c", "d", "a"])),
        ids(&["a", "c", "d"])
    );

    let many: Vec<String> = (0..60).map(|at| format!("n{at}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let shown = arrange(&ids(&["n59", "n3"]), &near(&many));
    assert_eq!(shown.len(), SHOWN);
    assert_eq!(shown[0], DeviceId::new("n3"));
    assert!(!shown.contains(&DeviceId::new("n59")));
}

#[test]
fn a_device_that_is_only_connected_is_not_one_of_mine() {
    let phone = Device {
        connected: true,
        ..device(0, "Phone")
    };
    assert!(!mine(&phone));
    assert!(mine(&device(0, "Keyboard")));
}

#[test]
fn a_device_without_a_name_shows_its_address() {
    let phone = Device {
        name: "\u{202e}".to_owned(),
        ..device(0, "Phone")
    };
    assert_eq!(title(&phone), phone.address);
}

#[test]
fn the_end_of_visibility_is_said_only_when_there_is_one() {
    let mut adapter = sample(0).adapter.expect("an adapter");
    for (seconds, text) in [
        (Some(180), "Turns off after 3 minutes"),
        (Some(30), "Turns off after 1 minute"),
        (None, ""),
    ] {
        adapter.visible_for = seconds.map(Duration::from_secs);
        assert_eq!(visible_for(&adapter), text);
    }
}

struct Live {
    page: Controller<Bluetooth>,
    window: adw::Window,
    toasts: relm4::Receiver<Output>,
    _dir: tempfile::TempDir,
}

fn wait(milliseconds: u64) {
    let context = gtk::glib::MainContext::default();
    let end = Instant::now() + Duration::from_millis(milliseconds);
    while Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl Live {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(dir.path().join("config.toml"), "").expect("a configuration");
        let nowhere = format!("unix:path={}/bus", dir.path().display());
        for name in ["DBUS_SESSION_BUS_ADDRESS", "DBUS_SYSTEM_BUS_ADDRESS"] {
            unsafe { std::env::set_var(name, &nowhere) };
        }
        glimpse_config::init(Some(dir.path().to_owned()));
        adw::init().expect("a display");
        gtk::gio::resources_register_include!("glimpse-settings.gresource").expect("resources");
        let (output, toasts) = relm4::channel();
        let compositor = Compositor::open(&output);
        let page = Bluetooth::builder()
            .launch(Rc::new(Bindings::new(&Store::open(), &compositor)))
            .forward(&output, std::convert::identity);
        let window = adw::Window::builder().content(&**page.widget()).build();
        window.present();
        wait(2 * SETTLE.as_millis() as u64 + 500);
        assert!(page.model().handle.is_some());
        Self {
            page,
            window,
            toasts,
            _dir: dir,
        }
    }

    fn show(&self, state: BluetoothState) {
        let handle = self.page.model().handle.clone().expect("the service");
        self.page
            .emit(Input::State(handle, state, ServiceState::Running));
        wait(100);
    }

    fn banner(&self) -> Option<String> {
        let banner = &self.page.widget().notice;
        banner.is_revealed().then(|| banner.title().to_string())
    }

    fn status(&self, name: &str) -> String {
        let model = self.page.model();
        let mut devices = model.state.devices.iter();
        let device = devices.find(|device| device.name == name).expect(name);
        model.item(&device.id).expect(name).subtitle
    }

    fn toast(&self) -> Option<String> {
        match futures_util::FutureExt::now_or_never(self.toasts.recv()) {
            Some(Some(Output::Toast(title))) => Some(title),
            _ => None,
        }
    }
}

fn powered(power: Power) -> BluetoothState {
    let mut state = sample(0);
    state.scan = None;
    state.adapters.truncate(1);
    state.adapters[0].power = power;
    state.adapter = Some(state.adapters[0].clone());
    state
}

#[test]
#[ignore = "needs a display"]
fn the_page_says_why_it_cannot_be_used() {
    let live = Live::start();
    let view = live.page.widget().clone();
    assert_eq!(
        live.banner().as_deref(),
        Some("The Bluetooth service isn't running")
    );
    assert!(!view.content.is_sensitive());

    live.show(BluetoothState::default());
    assert_eq!(live.banner().as_deref(), Some("No Bluetooth adapter found"));
    assert!(!view.content.is_sensitive() && !view.adapter.get_visible());

    live.show(powered(Power::Blocked));
    assert!(
        live.banner()
            .is_some_and(|text| text.contains("airplane mode"))
    );
    assert!(view.content.is_sensitive() && !view.enabled.is_sensitive());

    live.show(powered(Power::Off));
    assert!(live.banner().is_none() && view.enabled.is_sensitive());
    assert!(!view.visible.is_sensitive() && !view.paired.get_visible());

    live.show(powered(Power::On));
    assert!(view.enabled.is_active() && view.visible.is_sensitive());
    assert!(view.paired.get_visible() && view.nearby.get_visible());
}

#[test]
#[ignore = "needs a display"]
fn the_adapter_choice_comes_and_goes_with_the_second_adapter() {
    let live = Live::start();
    let view = live.page.widget().clone();
    let one = powered(Power::On);
    live.show(one.clone());
    assert!(!view.adapter.get_visible());
    live.show(sample(0));
    assert!(view.adapter.get_visible());
    let second = view.adapter.model().and_downcast::<gtk::StringList>();
    let second = second.and_then(|names| names.string(1));
    assert_eq!(second.as_deref(), Some("USB Dongle (hci1)"));
    live.show(one);
    assert!(!view.adapter.get_visible());
}

#[test]
#[ignore = "needs a display"]
fn a_refused_scan_is_asked_for_again_when_the_adapter_changes() {
    let live = Live::start();
    let view = live.page.widget().clone();
    live.show(powered(Power::On));
    wait(200);
    assert!(live.page.model().scan == Scan::Refused);
    assert!(!view.scanning.get_visible());
    let asked = live.page.model().asked;
    live.show(powered(Power::On));
    assert_eq!(live.page.model().asked, asked);
    live.show(powered(Power::Off));
    assert!(live.page.model().scan == Scan::Idle);
    live.show(powered(Power::On));
    wait(200);
    assert!(live.page.model().scan == Scan::Refused);
}

#[test]
#[ignore = "needs a display"]
fn a_name_being_typed_stays_until_another_adapter_is_followed() {
    let live = Live::start();
    let row = live.page.widget().name.clone();
    live.show(sample(0));
    assert_eq!(row.text(), "Built-in");
    row.set_text("My lap");
    let mut state = sample(0);
    state.adapter.as_mut().expect("an adapter").alias = "Elsewhere".to_owned();
    live.show(state);
    assert_eq!(row.text(), "My lap");
    live.show(sample(1));
    assert_eq!(row.text(), "USB Dongle");

    row.set_text("");
    row.emit_by_name::<()>("apply", &[]);
    wait(300);
    assert_eq!(live.toast().as_deref(), Some("Could not change the name"));
    assert_eq!(row.text(), "USB Dongle");
}

#[test]
#[ignore = "needs a display"]
fn an_open_device_closes_when_it_is_gone() {
    let live = Live::start();
    let mut state = sample(0);
    live.show(state.clone());
    live.page.emit(Input::Paired(Event::Activate(0)));
    wait(300);
    let dialog = live.window.visible_dialog().expect("a dialog");
    assert_eq!(dialog.title(), "Headphones");
    state.devices.remove(0);
    live.show(state);
    wait(500);
    assert!(live.window.visible_dialog().is_none());
}

#[test]
#[ignore = "needs a display"]
fn only_a_failure_of_an_own_command_is_shown() {
    let live = Live::start();
    let with = |busy, connected, failure| {
        let mut state = sample(0);
        let device = &mut state.devices[0];
        (device.busy, device.connected, device.failure) = (busy, connected, failure);
        state
    };
    live.show(with(None, true, None));
    live.show(with(None, false, Some(Failure::Dropped)));
    assert_eq!(live.status("Headphones"), "Not Connected");

    live.show(with(Some(Busy::Connecting), false, None));
    assert_eq!(live.status("Headphones"), "");
    live.show(with(None, false, Some(Failure::Unreachable)));
    let text = Failure::Unreachable.text();
    assert_eq!(live.status("Headphones"), text);
    live.show(with(None, false, Some(Failure::Unreachable)));
    assert_eq!(live.status("Headphones"), text);

    live.show(with(None, true, None));
    live.show(with(None, false, None));
    assert_eq!(live.status("Headphones"), "Not Connected");

    let mut state = sample(0);
    state.devices[3].connected = true;
    live.show(state.clone());
    let phone = state.devices[3].id.clone();
    let refused = Input::Settled(phone, Busy::Pairing, Some(Failure::WrongKey));
    live.page.emit(refused);
    live.show(state.clone());
    assert_eq!(live.status("Phone"), Failure::WrongKey.text());
    state.devices[3].paired = true;
    live.show(state);
    assert_eq!(live.status("Phone"), "Connected");
}

#[test]
#[ignore = "needs a display"]
fn a_refused_switch_goes_back_and_says_so() {
    let live = Live::start();
    let view = live.page.widget().clone();
    live.show(sample(0));
    for (row, text) in [
        (&view.enabled, "Could not switch Bluetooth"),
        (&view.visible, "Could not change that setting"),
    ] {
        let before = row.is_active();
        row.set_active(!before);
        wait(300);
        assert_eq!(live.toast().as_deref(), Some(text));
        assert_eq!(row.is_active(), before);
    }
}

#[test]
#[ignore = "needs a display"]
fn a_dialog_opens_tall_enough_for_the_battery() {
    let live = Live::start();
    live.window.set_default_size(640, 1000);
    live.show(sample(0));
    live.page.emit(Input::Paired(Event::Activate(0)));
    wait(800);
    let view = live.page.widget().clone();
    assert!(view.battery_row.is_mapped());
    let around = view.status.ancestor(gtk::ScrolledWindow::static_type());
    let around = around.and_downcast::<gtk::ScrolledWindow>();
    let room = around.expect("a scrolled page").vadjustment();
    assert_eq!(room.upper(), room.page_size());
}
