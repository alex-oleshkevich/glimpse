use super::*;

#[test]
fn only_themes_that_can_be_used_are_listed() {
    let folder = tempfile::tempdir().expect("a folder");
    let theme = |name: &str, index: &str, cursors: bool| {
        let theme = folder.path().join(name);
        std::fs::create_dir_all(theme.join(if cursors { "cursors" } else { "48" })).expect("made");
        std::fs::write(theme.join("index.theme"), index).expect("written");
    };
    theme("breeze", "[Icon Theme]\nDirectories=48\n", true);
    theme("Adwaita", "[Icon Theme]\nDirectories=48\n", false);
    theme(
        "Quiet",
        "[Icon Theme]\nHidden=true\nDirectories=48\n",
        false,
    );
    theme("hicolor", "[Icon Theme]\nDirectories=48\n", false);
    theme("default", "[Icon Theme]\nInherits=breeze\n", false);
    let folders = [folder.path(), folder.path(), Path::new("/nowhere")];
    assert_eq!(find(&folders, icons), ["Adwaita", "breeze"]);
    assert_eq!(find(&folders, pointers), ["breeze"]);
}
