//! The user's preferences file, read without a window.
//!
//! `preferences.json` lives beside the workspace pointer in the OS config
//! directory. It replaced the localStorage-backed `usePreferences` composable:
//! a webview's localStorage is cleared by a cache reset, and several readers
//! need it from Rust anyway — the update channel is chosen from it before the
//! updater plugin is built, the tray localises from it, the snapshot schedule
//! and the stats budget come out of it.
//!
//! Those readers used to call the `prefs_get` *command* to get at it, which put
//! `channel.rs` and `tray.rs` above the command layer they sit below. The
//! command now wraps [`read`].

use crate::error::{Code, Error, Result};
use serde_json::Value;

/// The shape `preferences.json` is written in.
///
/// There was no version field, so there was no handle to migrate by: a future
/// release that renamed a key would have to guess whether an absent key meant
/// "old file" or "never set". One number now costs nothing and is the only
/// thing that makes the answer knowable later.
pub const SCHEMA_VERSION: u64 = 1;

/// The preferences as stored, migrated to the current shape, or the defaults
/// when there is no file. What the `prefs_get` command returns.
pub fn read() -> Result<Value> {
    Ok(read_from(&path()?))
}

/// The reading half, with the path passed in.
///
/// Split out only so it can be tested: [`path`] resolves the real OS
/// config directory, and a test that exercised recovery through it would move
/// the preferences of whoever ran `cargo test`.
pub fn read_from(path: &std::path::Path) -> Value {
    // No file is a fresh install, not a fault — the one case that must stay
    // silent.
    let Ok(text) = std::fs::read_to_string(path) else {
        return defaults();
    };

    match serde_json::from_str::<Value>(&text) {
        Ok(value) if value.is_object() => migrated(value),

        // Two failures, one answer. The `Ok` arm is the one that was missing:
        // `from_str` accepts a bare `3` or `"x"` as valid JSON, and the old code
        // returned it. Every later `prefs_set` then found `as_object_mut() ==
        // None`, merged into nothing, and wrote the same scalar back — so every
        // setting the user changed was silently discarded, for ever, with a
        // parseable file on disk.
        Ok(_) | Err(_) => {
            preserve_corrupt(path);
            defaults()
        }
    }
}

/// Bring a stored preferences object up to the current shape.
///
/// Only stamps the version today. It exists now so that the release that *does*
/// need to rename a key has somewhere to put the migration, rather than
/// inventing this function under time pressure and guessing at the old shape.
fn migrated(mut value: Value) -> Value {
    let stored = value.get("schemaVersion").and_then(|v| v.as_u64());

    if let Some(object) = value.as_object_mut() {
        // Absent means "written before versioning existed", which is shape 1 —
        // no key has been renamed yet, so nothing has to move.
        if stored != Some(SCHEMA_VERSION) {
            object.insert("schemaVersion".into(), serde_json::json!(SCHEMA_VERSION));
        }
    }
    value
}

/// Move an unparseable preferences file aside instead of overwriting it.
///
/// The old behaviour was `unwrap_or_else(|_| defaults())`: not crashing was
/// right, and losing the file was not. Every setting the user had chosen went
/// back to default with no warning and no copy — and the first `prefs_set`
/// afterwards wrote defaults over the evidence.
///
/// Renamed rather than copied, deliberately. A copy would be re-made on every
/// launch for as long as the bad file sat there; a rename leaves no file at all,
/// so the next launch is an ordinary fresh start. It is safe because this only
/// runs on *malformed* JSON — a file from a future release carrying keys this
/// version does not know is still a valid object, so it parses and reaches
/// [`migrated`] untouched.
fn preserve_corrupt(path: &std::path::Path) {
    let stamp = crate::crash::stamp(crate::crash::now_secs());
    let backup = path.with_file_name(format!("preferences.corrupt-{stamp}.json"));

    match std::fs::rename(path, &backup) {
        Ok(()) => tracing::error!(
            from = %path.display(),
            to = %backup.display(),
            "preferences.json could not be parsed; it was kept and defaults were loaded"
        ),
        // Nothing else to do: returning defaults is still better than failing to
        // start, and the file is left where the user can find it.
        Err(e) => tracing::error!(
            path = %path.display(),
            error = %e,
            "preferences.json could not be parsed and could not be moved aside"
        ),
    }
}

/// One preference, as a non-empty string.
///
/// Five call sites had grown the same six-line `and_then` chain and two of them
/// had lost the `filter` on the way, so a preference cleared to `""` read as a
/// choice rather than as no choice.
pub fn string(key: &str) -> Option<String> {
    read()
        .ok()
        .and_then(|p| p.get(key).and_then(|v| v.as_str()).map(str::to_string))
        .filter(|s| !s.is_empty())
}

pub fn path() -> Result<std::path::PathBuf> {
    crate::appdir::config()
        .map(|d| d.join("preferences.json"))
        .ok_or_else(|| Error::new(Code::IoError, "cannot determine the OS config directory"))
}

pub fn defaults() -> Value {
    serde_json::json!({
        "schemaVersion": SCHEMA_VERSION,
        "locale": null,
        "theme": "system",
        "editorCommand": null,
        "editorCustom": null,
        "terminalApp": null,
        "terminalCustom": null,
        "browserCommand": null,
        "browserCustom": null,
        "dbClientCustom": null,
        "startMinimized": false,
        "closeBehaviour": "ask",
        "autostart": false,
        "notifyOnBuild": true,
        // Stable, and `channel.rs` reads this key before the updater plugin
        // is built — it is the one preference the app acts on before the
        // first command runs. `crate::channel::PREFERENCE` names it; the test
        // below holds the two together.
        "updateChannel": "stable",
        // Off, because a feature that starts writing hundreds of megabytes
        // without being asked is one people find out about when a disk fills.
        "backupSchedule": "off",
        "backupKeep": 7,
        // Absent means "not yet", which is what a fresh install is. Written
        // once, when the introduction is dismissed or followed.
        "tourSeen": false
    })
}

/// The user's language: what they chose, else what the machine is set to.
///
/// The order and the detection live in [`crate::locale`], because the window
/// needs the same answer as the tray and the two used to work it out
/// separately — with different fallbacks, which is how a Turkish machine ended
/// up with an English tray under a Turkish window.
pub fn preferred_locale() -> String {
    let stored = read()
        .ok()
        .and_then(|p| p.get("locale").and_then(|v| v.as_str()).map(str::to_string));

    // A chosen language pack outranks the resolver. `locale::resolve`
    // only ever answers a language this binary was built with, which is right
    // for the tray's first second and wrong here: without this, somebody who
    // picked a pack is told "en" on every launch and the window resets itself
    // to English one frame after painting their language.
    if let Some(tag) = stored.as_deref() {
        if crate::locale::packs().iter().any(|p| p.tag == tag) {
            return tag.to_string();
        }
    }
    crate::locale::resolve(stored.as_deref()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    // ------------------------------------------------- preferences recovery

    fn prefs_scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "stackvo-prefs-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A file that never existed is a fresh install. It must not leave a
    /// "corrupt" backup implying something went wrong.
    #[test]
    fn a_missing_preferences_file_is_not_a_corruption() {
        let dir = prefs_scratch("missing");
        let prefs = read_from(&dir.join("preferences.json"));

        assert_eq!(prefs["theme"], "system");
        assert_eq!(prefs["schemaVersion"], SCHEMA_VERSION);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            0,
            "a fresh install wrote something"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The finding: settings went back to default with no warning and no copy,
    /// and the next write put defaults over the evidence.
    #[test]
    fn an_unparseable_file_is_kept_rather_than_lost() {
        let dir = prefs_scratch("corrupt");
        let path = dir.join("preferences.json");
        std::fs::write(&path, "{\"theme\": \"dark\", trunca").unwrap();

        let prefs = read_from(&path);
        assert_eq!(prefs["theme"], "system", "defaults are loaded");

        assert!(
            !path.exists(),
            "the bad file must be moved, not left in place"
        );
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("preferences.corrupt-"))
            .collect();
        assert_eq!(kept.len(), 1, "the user's settings were not preserved");
        assert!(std::fs::read_to_string(dir.join(&kept[0]))
            .unwrap()
            .contains("dark"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Valid JSON that is not an object was the silent one: it parsed, so the
    /// old code returned it, and every `prefs_set` afterwards merged into
    /// nothing and wrote the same scalar back. The user changed settings and
    /// none of them ever persisted.
    #[test]
    fn valid_json_that_is_not_an_object_is_treated_as_corrupt() {
        for content in ["3", "\"dark\"", "[1,2,3]", "null"] {
            let dir = prefs_scratch("scalar");
            let path = dir.join("preferences.json");
            std::fs::write(&path, content).unwrap();

            let prefs = read_from(&path);
            assert!(
                prefs.is_object(),
                "{content} was returned as-is and would swallow every later write"
            );
            assert_eq!(prefs["theme"], "system");

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A file written before versioning existed is not corrupt — it is shape 1.
    /// Stamping it is what gives a later release something to migrate from.
    #[test]
    fn an_unversioned_file_is_stamped_and_otherwise_untouched() {
        let dir = prefs_scratch("unversioned");
        let path = dir.join("preferences.json");
        std::fs::write(&path, r#"{"theme":"dark","editorCommand":"code"}"#).unwrap();

        let prefs = read_from(&path);
        assert_eq!(prefs["schemaVersion"], SCHEMA_VERSION);
        assert_eq!(prefs["theme"], "dark", "the user\'s choice survived");
        assert_eq!(prefs["editorCommand"], "code");
        assert!(path.exists(), "a readable file must not be moved aside");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file from a *newer* release carries keys this build does not know.
    /// It is still a valid object, so it must be read, not quarantined —
    /// quarantining it would delete a newer version\'s settings on a downgrade.
    #[test]
    fn an_unknown_future_shape_is_read_rather_than_quarantined() {
        let dir = prefs_scratch("future");
        let path = dir.join("preferences.json");
        std::fs::write(
            &path,
            r#"{"schemaVersion":99,"theme":"dark","somethingNew":true}"#,
        )
        .unwrap();

        let prefs = read_from(&path);
        assert!(path.exists(), "a newer file was destroyed");
        assert_eq!(prefs["theme"], "dark");
        assert_eq!(prefs["somethingNew"], true);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
