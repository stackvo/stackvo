//! The crate's source, read the way the source scanners need it.
//!
//! Shared with `mod common;` by every integration test that reads `src/` as
//! text. The command layer is the reason it exists: it was one file,
//! `commands.rs`, and it is a directory, `commands/`, whose files are one Rust
//! module split for reading. A scanner that listed `src/*.rs` would skip the
//! directory without failing — every command gone from its view and the gate
//! still green — so the listing lives here, once, and knows both shapes.
//!
//! Each test crate compiles its own copy and uses part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// `src-tauri/src`.
pub fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// The files of the command layer: `src/commands.rs`, or every `.rs` under
/// `src/commands/` with `mod.rs` first and the rest by name.
pub fn command_files() -> Vec<PathBuf> {
    let dir = src_dir().join("commands");
    if !dir.is_dir() {
        return vec![src_dir().join("commands.rs")];
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort_by_key(|p| (p.file_name().is_none_or(|n| n != "mod.rs"), p.clone()));
    assert!(
        files.iter().any(|p| p.ends_with("mod.rs")),
        "src/commands/ has no mod.rs, so it is not the command layer"
    );
    files
}

/// The whole command layer as one text, files joined by a newline.
///
/// Every file ends a top-level item with a `}` in column zero, so scanners that
/// find a `#[cfg(test)]` module by its column-zero close read the joined text
/// the way they read the single file.
pub fn commands_source() -> String {
    let mut out = String::new();
    for file in command_files() {
        out.push_str(&read(&file));
        out.push('\n');
    }
    out
}

/// Every module of the crate under `src/`, as `(name, text)`, sorted by name.
///
/// The name is the file name — `config.rs` — for a module that is one file.
/// The command layer is one entry whichever shape it has: `commands.rs` while
/// it is a file, `commands/` once it is a directory, with the text of all its
/// files. `src/bin/` is not a module of the library and is not listed.
pub fn modules() -> Vec<(String, String)> {
    let dir = src_dir();
    let mut out: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "rs"))
        .map(|p| {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .expect("a source file has a name")
                .to_string();
            (name, read(&p))
        })
        .collect();
    if dir.join("commands").is_dir() {
        out.push(("commands/".to_string(), commands_source()));
    }
    out.sort();
    out
}
