//! Does `ARCHITECTURE.md` still describe this tree?
//!
//! The document exists because an earlier review measured this
//! repository's bus factor at one and named the absence of an architecture
//! document as the first reason. A map that no longer matches the ground is
//! worse than no map: the second person trusts it, and it sends them somewhere
//! that is not there.
//!
//! This repository has been wrong about itself before, in exactly this way. The
//! readiness review's own first draft named a module as weakly tested that was
//! 94% covered, and counted 33 of something there were 60 of. Both survived
//! review because a number in prose is not checked by anything.
//!
//! So the checkable claims are checked. `readme_claims.rs` does this for
//! `README.md`; this does it for `ARCHITECTURE.md`.
//!
//! What is *not* checked is the prose, and that is not an oversight — "the
//! dependency arrows only ever point downward" is a claim about intent that a
//! parser cannot settle. Review settles it.

mod common;

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has a parent")
        .to_path_buf()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn architecture() -> String {
    read(&repo_root().join("ARCHITECTURE.md"))
}

/// Every `[text](target)` whose target is a repository path.
///
/// Anchors (`#keeping-this-file-honest`) and absolute URLs are somebody else's
/// problem; a relative path is this repository's.
fn local_links(markdown: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes: Vec<char> = markdown.chars().collect();

    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == ']' && i + 1 < bytes.len() && bytes[i + 1] == '(' {
            let start = i + 2;
            if let Some(offset) = bytes[start..].iter().position(|c| *c == ')') {
                let target: String = bytes[start..start + offset].iter().collect();
                if !target.starts_with('#') && !target.contains("://") {
                    out.push(target.split('#').next().unwrap_or(&target).to_string());
                }
                i = start + offset;
            }
        }
        i += 1;
    }
    out
}

/// The documents a stranger reads before they read any code, all of which sit
/// at the repository root — so their relative links resolve from there.
///
/// This check used to cover `ARCHITECTURE.md` alone, and the omission was not
/// theoretical: `PRIVACY.md` carried a link to `docs/adr/0010-…md`, a file that
/// had never existed, for as long as the link had. Nothing looked. A dead link
/// in a security or privacy document is worse than a dead link in a design
/// note, because the reader followed it to check a claim and cannot.
const LINKED_DOCUMENTS: [&str; 8] = [
    "ARCHITECTURE.md",
    "README.md",
    "SECURITY.md",
    "CONTRIBUTING.md",
    "PRIVACY.md",
    "ACCESSIBILITY.md",
    "SUPPORT.md",
    "CODE_OF_CONDUCT.md",
];

#[test]
fn every_link_points_at_a_file_that_exists() {
    let root = repo_root();
    let mut total = 0;
    let mut broken: Vec<String> = Vec::new();

    for name in LINKED_DOCUMENTS {
        let path = root.join(name);
        assert!(path.exists(), "{name} is listed here but not in the tree");

        for target in local_links(&read(&path)) {
            total += 1;
            if !root.join(&target).exists() {
                broken.push(format!("{name} → {target}"));
            }
        }
    }

    // The guard is on the total rather than per document, because some of these
    // legitimately link to nothing: a count of zero there is a fact about that
    // document, while a count of zero across all of them would mean the parser
    // had stopped matching and this test had started passing for free.
    assert!(
        total > 15,
        "only {total} local links across {} documents — the link parser has stopped matching",
        LINKED_DOCUMENTS.len()
    );
    assert!(
        broken.is_empty(),
        "these documents point at files that do not exist: {broken:?}"
    );
}

/// The counts in the document, against the tree.
///
/// Only the ones a parser can settle. `54 modules` and `144 commands` are
/// facts; "one subject each" is a judgement.
#[test]
fn the_counts_match_the_tree() {
    let doc = architecture();

    // A module is a file under `src/`, except the command layer: `commands/`
    // is one module however many files it is split into, as it was when it
    // was `commands.rs`.
    let modules = common::modules().len();
    assert!(
        doc.contains(&format!("{modules} modules")),
        "ARCHITECTURE.md does not say `{modules} modules`, which is what src/ holds"
    );

    let contract = read(&repo_root().join("contracts/ipc.json"));
    let value: serde_json::Value = serde_json::from_str(&contract).expect("valid JSON");
    let commands = value["commands"]
        .as_object()
        .expect("commands object")
        .len();

    // `_note` and `_removed` are section comments, not events. Counting the
    // object's keys called them two — and the document said 59 events for
    // months while the contract declared 57, with this test agreeing because it
    // made the same mistake. A gate that shares the document's error is not a
    // second opinion.
    let events = value["events"]
        .as_object()
        .expect("events object")
        .keys()
        .filter(|name| !name.starts_with('_'))
        .count();

    assert!(
        doc.contains(&format!("{commands} commands")),
        "ARCHITECTURE.md does not say `{commands} commands`"
    );
    assert!(
        doc.contains(&format!("{events} events")),
        "ARCHITECTURE.md does not say `{events} events`"
    );
}

/// The one structural claim that *is* checkable, and the rule the whole layer
/// diagram exists to state: only the entry band and `commands.rs` name Tauri.
///
/// This is the band rule with a test behind it. Without one it is a comment,
/// and comments do not fail builds.
///
/// It used to look for managed state alone, and that was narrower than the
/// rule: `supervisor.rs` took an `AppHandle` and read `AppState` out of it,
/// `watcher.rs`, `octane.rs` and `pty.rs` took the handle to emit through, and
/// `events.rs` — listed as a primitive — implemented the window sink. All of
/// them passed. Each now takes a [`ProgressSink`] (and whatever state it needs,
/// passed down as a value), so the check can say what the diagram says: no
/// `tauri::`, no `AppHandle`, no `State<'_, …>` below the command layer.
///
/// [`ProgressSink`]: stackvo_desktop_lib::progress::ProgressSink
#[test]
fn only_the_command_layer_names_a_tauri_handle() {
    // The entry band builds the app, so it holds the handle by definition:
    // `app_events` is the window's `ProgressSink`, and `background` is the
    // setup's unattended loops.
    let allowed = [
        "commands/",
        "lib.rs",
        "main.rs",
        "menu.rs",
        "tray.rs",
        "app_events.rs",
        "background.rs",
    ];

    let mut offenders = Vec::new();
    for (name, source) in common::modules() {
        if allowed.contains(&name.as_str()) {
            continue;
        }
        // Comment lines dropped: a module explaining that it *no longer* takes
        // an `AppHandle` is the module this test is satisfied by.
        let text: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        // Any managed state, however it is spelled — `State<'_, AppState>`,
        // `State<'_, pty::Registry>`, `State<'_, crate::watcher::Handle>`. A
        // narrower pattern passed while a deliberately broken module sat right
        // in front of it, which is how this one got widened.
        if ["State<'_,", "tauri::", "AppHandle"]
            .iter()
            .any(|needle| text.contains(needle))
        {
            offenders.push(name);
        }
    }

    assert!(
        offenders.is_empty(),
        "these modules name a Tauri type, which belongs in the entry band and \
         `commands.rs` alone — a function holding one cannot be called from a \
         test, the `diagnose` example, the CLI or the MCP surface: {offenders:?}"
    );
}

/// A clock is not an identity, and a test fixture must not use one as one.
///
/// Four test helpers built a temp directory out of
/// `SystemTime::now().as_nanos()`, on the reading that a nanosecond clock
/// cannot hand out the same value twice. It can. macOS quantises the reading to
/// a microsecond — every value ends in `000` — and `cargo test` runs test
/// functions on parallel threads, so two of them inside the same microsecond
/// got the same directory. The second `fs::write` replaced the first's fixture
/// and whichever test read afterwards asserted against the other one's data.
///
/// It cost more to find than to fix, because of how it presented: `cargo test`
/// failed, `cargo test <that test>` passed, and which test failed moved between
/// runs. That is the signature of shared state, and the shared state was a name
/// that looked unique.
///
/// The replacement is what `market::tests::scratch` already did: name the
/// directory after the test, scope it to the pid, and remove it first. A stray
/// directory then says which test left it, which a timestamp never could.
///
/// Scoped to the fixture idiom rather than banning the call: `as_nanos` is a
/// duration measurement in plenty of places and this is not about those. What
/// is refused is a **path** built from a clock.
#[test]
fn no_test_fixture_builds_its_directory_out_of_a_clock() {
    let mut offenders = Vec::new();

    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["src", "tests", "examples"] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        files.extend(entries.flatten().map(|entry| entry.path()));
    }
    // The command layer's own files, which a listing of `src/` does not reach
    // once they are a directory.
    files.extend(common::command_files());
    files.sort();
    files.dedup();

    for path in files {
        if path.extension().is_none_or(|x| x != "rs") {
            continue;
        }
        // This file, because the needles are in it as string literals — it
        // is the only place in the tree where `temp_dir()` and `as_nanos()`
        // appear together and mean nothing. Excluded by name rather than by
        // being clever about how the literals are spelled: a scanner that
        // hides its own needles is one nobody can grep for.
        if path
            .file_name()
            .is_some_and(|n| n == "architecture_claims.rs")
        {
            continue;
        }
        // Comment lines dropped first, and `policy_claims.rs` already paid
        // for this lesson: its first version searched a whole file and was
        // satisfied by a path sitting in the documentation twenty lines
        // above the parser. Here it is the reverse and worse — the note
        // explaining *why* this rule exists sits directly above the code it
        // fixed, so a scanner that reads prose reports every file that has
        // been fixed.
        let text: String = read(&path)
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        // The two have to appear in the same `format!` for this to be the
        // bug: a file that measures a duration somewhere and builds a temp
        // path somewhere else is not doing anything wrong. Read per
        // statement rather than per file, splitting on the `;` that ends
        // one — cheap, and precise enough that it has no false positive in
        // this tree.
        for statement in text.split(';') {
            if statement.contains("temp_dir()")
                && (statement.contains("as_nanos()")
                    || statement.contains("as_micros()")
                    || statement.contains("as_millis()"))
            {
                offenders.push(path.file_name().unwrap().to_string_lossy().to_string());
                break;
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "these build a temp path from a clock, which is not unique across \
         parallel test threads — name the directory after the test and scope \
         it to the pid, as `market::tests::scratch` does: {offenders:?}"
    );
}
