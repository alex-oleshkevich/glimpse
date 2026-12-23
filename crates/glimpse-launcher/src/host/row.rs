use glimpse_utils::{clean, hostile};

const KEY_MAX: usize = 128;
const TEXT_MAX: usize = 256;
const ACCESSORY_MAX: usize = 32;
const ACTION_TITLE_MAX: usize = 64;
const SECTION_MAX: usize = 64;
const VALUE_MAX: usize = 64;
const COPY_MAX: usize = 65_536;
const ICON_MAX: usize = 128;
const ICON_PATH_MAX: usize = 4096;
const ICON_EXTENSIONS: &[&str] = &["png", "svg", "xpm"];
const URI_MAX: usize = 2048;
const KEYWORDS_MAX: usize = 16;
const ACTIONS_MAX: usize = 8;
const COLUMNS_MAX: u8 = 12;
const URI_SCHEMES: &[&str] = &["http://", "https://", "mailto:", "file://"];

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Menu,
    Answer {
        value: String,
        copy: String,
    },
    Toggle {
        on: bool,
        busy: bool,
        reason: Option<String>,
    },
    Status {
        tone: Tone,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Today,
    Recent,
    Clocks,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowSpec {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<String>,
    pub accessory: Option<String>,
    pub keywords: Vec<String>,
    pub section: Option<String>,
    pub actions: Vec<ActionSpec>,
    pub relevance: f32,
    pub group: Option<Group>,
    pub running: bool,
    pub swatch: Option<[u8; 3]>,
}

impl RowSpec {
    pub fn new(key: impl Into<String>, kind: Kind, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind,
            title: title.into(),
            subtitle: None,
            icon: None,
            accessory: None,
            keywords: Vec::new(),
            section: None,
            actions: Vec::new(),
            relevance: 0.0,
            group: None,
            running: false,
            swatch: None,
        }
    }

    pub fn pushes(&self) -> bool {
        matches!(
            self.actions.first().map(|action| &action.effect),
            Some(Effect::Push { .. })
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActionSpec {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub effect: Effect,
    pub destructive: bool,
}

impl ActionSpec {
    pub fn new(id: impl Into<String>, title: impl Into<String>, effect: Effect) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            effect,
            destructive: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Run,
    Push { title: String },
    Copy(String),
    Secret(String),
    Open(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    List,
    Grid { columns: u8 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageSpec {
    pub kind: PageKind,
    pub title: String,
    pub placeholder: String,
    pub filter: Filter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Host,
    Plugin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    Key,
    Kind,
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.chars().count() <= KEY_MAX && !key.chars().any(hostile)
}

pub fn admit(row: RowSpec) -> Result<RowSpec, Rejected> {
    if !valid_key(&row.key) {
        return Err(Rejected::Key);
    }
    let kind = match row.kind {
        Kind::Answer { value, copy } => {
            let value = capped(&value, VALUE_MAX);
            if value.is_empty() {
                return Err(Rejected::Kind);
            }
            Kind::Answer {
                value,
                copy: copy.chars().take(COPY_MAX).collect(),
            }
        }
        Kind::Toggle { on, busy, reason } => Kind::Toggle {
            on,
            busy,
            reason: text(reason, TEXT_MAX),
        },
        kind => kind,
    };
    Ok(RowSpec {
        key: row.key,
        kind,
        title: capped(&row.title, TEXT_MAX),
        subtitle: text(row.subtitle, TEXT_MAX),
        icon: row.icon.filter(|icon| icon_name(icon) || icon_path(icon)),
        accessory: text(row.accessory, ACCESSORY_MAX),
        keywords: row
            .keywords
            .iter()
            .map(|keyword| capped(keyword, TEXT_MAX))
            .filter(|keyword| !keyword.is_empty())
            .take(KEYWORDS_MAX)
            .collect(),
        section: text(row.section, SECTION_MAX),
        actions: row
            .actions
            .into_iter()
            .filter_map(action)
            .take(ACTIONS_MAX)
            .collect(),
        relevance: if row.relevance.is_finite() {
            row.relevance
        } else {
            0.0
        },
        group: row.group,
        running: row.running,
        swatch: row.swatch,
    })
}

pub fn admit_page(page: PageSpec) -> PageSpec {
    PageSpec {
        kind: match page.kind {
            PageKind::Grid { columns } => PageKind::Grid {
                columns: columns.clamp(1, COLUMNS_MAX),
            },
            PageKind::List => PageKind::List,
        },
        title: admit_text(&page.title),
        placeholder: admit_text(&page.placeholder),
        filter: page.filter,
    }
}

pub fn admit_text(value: &str) -> String {
    capped(value, TEXT_MAX)
}

fn action(action: ActionSpec) -> Option<ActionSpec> {
    if !valid_key(&action.id) {
        return None;
    }
    let effect = match action.effect {
        Effect::Open(uri) if openable(&uri) => Effect::Open(uri),
        Effect::Open(_) => return None,
        Effect::Push { title } => Effect::Push {
            title: capped(&title, TEXT_MAX),
        },
        Effect::Copy(text) => Effect::Copy(text.chars().take(COPY_MAX).collect()),
        Effect::Secret(text) => Effect::Secret(text.chars().take(COPY_MAX).collect()),
        Effect::Run => Effect::Run,
    };
    Some(ActionSpec {
        id: action.id,
        title: capped(&action.title, ACTION_TITLE_MAX),
        icon: action.icon.filter(|icon| icon_name(icon)),
        effect,
        destructive: action.destructive,
    })
}

fn openable(uri: &str) -> bool {
    uri.len() <= URI_MAX
        && !uri.chars().any(hostile)
        && URI_SCHEMES.iter().any(|scheme| uri.starts_with(scheme))
}

fn capped(value: &str, cap: usize) -> String {
    clean(value, cap.saturating_sub(1))
}

fn text(value: Option<String>, cap: usize) -> Option<String> {
    value
        .map(|value| capped(&value, cap))
        .filter(|value| !value.is_empty())
}

fn icon_name(icon: &str) -> bool {
    !icon.is_empty()
        && icon.len() <= ICON_MAX
        && icon
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn icon_path(icon: &str) -> bool {
    let path = std::path::Path::new(icon);
    icon.len() <= ICON_PATH_MAX
        && path.is_absolute()
        && !icon.chars().any(hostile)
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| ICON_EXTENSIONS.contains(&extension))
}

#[cfg(test)]
#[path = "../../tests/unit/host/row.rs"]
pub(crate) mod tests;
