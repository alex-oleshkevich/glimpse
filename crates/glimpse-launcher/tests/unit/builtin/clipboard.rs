use super::*;

fn item(id: u64, preview: &str) -> ClipboardItem {
    ClipboardItem {
        id,
        kind: "text".to_owned(),
        mime: "text/plain".to_owned(),
        pinned: false,
        copied_at_secs: 0,
        size: preview.len() as u64,
        preview: preview.to_owned(),
    }
}

fn ids(row: &RowSpec) -> Vec<&str> {
    row.actions
        .iter()
        .map(|action| action.id.as_str())
        .collect()
}

fn titles(rows: Vec<RowSpec>) -> Vec<String> {
    rows.into_iter().map(|row| row.title).collect()
}

#[test]
fn clipboard_rows_name_text_and_images() {
    let text = row(&item(4, "hello"));
    assert_eq!(text.key, "entry-4");
    assert_eq!(text.title, "hello");
    assert_eq!(text.relevance, 20.0);
    assert_eq!(ids(&text), ["copy", "pin", "forget"]);
    assert!(text.actions[2].destructive);

    let pinned = row(&ClipboardItem {
        pinned: true,
        ..item(4, "hello")
    });
    assert_eq!(ids(&pinned), ["copy", "unpin", "forget"]);
    assert_eq!(pinned.accessory.as_deref(), Some("Pinned"));

    let image = row(&ClipboardItem {
        kind: "image".to_owned(),
        size: 2048,
        ..item(5, "")
    });
    assert_eq!(image.title, "Image · 2 KB");
    assert_eq!(image.icon.as_deref(), Some("image-x-generic-symbolic"));

    assert_eq!(entry("entry-4"), Some(4));
    assert_eq!(entry("entry-x"), None);
}

#[test]
fn a_bare_prefix_shows_the_whole_history() {
    let rows = || vec![row(&item(1, "hello")), row(&item(2, "world"))];
    assert_eq!(titles(shown("\"", rows())), ["hello", "world"]);
    assert_eq!(titles(shown("\"  ", rows())), ["hello", "world"]);
    assert_eq!(titles(shown("\"hel", rows())), ["hello"]);
}
