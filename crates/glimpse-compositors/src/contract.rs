pub const REVERT_AFTER: std::time::Duration = std::time::Duration::from_secs(20);
pub const BUS_NAME: &str = "me.aresa.Glimpse.Session.Compositor";
pub const OBJECT_PATH: &str = "/me/aresa/Glimpse/Session/Compositor";

pub type Item = std::collections::HashMap<String, zbus::zvariant::OwnedValue>;

pub mod key {
    pub const ACTION: &str = "action";
    pub const ACTIVE: &str = "active";
    pub const APP_ID: &str = "app_id";
    pub const CODES: &str = "codes";
    pub const COMMAND: &str = "command";
    pub const CONNECTOR: &str = "connector";
    pub const CURRENT: &str = "current";
    pub const CUSTOM_MODE: &str = "custom_mode";
    pub const DESCRIPTION: &str = "description";
    pub const ENABLED: &str = "enabled";
    pub const FLOATING: &str = "floating";
    pub const HEIGHT: &str = "height";
    pub const ID: &str = "id";
    pub const INDEX: &str = "index";
    pub const KEYS: &str = "keys";
    pub const LOGICAL: &str = "logical";
    pub const MAKE: &str = "make";
    pub const MODE: &str = "mode";
    pub const MODEL: &str = "model";
    pub const MODES: &str = "modes";
    pub const NAME: &str = "name";
    pub const NAMES: &str = "names";
    pub const ORDER: &str = "order";
    pub const OUTPUT: &str = "output";
    pub const PID: &str = "pid";
    pub const POSITION: &str = "position";
    pub const PW_NODE: &str = "pw_node";
    pub const SAVED: &str = "saved";
    pub const SCALE: &str = "scale";
    pub const SESSION: &str = "session";
    pub const SERIAL: &str = "serial";
    pub const SHELL: &str = "shell";
    pub const TITLE: &str = "title";
    pub const TRANSFORM: &str = "transform";
    pub const URGENT: &str = "urgent";
    pub const VRR: &str = "vrr";
    pub const WIDTH: &str = "width";
    pub const WINDOW: &str = "window";
    pub const WORKSPACE: &str = "workspace";
    pub const X: &str = "x";
    pub const Y: &str = "y";
}

pub mod setting {
    pub const KEYBOARD_LAYOUTS: &str = "keyboard.layouts";
    pub const KEYBOARD_NUM_LOCK: &str = "keyboard.num-lock";
    pub const KEYBOARD_OPTIONS: &str = "keyboard.options";
    pub const KEYBOARD_REPEAT_DELAY: &str = "keyboard.repeat-delay";
    pub const KEYBOARD_REPEAT_RATE: &str = "keyboard.repeat-rate";
    pub const MOUSE_ACCELERATION: &str = "mouse.acceleration";
    pub const MOUSE_LEFT_HANDED: &str = "mouse.left-handed";
    pub const MOUSE_NATURAL_SCROLL: &str = "mouse.natural-scroll";
    pub const MOUSE_SCROLL_SPEED: &str = "mouse.scroll-speed";
    pub const MOUSE_SPEED: &str = "mouse.speed";
    pub const POINTER_FOCUS_FOLLOWS: &str = "pointer.focus-follows";
    pub const POINTER_FOLLOWS_FOCUS: &str = "pointer.follows-focus";
    pub const POINTER_HIDE_AFTER: &str = "pointer.hide-after";
    pub const POINTER_HIDE_WHILE_TYPING: &str = "pointer.hide-while-typing";
    pub const POINTER_SIZE: &str = "pointer.size";
    pub const POINTER_THEME: &str = "pointer.theme";
    pub const TOUCHPAD_CLICK: &str = "touchpad.click";
    pub const TOUCHPAD_ENABLED: &str = "touchpad.enabled";
    pub const TOUCHPAD_NATURAL_SCROLL: &str = "touchpad.natural-scroll";
    pub const TOUCHPAD_OFF_WHILE_TYPING: &str = "touchpad.off-while-typing";
    pub const TOUCHPAD_OFF_WITH_MOUSE: &str = "touchpad.off-with-mouse";
    pub const TOUCHPAD_SCROLL: &str = "touchpad.scroll";
    pub const TOUCHPAD_SPEED: &str = "touchpad.speed";
    pub const TOUCHPAD_TAP: &str = "touchpad.tap";
    pub const TOUCHPAD_TAP_DRAG: &str = "touchpad.tap-drag";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    RenameWorkspace,
    OutputPower,
    BlankScreens,
    WindowScreenshot,
    WindowGeometry,
    OverviewBackdrop,
    OutputLayout,
    Settings,
}

impl Capability {
    const ALL: [Self; 8] = [
        Self::RenameWorkspace,
        Self::OutputPower,
        Self::BlankScreens,
        Self::WindowScreenshot,
        Self::WindowGeometry,
        Self::OverviewBackdrop,
        Self::OutputLayout,
        Self::Settings,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RenameWorkspace => "rename-workspace",
            Self::OutputPower => "output-power",
            Self::BlankScreens => "blank-screens",
            Self::WindowScreenshot => "window-screenshot",
            Self::WindowGeometry => "window-geometry",
            Self::OverviewBackdrop => "overview-backdrop",
            Self::OutputLayout => "output-layout",
            Self::Settings => "settings",
        }
    }

    pub fn parse_all<S: AsRef<str>>(strings: &[S]) -> Vec<Self> {
        strings
            .iter()
            .filter_map(|text| {
                Self::ALL
                    .into_iter()
                    .find(|capability| capability.as_str() == text.as_ref())
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, zbus::DBusError)]
#[zbus(prefix = "me.aresa.Glimpse.Session.Compositor1.Error")]
pub enum Error {
    Unsupported(String),
    Refused(String),
    Unavailable(String),
    Failed(String),
}

#[cfg(test)]
mod tests;
