use super::*;

const APP: &str = "# mine\n[Desktop Entry]\nType=Application\nName=Chat\nName[pl]=Czat\n\
    Exec=/bin/true\nX-Custom=1\n\n[Desktop Action New]\nName=New\nExec=/bin/true\n";

struct Fixture {
    root: tempfile::TempDir,
    login: Autostart,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("a directory");
    let login = Autostart {
        user: root.path().join("user"),
        system: vec![root.path().join("system")],
    };
    for directory in ["user", "system"] {
        std::fs::create_dir(root.path().join(directory)).expect("creates");
    }
    Fixture { root, login }
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.path(name), text).expect("writes");
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).expect("reads")
    }
}

#[test]
fn switching_off_adds_one_line_and_switching_on_takes_it_away() {
    let at = fixture();
    at.put("user/chat.desktop", APP);
    at.login.set("chat.desktop", false).expect("sets");
    let off = at.text("user/chat.desktop");
    assert_eq!(off.replace("Hidden=true\n", ""), APP);
    assert!(!at.login.list()[0].on);
    at.login.set("chat.desktop", true).expect("sets");
    assert_eq!(at.text("user/chat.desktop"), APP);
    assert!(at.login.list()[0].on);
}

#[test]
fn a_link_is_replaced_and_its_target_is_untouched() {
    let at = fixture();
    at.put("chat.desktop", APP);
    let link = at.path("user/chat.desktop");
    std::os::unix::fs::symlink(at.path("chat.desktop"), &link).expect("links");
    at.login.set("chat.desktop", false).expect("sets");
    assert_eq!(at.text("chat.desktop"), APP);
    assert!(!link.is_symlink());
    assert!(at.text("user/chat.desktop").contains("Hidden=true"));
}

#[test]
fn a_system_app_is_switched_with_a_file_of_its_own_and_cannot_be_removed() {
    let at = fixture();
    at.put("system/chat.desktop", APP);
    at.login.set("chat.desktop", false).expect("sets");
    assert_eq!(at.text("system/chat.desktop"), APP);
    let entries = at.login.list();
    assert_eq!(entries.len(), 1);
    assert!(!entries[0].on && !entries[0].removable);
}

#[test]
fn background_entries_are_not_listed() {
    let at = fixture();
    at.put(
        "user/helper.desktop",
        &APP.replace("X-Custom=1", "NoDisplay=true"),
    );
    at.put(
        "user/other.desktop",
        &APP.replace("X-Custom=1", "OnlyShowIn=Nowhere;"),
    );
    at.put("user/broken.desktop", "not a desktop file");
    assert_eq!(at.login.list(), []);
}

#[test]
fn undo_brings_back_the_same_bytes_or_the_same_link() {
    let at = fixture();
    at.put("user/chat.desktop", APP);
    at.put("chat.desktop", APP);
    let link = at.path("user/linked.desktop");
    std::os::unix::fs::symlink(at.path("chat.desktop"), &link).expect("links");
    for id in ["chat.desktop", "linked.desktop"] {
        let removed = at.login.remove(id).expect("removes");
        assert!(!at.path("user").join(id).exists());
        at.login.restore(&removed).expect("restores");
    }
    assert_eq!(at.text("user/chat.desktop"), APP);
    assert!(link.is_symlink());
}

#[test]
fn a_name_that_leaves_the_directory_is_refused() {
    let at = fixture();
    at.put("chat.desktop", APP);
    assert!(at.login.remove("../chat.desktop").is_err());
    assert!(at.login.set("../chat.desktop", false).is_err());
    assert_eq!(at.text("chat.desktop"), APP);
}
