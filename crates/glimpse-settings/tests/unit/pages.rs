use std::time::Instant;

use relm4::Controller;

use super::*;
use crate::live::SETTLE;

pub struct Live<C: Component> {
    pub page: Controller<C>,
    pub window: adw::Window,
    toasts: relm4::Receiver<Output>,
    _dir: tempfile::TempDir,
}

pub fn wait(milliseconds: u64) {
    let context = glib::MainContext::default();
    let end = Instant::now() + Duration::from_millis(milliseconds);
    while Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl<C> Live<C>
where
    C: Component<Init = Rc<Bindings>, Output = Output>,
    C::Root: Deref<Target = adw::ToolbarView>,
{
    pub fn start() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(dir.path().join("config.toml"), "").expect("a configuration");
        let nowhere = format!("unix:path={}/bus", dir.path().display());
        for name in ["DBUS_SESSION_BUS_ADDRESS", "DBUS_SYSTEM_BUS_ADDRESS"] {
            unsafe { std::env::set_var(name, &nowhere) };
        }
        glimpse_config::init(Some(dir.path().to_owned()));
        adw::init().expect("a display");
        gio::resources_register_include!("glimpse-settings.gresource").expect("resources");
        let (output, toasts) = relm4::channel();
        let compositor = Compositor::open(&output);
        let page = C::builder()
            .launch(Rc::new(Bindings::new(&Store::open(), &compositor)))
            .forward(&output, std::convert::identity);
        let window = adw::Window::builder().content(&**page.widget()).build();
        window.present();
        wait(2 * SETTLE.as_millis() as u64 + 500);
        Self {
            page,
            window,
            toasts,
            _dir: dir,
        }
    }

    pub fn toast(&self) -> Option<String> {
        match futures_util::FutureExt::now_or_never(self.toasts.recv()) {
            Some(Some(Output::Toast(title))) => Some(title),
            _ => None,
        }
    }
}

#[test]
fn rows_keep_their_place_and_new_ones_come_last() {
    let held = arrange(&[], ["a", "b", "c"].into_iter());
    assert_eq!(held, ["a", "b", "c"]);
    assert_eq!(arrange(&held, ["c", "d", "a"].into_iter()), ["a", "c", "d"]);
    let shown = arrange(&[59, 3], 0..60);
    assert_eq!((shown.len(), shown[0]), (SHOWN, 3));
    assert!(!shown.contains(&59));
}
