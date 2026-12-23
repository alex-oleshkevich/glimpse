fn load(text: &str) -> Result<crate::Config, crate::ConfigError> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, text).expect("writes");
    crate::load_files(std::slice::from_ref(&path))
}

#[test]
fn an_empty_plugin_table_is_enabled_and_not_global() {
    let config = load("[launcher.plugins.\"me.example.Echo\"]\n").expect("a plugin table");
    assert!(config.validate().is_empty());

    let plugin = &config.launcher.plugins["me.example.Echo"];
    assert!(plugin.enabled);
    assert!(!plugin.global);
}

#[test]
fn an_empty_file_has_no_plugins() {
    let parsed = load("").expect("an empty file").launcher;

    assert!(parsed.plugins.is_empty());
}

#[test]
fn a_name_that_is_not_a_desktop_id_is_reported() {
    let problems: Vec<String> = load("[launcher.plugins.echo]\n")
        .expect("the document parses")
        .validate()
        .iter()
        .map(ToString::to_string)
        .collect();

    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("launcher.plugins.echo: not a desktop id")),
        "{problems:?}"
    );
}

#[test]
fn a_misspelled_key_fails_the_load() {
    let rendered = load("[launcher.plugins.\"me.example.Echo\"]\nglobl = true\n")
        .expect_err("globl is not a key")
        .to_string();

    assert!(rendered.contains("globl"), "{rendered}");
}
