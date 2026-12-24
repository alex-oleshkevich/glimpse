use super::*;

#[test]
fn a_photo_viewer_takes_every_picture_type_it_opens_and_nothing_else() {
    let supported = ["image/png", "image/jpeg", "application/pdf", "image/webp"];
    assert_eq!(
        KINDS[6].types(&supported),
        ["image/jpeg", "image/png", "image/webp"]
    );
    assert_eq!(KINDS[3].types(&["text/html", "text/plain"]), ["text/plain"]);
    assert_eq!(
        KINDS[0].types(&["text/html", "x-scheme-handler/http", "image/png"]),
        [
            "x-scheme-handler/https",
            "text/html",
            "x-scheme-handler/http"
        ]
    );
}
