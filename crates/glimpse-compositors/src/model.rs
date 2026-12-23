use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorkspaceId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub index: Option<u8>,
    pub name: Option<String>,
    pub output: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub id: WindowId,
    pub title: Option<String>,
    pub app_id: Option<String>,
    pub pid: Option<i32>,
    pub workspace: Option<WorkspaceId>,
    pub floating: bool,
    pub urgent: bool,
    pub order: Option<u16>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub connector: String,
    pub enabled: bool,
    pub description: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub mode: Option<Mode>,
    pub modes: Vec<OutputMode>,
    pub custom_mode: bool,
    pub logical: Option<Logical>,
    pub transform: Option<Transform>,
    pub vrr: Option<bool>,
}

impl Output {
    pub fn built_in(&self) -> bool {
        ["eDP-", "LVDS", "DSI-"]
            .iter()
            .any(|prefix| self.connector.starts_with(prefix))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputLayout {
    pub connector: String,
    pub on: Option<bool>,
    pub mode: Option<Mode>,
    pub scale: Option<f64>,
    pub position: Option<(i32, i32)>,
    pub transform: Option<Transform>,
    pub vrr: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputMode {
    pub mode: Mode,
    pub preferred: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh_mhz: u32,
}

impl Mode {
    pub fn logical_size(self, scale: f64, transform: Transform) -> (i32, i32) {
        let side = |pixels: u32| (f64::from(pixels) / scale).round() as i32;
        match transform.is_sideways() {
            true => (side(self.height), side(self.width)),
            false => (side(self.width), side(self.height)),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Transform {
    #[default]
    Normal,
    Rotated90,
    Rotated180,
    Rotated270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl Transform {
    const NAMES: [(Self, &'static str); 8] = [
        (Self::Normal, "normal"),
        (Self::Rotated90, "90"),
        (Self::Rotated180, "180"),
        (Self::Rotated270, "270"),
        (Self::Flipped, "flipped"),
        (Self::Flipped90, "flipped-90"),
        (Self::Flipped180, "flipped-180"),
        (Self::Flipped270, "flipped-270"),
    ];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize].1
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::NAMES
            .into_iter()
            .find_map(|(transform, known)| (known == name).then_some(transform))
    }

    pub fn is_sideways(self) -> bool {
        matches!(
            self,
            Self::Rotated90 | Self::Rotated270 | Self::Flipped90 | Self::Flipped270
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Logical {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focus {
    pub output: Option<String>,
    pub window: Option<WindowId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardLayouts {
    pub names: Vec<String>,
    pub codes: Vec<String>,
    pub current: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cast {
    pub id: u64,
    pub active: bool,
    pub output: Option<String>,
    pub session: Option<u64>,
    pub pw_node: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    Flag(bool),
    Number(f64),
    Text(String),
}

pub type SettingChanges = BTreeMap<String, Option<Setting>>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub values: BTreeMap<String, Setting>,
    pub changed: Vec<String>,
    pub fixed: Vec<String>,
    pub included: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    Program(Vec<String>),
    Shell(String),
    Compositor(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: String,
    pub title: Option<String>,
    pub run: Run,
    pub saved: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub outputs: Vec<Output>,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
    pub focus: Focus,
    pub keyboard: KeyboardLayouts,
    pub casts: Vec<Cast>,
}
