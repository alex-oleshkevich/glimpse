use std::time::Duration;

use glimpse_dbus::night_light::NightLightSnapshot;
use glimpse_dbus::{PENDING, Provider};
use relm4::{ComponentController, Controller};

use super::*;
use crate::store::Store;
use glimpse_compositors::client::Handle;

#[test]
fn the_countdown_says_one_second_in_the_singular() {
    assert!(countdown(1).ends_with("1 second."));
    assert!(countdown(20).ends_with("20 seconds."));
}

fn night(serving: bool, manual: bool) -> NightLightSnapshot {
    NightLightSnapshot {
        schedule: "schedule".to_owned(),
        overridden: manual,
        temperature: 6500,
        target: 4200,
        active: false,
        serving,
        reason: String::new(),
        configured: "schedule".to_owned(),
        manual,
        paused_until: 0,
        pausable: false,
    }
}

fn arranged() -> Link {
    Link {
        name: "niri".to_owned(),
        layout: true,
        outputs: sample::outputs(),
        ..Link::default()
    }
}

struct Live {
    compositor: Rc<Compositor>,
    page: Controller<Displays>,
    window: adw::Window,
    toasts: relm4::Receiver<Output>,
    dir: tempfile::TempDir,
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
        let page = Displays::builder()
            .launch(Rc::new(Bindings::new(&Store::open(), &compositor)))
            .forward(&output, std::convert::identity);
        page.state().get_mut().model.lit = true;
        let window = adw::Window::builder().content(&**page.widget()).build();
        window.present();
        wait(300);
        Self {
            compositor,
            page,
            window,
            toasts,
            dir,
        }
    }

    fn show(&self, link: Link) {
        let handle = Handle(Provider::unavailable("a test").handle());
        self.compositor.linked(Some(handle), link);
        wait(100);
    }

    fn banner(&self) -> Option<String> {
        let banner = &self.page.widget().banner;
        banner.is_revealed().then(|| banner.title().to_string())
    }

    fn toast(&self) -> Option<String> {
        match futures_util::FutureExt::now_or_never(self.toasts.recv()) {
            Some(Some(Output::Toast(title))) => Some(title),
            _ => None,
        }
    }
}

#[test]
#[ignore = "needs a display"]
fn only_a_compositor_that_can_arrange_shows_displays() {
    let live = Live::start();
    let view = live.page.widget().clone();
    let listed = || view.displays.get_visible() || view.arrange.get_visible();
    assert!(!listed() && live.banner().is_none());

    live.show(Link {
        unavailable: Some("gone".to_owned()),
        ..Link::default()
    });
    assert!(!listed());
    assert_eq!(
        live.banner().as_deref(),
        Some("The display service is not running")
    );

    live.show(Link {
        unavailable: Some(PENDING.to_owned()),
        ..Link::default()
    });
    assert!(!listed() && live.banner().is_none());

    live.show(Link {
        name: "hyprland".to_owned(),
        ..Link::default()
    });
    assert!(!listed());
    assert_eq!(
        live.banner().as_deref(),
        Some("Display settings are not available on Hyprland yet")
    );

    view.detail.present(Some(&*view));
    wait(500);
    assert!(live.window.visible_dialog().is_none());

    let state = arranged();
    live.show(state.clone());
    assert!(view.displays.get_visible() && view.arrange.get_visible());
    assert!(!view.light.get_visible());
    assert!(live.banner().is_none());
    live.show(Link {
        outputs: state.outputs[..1].to_vec(),
        ..state
    });
    assert!(view.displays.get_visible() && !view.arrange.get_visible());
}

#[test]
#[ignore = "needs a display"]
fn unsaved_edits_are_dropped_when_the_displays_change() {
    let live = Live::start();
    let view = live.page.widget().clone();
    let state = arranged();
    live.show(state.clone());
    view.scale.set_selected(4);
    wait(100);
    assert!(view.apply.get_visible());
    live.show(state.clone());
    assert!(view.apply.get_visible());

    live.show(Link {
        outputs: state.outputs[1..].to_vec(),
        ..state
    });
    assert!(!view.apply.get_visible());
    assert_eq!(view.detail.title(), "Built-in Display");
}

#[test]
#[ignore = "needs a display"]
fn a_layout_that_waits_is_asked_about_until_the_provider_ends_it() {
    let live = Live::start();
    let state = arranged();
    live.show(Link {
        pending_until: now() + 5000,
        ..state.clone()
    });
    let question = live
        .window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("a question");
    assert!(
        question.body().ends_with("5 seconds."),
        "{}",
        question.body()
    );
    wait(1500);
    assert!(
        question.body().ends_with("4 seconds."),
        "{}",
        question.body()
    );

    live.show(state);
    wait(500);
    assert!(live.window.visible_dialog().is_none());
    assert_eq!(
        live.toast().as_deref(),
        Some("Previous display settings restored")
    );
}

#[test]
#[ignore = "needs a display"]
fn a_failed_change_goes_back_and_says_what_happened() {
    let live = Live::start();
    let view = live.page.widget().clone();
    live.show(arranged());
    let failed = || Err(Error::Failed("a test".to_owned()));
    view.scale.set_selected(4);
    wait(100);
    live.page.emit(Input::Applied(failed()));
    wait(100);
    assert!(!view.apply.get_visible());
    assert_eq!(
        live.toast().as_deref(),
        Some("The display settings were not changed")
    );

    live.page.emit(Input::Answered(false, failed()));
    wait(100);
    assert_eq!(live.toast(), None);
    live.page.emit(Input::Answered(true, failed()));
    wait(100);
    assert_eq!(
        live.toast().as_deref(),
        Some("The display settings were not saved and last until you log out")
    );
}

#[test]
#[ignore = "needs a display"]
fn night_light_previews_only_when_it_can_and_saves_custom_hours_at_once() {
    let live = Live::start();
    let view = live.page.widget().clone();
    for (serving, manual, can) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let state = NightLightProviderState {
            current: Some(night(serving, manual)),
            unavailable: None,
        };
        let handle = Provider::unavailable("a test").handle();
        live.page.emit(Input::NightLight(handle, Box::new(state)));
        wait(50);
        assert_eq!(view.night_preview.get_sensitive(), can);
    }

    view.night_schedule.set_selected(2);
    wait(250);
    let saved = std::fs::read_to_string(live.dir.path().join("config.toml")).expect("a file");
    for line in [
        "schedule = \"schedule\"",
        "start-time = \"20:00\"",
        "end-time = \"07:00\"",
    ] {
        assert!(saved.contains(line), "{saved}");
    }
    assert_eq!(view.night_value.label(), "Custom");
}
