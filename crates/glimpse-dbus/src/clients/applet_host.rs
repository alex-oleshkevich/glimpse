pub const APPLET_HOST_PATH: &str = "/me/aresa/Glimpse/Shell/AppletHost";

const DEFAULT_PANEL_ID: &str = "me.aresa.GlimpsePanel";
const PANEL_BUS_NAME: &str = "me.aresa.Glimpse.Shell.Panel";
const APPLET_HOST_BUS_NAME: &str = "me.aresa.Glimpse.Shell.AppletHost";

fn encode_id(id: &str) -> String {
    id.replace('_', "_5f").replace('-', "_2d")
}

fn decode_id(id: &str) -> Option<String> {
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return None;
    }
    let mut decoded = String::new();
    let mut chars = id.chars();
    while let Some(ch) = chars.next() {
        if ch != '_' {
            if !ch.is_ascii_alphanumeric() && ch != '.' {
                return None;
            }
            decoded.push(ch);
            continue;
        }
        match (chars.next()?, chars.next()?) {
            ('2', 'd') => decoded.push('-'),
            ('5', 'f') => decoded.push('_'),
            _ => return None,
        }
    }
    (!decoded.is_empty()).then_some(decoded)
}

pub fn applet_host_name(app_id: &str) -> String {
    panel_name(APPLET_HOST_BUS_NAME, app_id)
}

pub fn panel_bus_name(app_id: &str) -> String {
    panel_name(PANEL_BUS_NAME, app_id)
}

pub fn panel_id_from_bus_name(name: &str) -> Option<String> {
    if name == PANEL_BUS_NAME {
        return Some(DEFAULT_PANEL_ID.to_owned());
    }
    decode_id(name.strip_prefix(&format!("{PANEL_BUS_NAME}."))?)
}

fn panel_name(base: &str, app_id: &str) -> String {
    if app_id == DEFAULT_PANEL_ID {
        base.to_owned()
    } else {
        format!("{base}.{}", encode_id(app_id))
    }
}

pub fn panel_app_id() -> String {
    std::env::var("GLIMPSE_PANEL_APP_ID").unwrap_or_else(|_| DEFAULT_PANEL_ID.to_owned())
}

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Shell.AppletHost1",
    default_path = "/me/aresa/Glimpse/Shell/AppletHost"
)]
pub trait AppletHost {
    #[allow(clippy::too_many_arguments)]
    fn attach(
        &self,
        desktop_path: &str,
        panel: u32,
        output: &str,
        zone: &str,
        options_json: &str,
        env: std::collections::HashMap<&str, &str>,
        stderr: zbus::zvariant::Fd<'_>,
    ) -> zbus::Result<String>;

    fn restart(&self, handle: &str) -> zbus::Result<()>;

    fn tree(&self, handle: &str) -> zbus::Result<String>;

    fn detach(&self, handle: &str) -> zbus::Result<()>;

    fn set_options(&self, handle: &str, options_json: &str) -> zbus::Result<()>;
}
