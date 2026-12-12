use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("uwunotes.rc", embed_resource::NONE)
            .manifest_required()
            .expect("the icon resource compiles");
    }
    embed_nyu();
}

/// Nyu's painted poses are private (MinifyX/Nyu) and never in this repository.
/// A release build points `UWUNOTES_NYU_DIR` at that repo's `assets/` and gets
/// them inside the executable, so every package (setup, DMG, .deb, AUR)
/// carries them without a folder of its own. Without it: no Nyu, unless a
/// `nyu/` folder lies beside the executable (see main.rs).
fn embed_nyu() {
    println!("cargo::rerun-if-env-changed=UWUNOTES_NYU_DIR");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let copies = out.join("nyu");
    let _ = std::fs::remove_dir_all(&copies);
    std::fs::create_dir_all(&copies).expect("OUT_DIR is writable");

    let mut names = Vec::new();
    if let Some(dir) = std::env::var_os("UWUNOTES_NYU_DIR").map(PathBuf::from) {
        println!("cargo::rerun-if-changed={}", dir.display());
        names = poses(&dir);
        assert!(
            names.iter().any(|n| n == "uwu.json"),
            "UWUNOTES_NYU_DIR={} has no uwu.json: not the Nyu repo's assets/",
            dir.display()
        );
        for name in &names {
            std::fs::copy(dir.join(name), copies.join(name)).expect("copying a Nyu file");
        }
    }

    let mut code = String::from(
        "/// The Nyu files built in, by name; `None` for everything without UWUNOTES_NYU_DIR.\n\
         pub fn file(name: &str) -> Option<&'static [u8]> {\n    match name {\n",
    );
    for name in &names {
        let _ = writeln!(
            code,
            "        {name:?} => Some(include_bytes!(concat!(env!(\"OUT_DIR\"), \"/nyu/{name}\"))),"
        );
    }
    code.push_str("        _ => None,\n    }\n}\n");
    let _ = writeln!(code, "pub const EMBEDDED: bool = {};", !names.is_empty());
    std::fs::write(out.join("nyu_files.rs"), code).expect("OUT_DIR is writable");
}

/// `uwu.json` and the `.webp` pictures, by plain names only.
fn poses(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("UWUNOTES_NYU_DIR={}: {e}", dir.display()))
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name == "uwu.json" || name.ends_with(".webp"))
        .filter(|name| {
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || "@._-".contains(c))
        })
        .collect();
    names.sort();
    names
}
