use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Launcher {
    /// Plugins that add results to the launcher, one table for each, named by the plugin's desktop
    /// id, such as `[launcher.plugins."me.example.Echo"]`. A plugin runs only when it has a table
    /// here.
    pub plugins: BTreeMap<String, LauncherPlugin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct LauncherPlugin {
    /// Whether the plugin runs. Set `false` to stop it and keep its table.
    pub enabled: bool,
    /// Whether the plugin receives everything you type in the launcher. With `false`, it receives
    /// only what follows its prefix word. Its rows in the start list show either way.
    pub global: bool,
}

impl Default for LauncherPlugin {
    fn default() -> Self {
        Self {
            enabled: true,
            global: false,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/schema/launcher.rs"]
pub(crate) mod tests;
