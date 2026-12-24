use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=blueprints");
    let mut files: Vec<_> = std::fs::read_dir("blueprints")
        .expect("blueprints directory")
        .map(|entry| entry.expect("blueprint entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "blp"))
        .collect();
    files.sort();

    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let output = std::process::Command::new("blueprint-compiler")
        .args(["batch-compile", &out, "blueprints"])
        .args(&files)
        .output()
        .expect("blueprint-compiler not found");
    assert!(
        output.status.success(),
        "blueprint-compiler failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let entries: String = files
        .iter()
        .filter_map(|path| path.file_stem()?.to_str())
        .map(|name| format!("<file>{name}.ui</file>"))
        .collect();
    let manifest = Path::new(&out).join("glimpse-settings.gresource.xml");
    std::fs::write(
        &manifest,
        format!(
            "<gresources><gresource prefix=\"/me/aresa/Glimpse/SettingsApp\">{entries}\
             <file>style.css</file></gresource></gresources>"
        ),
    )
    .expect("resource manifest");
    glib_build_tools::compile_resources(
        &[out.as_str(), "resources"],
        manifest.to_str().expect("utf-8 path"),
        "glimpse-settings.gresource",
    );
}
