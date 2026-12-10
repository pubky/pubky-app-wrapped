use std::{
    fmt::Write,
    path::{Path, PathBuf},
};

#[path = "src/csp.rs"]
mod csp;

/// Each hosted app's export, and the file of script hashes generated for it.
const EXPORTS: &[(&str, &str)] = &[("../apps/pubky-app/out", "social_script_hashes.rs")];

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    for (export, generated) in EXPORTS {
        let root = manifest.join(export);
        println!("cargo:rerun-if-changed={}", root.display());
        let mut pages = Vec::new();
        html_files(&root, &root, &mut pages);
        pages.sort();
        let mut code = String::from("&[\n");
        for (path, hashes) in pages {
            writeln!(code, "    ({path:?}, {:?}),", hashes.join(" ")).expect("writing to a String");
        }
        code.push(']');
        std::fs::write(out.join(generated), code).expect("OUT_DIR is writable");
    }
    tauri_build::build();
}

/// `(path from the export root, script hashes)` for every HTML file under `dir`.
fn html_files(root: &Path, dir: &Path, pages: &mut Vec<(String, Vec<String>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            html_files(root, &path, pages);
        } else if path.extension().is_some_and(|extension| extension == "html") {
            let html = std::fs::read_to_string(&path).expect("export pages are UTF-8");
            let relative = path.strip_prefix(root).expect("under the root");
            let relative = relative.to_string_lossy().replace('\\', "/");
            pages.push((relative, csp::inline_script_hashes(&html)));
        }
    }
}
