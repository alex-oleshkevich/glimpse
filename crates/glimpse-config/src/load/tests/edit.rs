use super::*;

#[test]
fn a_symlinked_commented_file_keeps_everything_but_the_key() {
    let root = tempfile::tempdir().expect("a temporary directory");
    let store = root.path().join("dotfiles");
    let config = root.path().join("glimpse");
    std::fs::create_dir_all(&store).expect("creates");
    std::fs::create_dir_all(&config).expect("creates");
    std::fs::write(store.join(CONFIG_FILE), DOTFILE).expect("writes");
    let link = config.join(CONFIG_FILE);
    std::os::unix::fs::symlink(store.join(CONFIG_FILE), &link).expect("links");

    write_table(&link, "screenshot", &flash_off(), &[]).expect("writes");

    assert!(
        std::fs::symlink_metadata(&link)
            .expect("the link")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read_to_string(store.join(CONFIG_FILE)).expect("reads"),
        DOTFILE.replace("\"flash\" = true # blink", "\"flash\" = false # blink")
    );
    assert_eq!(
        std::fs::read_dir(&store).expect("lists").count(),
        1,
        "no temporary file is left behind"
    );
}

#[test]
fn a_change_between_read_and_write_is_kept_and_the_edit_reapplied() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, DOTFILE).expect("writes");
    let concurrent = format!("{DOTFILE}\n# a comment added while the edit ran\n");
    let mut edits = 0;

    write_table_with(&path, "screenshot", &flash_off(), &[], &mut || {
        if edits == 0 {
            std::fs::write(&path, &concurrent).expect("writes");
        }
        edits += 1;
    })
    .expect("writes");

    assert_eq!(edits, 2, "the edit ran once more on the new content");
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("lists").count(),
        1,
        "the abandoned temporary file is removed"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        concurrent.replace("\"flash\" = true # blink", "\"flash\" = false # blink")
    );
}

#[test]
fn a_file_that_never_settles_is_not_written() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, DOTFILE).expect("writes");
    let mut churn = String::from(DOTFILE);

    write_table_with(&path, "screenshot", &flash_off(), &[], &mut || {
        churn.push('\n');
        std::fs::write(&path, &churn).expect("writes");
    })
    .expect_err("three attempts, then a refusal");

    assert!(
        std::fs::read_to_string(&path)
            .expect("reads")
            .contains("\"flash\" = true")
    );
}

#[test]
fn an_unparseable_file_is_refused_and_left_untouched() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    let broken = b"[screenshot\nflash = true\n";
    std::fs::write(&path, broken).expect("writes");

    let error = write_table(&path, "screenshot", &flash_off(), &[]).expect_err("refused");

    assert!(matches!(error, ConfigError::Parse { .. }), "{error}");
    assert_eq!(std::fs::read(&path).expect("reads"), broken);
}

#[test]
fn a_parse_error_reports_its_line_and_column() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, "[screenshot]\nflash = true\nflash = = false\n").expect("writes");

    let error = write_table(&path, "screenshot", &flash_off(), &[]).expect_err("refused");

    assert!(
        matches!(
            error,
            ConfigError::Parse {
                line: 3,
                column: 9,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn a_crlf_file_keeps_its_line_endings() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, "# mine\r\n[appearance]\r\ntheme = \"mine\"\r\n").expect("writes");

    write_table(&path, "screenshot", &flash_off(), &[]).expect("writes");

    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        "# mine\r\n[appearance]\r\ntheme = \"mine\"\r\n\r\n[screenshot]\r\nflash = false\r\n"
    );
}

#[test]
fn a_dangling_symlink_is_refused_and_left_a_symlink() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let link = dir.path().join(CONFIG_FILE);
    std::os::unix::fs::symlink(dir.path().join("gone.toml"), &link).expect("links");

    let error = write_table(&link, "screenshot", &flash_off(), &[]).expect_err("refused");

    assert!(matches!(error, ConfigError::Unwritable { .. }), "{error}");
    assert!(
        std::fs::symlink_metadata(&link)
            .expect("the link")
            .file_type()
            .is_symlink()
    );
    assert!(!dir.path().join("gone.toml").exists());
}

#[test]
fn a_read_only_file_is_refused_and_left_untouched() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, "[screenshot]\nflash = true\n").expect("writes");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).expect("chmod");

    let error = write_table(&path, "screenshot", &flash_off(), &[]).expect_err("refused");

    assert!(matches!(error, ConfigError::Unwritable { .. }), "{error}");
    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        "[screenshot]\nflash = true\n"
    );
    assert_eq!(std::fs::read_dir(dir.path()).expect("lists").count(), 1);
}

#[test]
fn a_table_where_a_value_belongs_is_refused() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, "screenshot = { flash = true }\n").expect("writes");
    let mut values = toml_edit::Table::new();
    values.insert("flash", toml_edit::table());

    let error = write_table(&path, "screenshot", &values, &[]).expect_err("refused");

    assert!(matches!(error, ConfigError::Schema { .. }), "{error}");
    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        "screenshot = { flash = true }\n"
    );
}

#[test]
fn a_missing_file_is_created_holding_only_the_table() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("glimpse").join(CONFIG_FILE);

    write_table(&path, "screenshot", &flash_off(), &[]).expect("writes");

    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        "[screenshot]\nflash = false\n"
    );
}

#[test]
fn removal_deletes_only_the_named_key() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(
        &path,
        "# mine\n[wallpaper]\nimage = \"old.jpg\"\nimage-dark = \"dark.jpg\" # nightly\nfit = \"cover\"\n",
    )
    .expect("writes");
    let mut values = toml_edit::Table::new();
    values.insert("image", toml_edit::value("new.jpg"));

    write_table(&path, "wallpaper", &values, &["image-dark"]).expect("writes");

    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        "# mine\n[wallpaper]\nimage = \"new.jpg\"\nfit = \"cover\"\n"
    );
}

#[test]
fn removing_a_missing_key_is_a_no_op() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, DOTFILE).expect("writes");

    write_table(&path, "screenshot", &flash_off(), &["missing"]).expect("writes");

    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        DOTFILE.replace("\"flash\" = true # blink", "\"flash\" = false # blink")
    );
}

#[test]
fn removal_keeps_crlf_line_endings() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(
        &path,
        "[wallpaper]\r\nimage = \"old.jpg\"\r\nimage-dark = \"dark.jpg\"\r\n",
    )
    .expect("writes");
    let values = toml_edit::Table::new();

    write_table(&path, "wallpaper", &values, &["image-dark"]).expect("writes");

    assert_eq!(
        std::fs::read_to_string(&path).expect("reads"),
        "[wallpaper]\r\nimage = \"old.jpg\"\r\n"
    );
}

type Changes<'a> = &'a [(&'a [&'a str], Option<toml_edit::Value>)];

fn write_keys(path: &Path, changes: Changes) -> Result<(), ConfigError> {
    edit_document(path, &mut |document| {
        for (key, value) in changes {
            set_item(document, key, value.clone().map(toml_edit::Item::Value))?;
        }
        Ok(())
    })
}

fn edited(before: &str, changes: Changes) -> String {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, before).expect("writes");
    write_keys(&path, changes).expect("writes");
    std::fs::read_to_string(&path).expect("reads")
}

const DIM: &[&str] = &["lock", "background", "dim"];

#[test]
fn a_nested_key_changes_and_nothing_else_does() {
    let before = "# mine\n[lock]\nprompt-output = \"DP-1\" # desk\n\n\
                  [lock.background] # look\n# darker\ndim = 0.35 # percent\nblur-radius = 3\n\n\
                  [osd]\nenabled = false\n";
    assert_eq!(
        edited(before, &[(DIM, Some(0.5.into()))]),
        before.replace("0.35", "0.5")
    );
}

#[test]
fn a_nested_key_is_set_in_the_form_the_file_uses() {
    for (before, after) in [
        ("", "[lock.background]\ndim = 0.5\n"),
        ("lock.background.dim = 0.1\n", "lock.background.dim = 0.5\n"),
        (
            "[lock]\nbackground = { dim = 0.1 }\n",
            "[lock]\nbackground = { dim = 0.5 }\n",
        ),
        (
            "lock = { prompt-output = \"DP-1\" }\n",
            "lock = { prompt-output = \"DP-1\" , background = { dim = 0.5 } }\n",
        ),
        (
            "[lock]\nprompt-output = \"DP-1\"\n",
            "[lock]\nprompt-output = \"DP-1\"\n\n[lock.background]\ndim = 0.5\n",
        ),
    ] {
        assert_eq!(edited(before, &[(DIM, Some(0.5.into()))]), after);
    }
}

#[test]
fn removing_the_last_key_removes_its_table_and_keeps_comments() {
    let rest = "[osd]\nenabled = false\n";
    for (before, after) in [
        ("[lock.background]\ndim = 0.1\n", ""),
        ("lock.background.dim = 0.1\n", ""),
        ("# my lock\n[lock.background]\ndim = 0.1\n", "# my lock\n"),
        (
            "[lock.background]\n# darker\ndim = 0.1 # now\n# fit = \"fill\"\n\n",
            "# darker\n# fit = \"fill\"\n\n",
        ),
        (
            "[lock.background]\nfit = \"fill\"\n# darker\ndim = 0.1\n\n",
            "[lock.background]\nfit = \"fill\"\n# darker\n\n",
        ),
        (
            "# my lock\n[lock]\nbackground = { dim = 0.1 }\n",
            "# my lock\n",
        ),
    ] {
        assert_eq!(
            edited(&format!("{before}{rest}"), &[(DIM, None)]),
            format!("{after}{rest}")
        );
    }
    assert_eq!(edited(rest, &[(DIM, None)]), rest);
}

#[test]
fn an_edit_that_glimpse_would_reject_is_refused_and_leaves_the_file() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, DOTFILE).expect("writes");
    let bad: [(&[&str], toml_edit::Value); 4] = [
        (&["screenshot", "filename"], "x".into()),
        (&["osd", "duration"], 250.into()),
        (&["geolocation", "latitude"], 1.5.into()),
        (&["osd", "unknown"], true.into()),
    ];
    for (key, value) in bad {
        let error = write_keys(&path, &[(key, Some(value))]).expect_err("refused");
        assert!(matches!(error, ConfigError::Schema { .. }), "{error}");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), DOTFILE);
    }
    assert_eq!(std::fs::read_dir(dir.path()).expect("lists").count(), 1);
}

const PLACE: &str = "#:schema x\n\n# home\n[geolocation] # here\nprovider = \"manual\"\n\
                     # north\nlatitude = 1.5\nlongitude = 2.5\n\n[osd]\nenabled = false\n";

fn whole(item: Option<toml_edit::Item>) -> String {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, PLACE).expect("writes");
    edit_document(&path, &mut |document| {
        set_item(document, &["geolocation"], item.clone())
    })
    .expect("writes");
    std::fs::read_to_string(&path).expect("reads")
}

#[test]
fn replacing_a_table_keeps_the_comments_around_it() {
    let mut table = toml_edit::Table::new();
    table.insert("provider", toml_edit::value("manual"));
    table.insert("latitude", toml_edit::value(9.5));
    table.insert("longitude", toml_edit::value(2.5));
    let after = whole(Some(toml_edit::Item::Table(table)));
    assert_eq!(after, PLACE.replace("1.5", "9.5"));
}

#[test]
fn removing_a_whole_table_keeps_every_comment_line() {
    assert_eq!(
        whole(None),
        "#:schema x\n\n# home\n# north\n\n[osd]\nenabled = false\n"
    );
}

#[test]
fn a_new_table_goes_below_the_comments_that_end_the_file() {
    for before in [
        "#:schema x\n# docs\n",
        "[osd]\nenabled = false\n\n# duration = 900\n",
    ] {
        assert_eq!(
            edited(before, &[(DIM, Some(0.5.into()))]),
            format!("{before}\n[lock.background]\ndim = 0.5\n")
        );
    }
}

#[test]
fn removing_a_list_of_tables_leaves_the_rest() {
    let list = "[wallpaper]\nfit = \"fill\"\n\n[[wallpaper.outputs]]\nmonitor = \"A\"\n\n\
                [[wallpaper.outputs]]\nmonitor = \"B\"\n";
    assert_eq!(
        edited(list, &[(&["wallpaper", "outputs"], None)]).trim_end(),
        "[wallpaper]\nfit = \"fill\""
    );
}
