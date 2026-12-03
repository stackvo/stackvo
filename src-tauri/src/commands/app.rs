use super::*;

// ---------------------------------------------------------------- workspace

/// Record that the first-run setup finished.
///
/// Called by the screen that runs it, after its last step — not by any of the
/// steps. The difference is the whole reason this exists rather than deriving
/// the answer from a file one of them writes: a setup that generated the
/// compose files and then failed to issue a certificate used to look finished
/// for ever, and the stack it left could not serve a single domain.
#[tauri::command]
pub fn bootstrap_complete(state: State<'_, AppState>) -> Result<()> {
    let root = state.root()?;
    workspace::mark_bootstrapped(&root)
}

#[tauri::command]
pub fn workspace_get(state: State<'_, AppState>) -> Result<Workspace> {
    let ws = workspace::resolve();
    *recover(&state.workspace) = ws.clone();
    Ok(ws)
}

/// Point the app at a project tree.
///
/// This used to choose the app's own directory as well, because there was one
/// directory and it held both. The app root is derived now, so the only thing
/// left to choose is where the user's code lives.
#[tauri::command]
pub fn workspace_set(
    app: AppHandle,
    path: String,
    state: State<'_, AppState>,
    watcher: State<'_, crate::watcher::Handle>,
) -> Result<Workspace> {
    let ws = workspace::set_projects(&path)?;
    *recover(&state.workspace) = ws.clone();
    // Move the file watcher with the choice, or it keeps reporting changes in
    // the tree the user just left. It takes the app root and reads the pointer
    // itself — handing it the project directory would make it watch a
    // `projects/` folder one level further down that nobody has.
    watcher.retarget(&app_events::watcher_reporter(&app), ws.require_root().ok());
    Ok(ws)
}

/// What terminals and editors this machine actually has.
///
/// Both lists include entries that are not installed, marked `available:
/// false`, so the picker can grey them out. A list that silently omits them
/// reads as "this app does not support iTerm", which is a different and wrong
/// message.
#[tauri::command(async)]
pub fn apps_available() -> serde_json::Value {
    serde_json::json!({
        "terminals": crate::apps::terminals(),
        "editors": crate::apps::editors(),
        "browsers": crate::apps::browsers(),
    })
}

/// Open a URL in the browser the user chose, falling back to the system's.
///
/// A command of this app's own rather than the opener plugin, for two reasons
/// that turned out to be one: the plugin has no notion of *which* browser, and
/// its `open_url` is scope-checked — a `allow-open-url` permission granted
/// without a scope matches nothing and answers `ForbiddenUrl`, which is
/// exactly why every "visit" button in this app did nothing at all. The scope
/// is fixed too, but a project's own domain deserves the browser the user
/// works in, not whatever the OS last associated with `https`.
#[tauri::command(async)]
pub fn open_in_browser(url: String) -> Result<()> {
    // Only web URLs. Everything reaching this is built by the app from a
    // project or service domain, and a launcher that accepts `file://` or a
    // custom scheme from its own front end is a way to start arbitrary things.
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(Error::new(
            Code::InvalidInput,
            "only http and https URLs can be opened",
        ));
    }

    let configured = crate::prefs::string("browserCommand");
    let custom = crate::prefs::string("browserCustom");

    if let Some(launch) = crate::apps::resolve_browser(configured.as_deref(), custom.as_deref()) {
        if launch.spawn_with(url.as_ref()) {
            return Ok(());
        }
        // Chosen browser could not start — fall through to the system default
        // rather than leaving the click with nothing to show for it.
    }

    let opened = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(&url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(&url)
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(&url).spawn()
    };

    opened.map(|_| ()).map_err(|e| {
        Error::new(Code::NotFound, format!("could not open a browser: {e}"))
            .with_hint(crate::hints::CHOOSE_A_BROWSER)
    })
}

/// Show a directory in the system's file manager.
///
/// Its own command rather than the opener plugin's `open_path`, for the reason
/// this app's capability file already gives: the filesystem is reached through
/// typed commands, not blanket plugin permissions. The plugin's permission is
/// documented as enabling the command "without any pre-configured scope", and
/// a scope that would cover an arbitrary workspace is a scope that covers
/// everything.
///
/// The check here is narrower and means something: it must be a directory that
/// exists. A path that does not is a bug in the caller, and reporting it beats
/// spawning a file manager on nothing.
#[tauri::command(async)]
pub fn open_folder(path: String) -> Result<()> {
    let dir = std::path::Path::new(&path);
    if !dir.is_dir() {
        return Err(Error::new(
            Code::NotFound,
            format!("{path} is not a directory"),
        ));
    }

    let opened = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(dir).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("explorer").arg(dir).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(dir).spawn()
    };

    opened.map(|_| ()).map_err(|e| {
        Error::new(
            Code::NotFound,
            format!("could not open a file manager: {e}"),
        )
    })
}

// ---------------------------------------------------------------- window life

/// What closing the window should do.
///
/// Four options rather than the three a tool with its own service processes
/// would offer, because StackVo's containers are Docker's, not ours: they
/// outlive the app perfectly well, so "close and leave the stack running" is a
/// real choice here and probably the common one. A tool whose services would be
/// orphaned could not offer it.
pub const CLOSE_ASK: &str = "ask";
pub const CLOSE_TRAY: &str = "tray";
pub const CLOSE_QUIT: &str = "quit";
pub const CLOSE_STOP_AND_QUIT: &str = "stopAndQuit";

/// Whether to open hidden, showing only the tray.
pub fn start_minimized() -> bool {
    prefs_get()
        .ok()
        .and_then(|p| p.get("startMinimized").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

/// The stored preference, or "ask".
pub fn close_behaviour() -> String {
    prefs_get()
        .ok()
        .and_then(|p| {
            p.get("closeBehaviour")
                .and_then(|v| v.as_str())
                .filter(|s| {
                    matches!(
                        *s,
                        CLOSE_ASK | CLOSE_TRAY | CLOSE_QUIT | CLOSE_STOP_AND_QUIT
                    )
                })
                .map(str::to_string)
        })
        .unwrap_or_else(|| CLOSE_ASK.to_string())
}

/// Carry out the choice the close dialog collected.
///
/// The dialog is in the front end rather than a native one because it has to
/// offer "remember this", and a remembered choice is a preference the Settings
/// page also edits — one control, not two that can disagree.
#[tauri::command]
pub async fn window_close_action(app: AppHandle, action: String, remember: bool) -> Result<()> {
    if remember && action != CLOSE_ASK {
        prefs_set(serde_json::json!({ "closeBehaviour": action }))?;
    }
    apply_close(app, action).await;
    Ok(())
}

/// Shared by the dialog and by the stored-preference path, so a remembered
/// choice behaves identically to the same choice made in the dialog.
pub async fn apply_close(app: AppHandle, action: String) {
    use tauri::Manager;

    match action.as_str() {
        CLOSE_TRAY => {
            if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
                let _ = window.hide();
            }
            tracing::info!("window hidden to tray");
        }
        CLOSE_STOP_AND_QUIT => {
            // Stopping is the point of the choice, so it is awaited. A stack
            // half-stopped because the process exited first would be worse than
            // a second of delay on quit.
            tracing::info!("stopping the stack before exit");
            let stopped = bulk(&app, events::STOP).await;
            match stopped {
                Ok(names) => tracing::info!(count = names.len(), "stopped on exit"),
                Err(e) => tracing::error!(error = %e, "could not stop the stack on exit"),
            }
            app.exit(0);
        }
        // CLOSE_QUIT, and anything unrecognised: leave the containers running.
        _ => {
            tracing::info!("exiting, stack left running");
            app.exit(0);
        }
    }
}

// ---------------------------------------------------------------------- qr

/// A QR code for a URL this app handed out.
///
/// Both addresses meant for another device — the LAN name and the public
/// tunnel — are long enough that typing one on a phone is where people give up
/// and reach for the desktop browser's device emulation instead.
///
/// Takes any text rather than a project name: the two callers already hold the
/// URL they are showing, and asking for it again on the Rust side would be a
/// second place for the two to disagree about which address is on screen. The
/// encoder does no network access and touches no file, so there is nothing to
/// authorise beyond the length it refuses.
#[tauri::command]
pub fn qr_encode(text: String) -> Result<crate::qr::Symbol> {
    crate::qr::encode(&text)
}

// ---------------------------------------------------------------- preferences

#[tauri::command]
pub fn prefs_get() -> Result<serde_json::Value> {
    crate::prefs::read()
}

#[tauri::command(async)]
pub fn prefs_set(patch: serde_json::Value) -> Result<serde_json::Value> {
    // Same read-modify-write hazard as `.env`, and the same answer. Two settings
    // changed in quick succession — a theme toggle and a language change — would
    // otherwise each read the file, merge into their own copy, and write back;
    // the second write drops the first. Held only across this synchronous body,
    // so it never crosses an await.
    static WRITE_LOCK: Mutex<()> = Mutex::new(());
    let _serialised = recover(&WRITE_LOCK);

    let mut current = prefs_get()?;

    // Shallow merge, so a caller can send one key without clobbering the rest.
    if let (Some(base), Some(incoming)) = (current.as_object_mut(), patch.as_object()) {
        for (k, v) in incoming {
            base.insert(k.clone(), v.clone());
        }
    }

    let path = crate::prefs::path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io("creating the config directory", e))?;
    }
    // Atomic, for the same reason the manifest is: a truncated preferences.json
    // is unparseable, and the app would silently fall back to defaults.
    crate::atomic::write(&path, &serde_json::to_string_pretty(&current)?)?;

    Ok(current)
}

// ---------------------------------------------------------------- secrets

/// Which credentials are in the keystore, which are in the file, and whether
/// this machine has a keystore at all.
///
/// One call rather than three because the pane needs all of it to render a
/// single row per key, and because "there is no keystore here" has to reach the
/// UI before it offers a button that cannot work — a headless Linux box with no
/// Secret Service is a real machine somebody runs this on.
#[tauri::command(async)]
pub fn secrets_status(state: State<'_, AppState>) -> Result<serde_json::Value> {
    let root = state.root()?;

    // The *file*, not `Env::load`: loading resolves a reference into the value
    // it points at, which is precisely the fact this command reports on.
    let text = std::fs::read_to_string(root.join(".env")).unwrap_or_default();
    let on_disk = Env::parse(&text);

    let keys: Vec<serde_json::Value> = on_disk
        .raw()
        .iter()
        .filter(|(key, _)| crate::secrets::is_movable(key))
        .map(|(key, value)| {
            let entry = crate::secrets::entry_of(value);
            serde_json::json!({
                "key": key,
                "moved": entry.is_some(),
                // Only asked of keys that claim to be in the store, and never
                // the value itself — this is a status call, and `env_reveal` is
                // the one deliberate way a password crosses the boundary.
                "resolvable": match entry {
                    Some(name) => crate::secrets::read(name).ok().flatten().is_some(),
                    None => !value.is_empty(),
                },
                "set": !value.is_empty(),
            })
        })
        .collect();

    Ok(serde_json::json!({
        "available": crate::secrets::available(),
        "keys": keys,
    }))
}

/// Move one credential out of `.env` and into the keystore.
///
/// Deliberately one key at a time and never automatic. Anything that reads
/// `.env` directly takes `keychain:…` for the password itself, so this is a
/// decision with a consequence somebody has to be told about — see
/// [`crate::secrets`]. A sweep that moved every credential at
/// once would be the same decision made silently, twelve times.
#[tauri::command(async)]
pub fn secret_move(state: State<'_, AppState>, key: String) -> Result<()> {
    let root = state.root()?;

    if !crate::secrets::is_movable(&key) {
        return Err(
            Error::new(Code::InvalidInput, format!("`{key}` is not a credential"))
                .with_hint(crate::hints::ONLY_CREDENTIALS_MOVE),
        );
    }

    let text = std::fs::read_to_string(root.join(".env")).unwrap_or_default();
    let on_disk = Env::parse(&text);
    let value = on_disk.get(&key).unwrap_or_default();

    if crate::secrets::is_reference(value) {
        // Not an error: the end state the caller asked for is the state it is
        // already in, and failing here would make a double click a failure.
        return Ok(());
    }
    if value.is_empty() {
        return Err(Error::new(
            Code::NotFound,
            format!("`{key}` has no value in .env to move"),
        ));
    }

    let entry = crate::secrets::new_entry(&key, &root);
    crate::secrets::write(&entry, value)?;

    // The reference replaces the value only once the value is safely stored.
    // The other order loses the password if the write fails.
    let outcome = env_writer::apply(
        &root,
        &std::collections::BTreeMap::from([(
            key.clone(),
            crate::secrets::reference_for(&key, &root),
        )]),
    );

    if outcome.is_err() {
        // Leave nothing behind: an entry nothing points at is a password in the
        // user's keychain that no screen in this app will ever show them again.
        let _ = crate::secrets::delete(&entry);
    }

    crate::audit::record(
        "secret_move",
        &key,
        crate::audit::Outcome::from(outcome.is_ok()),
    );
    outcome
}

/// Put a credential back in `.env` and forget the keystore entry.
///
/// The way out, and it exists because the way in has a cost the user may only
/// discover afterwards — the first time they run `stackvo.sh` on the same
/// workspace. A one-way door here would mean hand-editing `.env` with a value
/// the app will not show, which is not a way out at all.
#[tauri::command(async)]
pub fn secret_restore(state: State<'_, AppState>, key: String) -> Result<()> {
    let root = state.root()?;

    let text = std::fs::read_to_string(root.join(".env")).unwrap_or_default();
    let on_disk = Env::parse(&text);
    let Some(entry) = crate::secrets::entry_of(on_disk.get(&key).unwrap_or_default()) else {
        return Err(Error::new(
            Code::NotFound,
            format!("`{key}` is not stored in the keystore"),
        ));
    };

    let Some(value) = crate::secrets::read(entry)? else {
        return Err(Error::new(
            Code::NotFound,
            format!("the keystore has no entry named `{entry}`"),
        )
        .with_hint(crate::hints::KEYSTORE_ENTRY_IS_GONE));
    };

    // `apply_verbatim`, because `apply` would see the key is currently a
    // reference and send this value straight back to the keystore — which is
    // the correct rule everywhere except in the one command whose job is to
    // undo it.
    let outcome = env_writer::apply_verbatim(
        &root,
        &std::collections::BTreeMap::from([(key.clone(), value)]),
    );
    if outcome.is_ok() {
        // Only after the file has it. Deleting first and failing to write would
        // destroy the password.
        crate::secrets::delete(entry)?;
    }

    crate::audit::record(
        "secret_restore",
        &key,
        crate::audit::Outcome::from(outcome.is_ok()),
    );
    outcome
}

// ---------------------------------------------------------------- assistants

/// Which assistants are on this machine, and which already know about the
/// server.
///
/// Deliberately tolerant of having no workspace. Every other command here
/// starts with `state.root()?`, which is right when the answer is about a
/// stack — but this one is about the machine, and refusing to list the editors
/// installed on it because no folder has been chosen yet would hide the pane
/// exactly when somebody is setting the app up for the first time. The root is
/// reported when there is one, because it goes into the registration.
#[tauri::command]
pub fn agents_status(state: State<'_, AppState>) -> Result<crate::agents::Status> {
    let root = state.root().ok().map(|r| r.display().to_string());
    Ok(crate::agents::status(root.as_deref()))
}

/// Write the server into one client's configuration file.
///
/// The three arguments after `client` are the whole security decision and all
/// three are passed from the UI rather than defaulted here — see
/// [`crate::grant`] for what each one bounds. `allow_writes` alone is still
/// the twelve tools it always was, including `stack_down`; `projects` cuts
/// that to the four a project bounds and hides every other project from the
/// reads as well; `minutes` ends it. The defaults in the pane are off, every
/// project and no limit, matching the server's own.
///
/// Audited, because this writes to a file outside the workspace and outside
/// this app's own directories — the same reason `/etc/hosts` is audited.
#[tauri::command(async)]
pub fn agents_install(
    state: State<'_, AppState>,
    client: String,
    allow_writes: bool,
    projects: Option<Vec<String>>,
    minutes: Option<u32>,
) -> Result<String> {
    let root = state.root().ok().map(|r| r.display().to_string());

    let mut grant = if allow_writes {
        crate::grant::Grant::everything()
    } else {
        crate::grant::Grant::read_only()
    };
    grant = grant.scoped_to(projects.unwrap_or_default());
    // A zero is "no limit" rather than "expired on arrival": a number input
    // that has been cleared reads as 0 on its way here, and a grant that is
    // over before the server starts is a registration nobody could debug.
    if let Some(minutes) = minutes.filter(|m| *m > 0) {
        grant = grant.lasting(std::time::Duration::from_secs(u64::from(minutes) * 60));
    }

    let outcome = crate::agents::install(&client, &grant, root.as_deref());

    crate::audit::record_with(
        "agent_install",
        &client,
        crate::audit::Outcome::from(outcome.is_ok()),
        // The grant is the detail worth having later: "an assistant could stop
        // the stack from this date" is answerable only if it was written down,
        // and now so is "which project, and until when".
        Some(grant.describe()),
    );
    outcome
}

// ------------------------------------------------------------------ AI rules

/// Which directory workspace rules are written into.
///
/// A project when one is named, the workspace root otherwise. The project is
/// looked up rather than joined, so a `name` of `../..` is a "no such project"
/// instead of a path outside the workspace — the rules writer creates
/// directories, which makes an unchecked name a way to write a file anywhere.
fn rules_dir(
    state: &State<'_, AppState>,
    project: Option<&str>,
) -> Result<Option<std::path::PathBuf>> {
    let Ok(root) = state.root() else {
        return Ok(None);
    };
    let Some(name) = project else {
        return Ok(Some(root));
    };

    if !workspace::is_safe_name(name) {
        return Err(Error::new(
            Code::InvalidInput,
            format!("\"{name}\" is not a valid project name"),
        ));
    }
    let dir = workspace::require_projects_root(&root)?.join(name);
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    Ok(Some(dir))
}

/// Which rules files exist, which carry our block and which carry an old one.
///
/// Tolerant of having no workspace for the same reason [`agents_status`] is:
/// the global half of the answer is about the machine, and the pane has to be
/// readable before a folder is chosen.
#[tauri::command]
pub fn rules_status(
    state: State<'_, AppState>,
    project: Option<String>,
) -> Result<Vec<crate::rules::TargetStatus>> {
    let dir = rules_dir(&state, project.as_deref())?;
    Ok(crate::rules::status(dir.as_deref()))
}

/// Write the rules into one file, keeping everything already in it.
///
/// Audited. This puts instructions into a file the user owns — one that is
/// usually committed and that every future session of that assistant reads —
/// which is the same bar `agent_install` clears.
#[tauri::command]
pub fn rules_apply(
    state: State<'_, AppState>,
    target: String,
    scope: String,
    project: Option<String>,
) -> Result<String> {
    let scope = crate::rules::Scope::parse(&scope)?;
    let dir = rules_dir(&state, project.as_deref())?;
    let outcome = crate::rules::apply(&target, scope, dir.as_deref());

    crate::audit::record_with(
        "rules_apply",
        &target,
        crate::audit::Outcome::from(outcome.is_ok()),
        // The path, because "which file gained instructions" is the question
        // somebody asks later and the target id alone does not answer it.
        outcome.as_ref().ok().cloned(),
    );
    outcome
}

/// Take the block back out. The rest of the file stays.
#[tauri::command]
pub fn rules_remove(
    state: State<'_, AppState>,
    target: String,
    scope: String,
    project: Option<String>,
) -> Result<String> {
    let scope = crate::rules::Scope::parse(&scope)?;
    let dir = rules_dir(&state, project.as_deref())?;
    crate::rules::remove(&target, scope, dir.as_deref())
}

// ------------------------------------------------------------------- tooling

/// The `PATH` directory, the links in it, the shell startup files, the tools.
///
/// Answers with no workspace, and that is the point rather than a tolerance:
/// putting `stackvo` on `PATH` is a thing somebody does *before* choosing a
/// folder, and a pane that needed one would be unreachable from the state it
/// exists to fix.
#[tauri::command]
pub async fn tooling_status() -> Result<crate::tooling::Status> {
    Ok(crate::tooling::status().await)
}

/// Link the two commands and write the `PATH` line into one shell's file.
///
/// Audited. This edits a startup file the user owns and puts a directory first
/// on their `PATH` — the same bar `rules_apply` clears, for a file that is read
/// by every shell they open rather than by one assistant.
#[tauri::command(async)]
pub fn tooling_path_apply(shell: String) -> Result<String> {
    let outcome = crate::tooling::path_apply(&shell);
    crate::audit::record_with(
        "tooling_path_apply",
        &shell,
        crate::audit::Outcome::from(outcome.is_ok()),
        // The path, because "which file was edited" is the question somebody
        // asks later and a shell id does not answer it.
        outcome.as_ref().ok().cloned(),
    );
    outcome
}

/// Take the line back out. The links stay — see `tooling::path_remove`.
#[tauri::command(async)]
pub fn tooling_path_remove(shell: String) -> Result<String> {
    crate::tooling::path_remove(&shell)
}

/// Fetch one host tool, verify it against the digest compiled into this build,
/// and install it.
///
/// Audited. It is the only command in this file that puts an executable on the
/// user's `PATH` from the network, which is exactly the event a trail is for.
#[tauri::command]
pub async fn tooling_install(tool: String) -> Result<String> {
    let outcome = crate::tooling::install(&tool).await;
    crate::audit::record_with(
        "tooling_install",
        &tool,
        crate::audit::Outcome::from(outcome.is_ok()),
        outcome.as_ref().ok().cloned(),
    );
    outcome
}

/// Remove the managed copy of one tool. A system copy is never touched.
#[tauri::command(async)]
pub fn tooling_remove(tool: String) -> Result<String> {
    crate::tooling::remove(&tool)
}

/// Take the server back out of one client's configuration file.
#[tauri::command(async)]
pub fn agents_remove(client: String) -> Result<String> {
    let outcome = crate::agents::uninstall(&client);
    crate::audit::record(
        "agent_remove",
        &client,
        crate::audit::Outcome::from(outcome.is_ok()),
    );
    outcome
}

// ---------------------------------------------------------------- system accent

/// The accent colour the user picked in System Settings.
///
/// Read rather than guessed so the app can match the rest of the desktop. macOS
/// stores the choice in the global preference domain; the value that names it is
/// `AppleHighlightColor`, whose last field is the accent's name — the leading
/// floats are the *selection* tint, a paler variant that would be unreadable as
/// a primary. The names map to the accent colours themselves.
///
/// Absent means "multicolour", which is macOS's default and resolves to blue.
///
/// Shelling out to `defaults` rather than linking AppKit: one process for a
/// value read a few times a session is cheaper than an Objective-C bridge in
/// the dependency tree, and it cannot panic inside someone else's runtime.
#[tauri::command(async)]
pub fn system_accent() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    {
        // The accent colours macOS itself draws with, keyed by the name it
        // writes into the preference.
        const ACCENTS: [(&str, &str); 8] = [
            ("Blue", "#007AFF"),
            ("Purple", "#A550A7"),
            ("Pink", "#F74F9E"),
            ("Red", "#FF5257"),
            ("Orange", "#F7821B"),
            ("Yellow", "#FFC600"),
            ("Green", "#62BA46"),
            ("Graphite", "#8C8C8C"),
        ];

        let output = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleHighlightColor"])
            .output();

        let name = match &output {
            Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .last()
                .unwrap_or("Blue")
                .to_string(),
            // Unset is not an error: it is the default multicolour accent.
            _ => "Blue".to_string(),
        };

        let hex = ACCENTS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, hex)| *hex)
            .unwrap_or("#007AFF");

        serde_json::json!({ "available": true, "name": name, "hex": hex })
    }

    // Windows has an accent colour too, but it lives in the registry and this
    // app is not built there yet; saying so beats returning a wrong blue.
    #[cfg(not(target_os = "macos"))]
    serde_json::json!({ "available": false, "name": null, "hex": null })
}

/// Is this build capable of verifying an update?
///
/// Tauri checks a bundle's signature against the public key compiled into the
/// app. With an empty `pubkey` there is nothing to check against, so every
/// update attempt fails — and it fails deep inside the plugin, with a message
/// about signatures that reads like a server problem rather than a build
/// problem. The UI needs to be able to say which one it is.
///
/// Read from the same file that gets compiled in, via `include_str!`, for the
/// reason `contracts.rs` does the same: a value parsed at runtime from
/// somewhere else could disagree with the one actually in the binary.
#[tauri::command]
pub fn updater_status() -> serde_json::Value {
    const CONF: &str = include_str!("../../tauri.conf.json");

    let conf: serde_json::Value = serde_json::from_str(CONF).unwrap_or(serde_json::Value::Null);
    let updater = conf
        .get("plugins")
        .and_then(|p| p.get("updater"))
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    let pubkey = updater
        .get("pubkey")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let endpoints = updater
        .get("endpoints")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    serde_json::json!({
        "configured": !pubkey.is_empty() && endpoints > 0,
        "hasPublicKey": !pubkey.is_empty(),
        "endpoints": endpoints,
    })
}

/// What this install would be offered, given a manifest.
///
/// Split from `updates_check` deliberately. That command is the *plugin's* —
/// it fetches, verifies a signature and installs — and it is still deferred.
/// This one answers the question the plugin cannot: whether this install should
/// be offered the release at all. Channel, staged wave, emergency pause and
/// explicit rollback are four things `tauri-plugin-updater` has no concept of,
/// and a caller that asked it to check anyway would install a recalled build.
///
/// Takes the manifest rather than fetching it, for the reason
/// [`crate::timeline::build`] takes its inputs: the decision is the logic, the
/// fetch is not, and a function that reached for the network would be
/// untestable in exactly the way that matters here — every branch below is a
/// branch somebody's install depends on.
#[tauri::command]
pub fn updater_offer(
    manifest: serde_json::Value,
    channel: Option<String>,
) -> Result<serde_json::Value> {
    let rollout: crate::channel::Rollout = serde_json::from_value(manifest).map_err(|e| {
        Error::new(
            Code::InvalidInput,
            format!("the update manifest could not be read: {e}"),
        )
    })?;

    let wanted = channel
        .as_deref()
        .and_then(crate::channel::Channel::parse)
        .unwrap_or_default();

    let install = crate::channel::install_id();
    let current = env!("CARGO_PKG_VERSION");
    let offer = crate::channel::offer(&rollout, wanted, &install, current);

    Ok(serde_json::json!({
        "offer": offer,
        "channel": wanted,
        "currentVersion": current,
        // The bucket, so a person who did not get an update they expected can
        // check the arithmetic instead of guessing. The install id itself is
        // NOT returned: it is this machine's and has no reason to reach a
        // webview, let alone a log somebody pastes into an issue.
        "bucket": crate::channel::bucket(&install, &rollout.version),
    }))
}

/// Start the loopback API, and hand back the token once.
///
/// Off until somebody asks. Not because loopback is dangerous by itself, but
/// because a listener nobody knows about is a listener nobody turns off — and
/// the honest default for a surface that answers questions about somebody's
/// workspace is that it is not answering them.
///
/// The token is returned **once**, to the caller that started it. It is never
/// written to disk and `websurface_status` does not carry it: a status call
/// that did would hand it to every later caller, and the first of those is the
/// surface itself.
///
/// Port 0 by default, so the OS picks. A fixed port is one something else on
/// this machine may already hold, and a surface that fails to start over a
/// collision is one people work around by choosing another fixed one.
#[tauri::command]
pub async fn websurface_start(port: Option<u16>) -> Result<serde_json::Value> {
    let bound = crate::websurface::start(port.unwrap_or(0)).await?;
    Ok(serde_json::json!({
        "address": bound.address,
        "token": bound.token,
        "tools": bound.tools,
    }))
}

/// Is the loopback API up, and where?
///
/// Deliberately not the token. See `websurface_start`.
#[tauri::command]
pub fn websurface_status() -> serde_json::Value {
    serde_json::json!({
        "running": crate::websurface::status().is_some(),
        "address": crate::websurface::status(),
        "tools": crate::websurface::tools(),
    })
}

/// Stop it. `false` when nothing was running.
#[tauri::command]
pub fn websurface_stop() -> bool {
    crate::websurface::stop()
}

/// The third-party licence notice this build was compiled with.
///
/// A command rather than a file the front end fetches, for the same reason
/// `updater_status` reads `include_str!`'d configuration: a notice read at run
/// time from a path is a notice that can be absent, and an app that quietly
/// ships no attribution is the state the notice exists to end. What this
/// returns is the text in the binary or nothing at all — there is no third
/// outcome. [`crate::licences`] carries the rest of the reasoning.
#[tauri::command]
pub fn licences_notice() -> &'static str {
    crate::licences::NOTICE
}

/// The language the window should open in.
///
/// A command rather than letting the front end work it out from `prefs_get`:
/// the fallback is a reading of the operating system, which a webview cannot
/// do — `navigator.language` answers from the app bundle's localised
/// resources, and this app ships none.
#[tauri::command]
pub fn locale_get() -> String {
    crate::prefs::preferred_locale()
}

/// Every language pack installed on this machine.
///
/// Adding a language stops being a code change: a pack is one JSON file in the
/// app's config directory with the same shape as the shipped catalogue, and
/// this is how the settings pane finds it. A pack that does not parse is
/// **listed with its error** rather than skipped — a hand-edited file with a
/// trailing comma that simply vanishes from the picker is the worst failure
/// this could have.
#[tauri::command]
pub fn locale_packs() -> Vec<crate::locale::Pack> {
    crate::locale::packs()
}

/// One pack's messages, for the front end to merge over English.
#[tauri::command]
pub fn locale_pack_read(tag: String) -> Result<serde_json::Value> {
    crate::locale::read_pack(&tag)
}

/// Write a pack. Used by the settings pane's "start a translation", which
/// sends the English catalogue as the starting point.
///
/// The front end supplies the messages because the front end is where the
/// catalogue lives — asking Rust to produce a template would mean a second
/// copy of every string in this app, which is the duplication `trayLabels`
/// already exists to undo.
#[tauri::command]
pub fn locale_pack_write(tag: String, messages: serde_json::Value) -> Result<String> {
    crate::locale::write_pack(&tag, &messages)
}

#[tauri::command]
pub fn locale_pack_delete(tag: String) -> Result<()> {
    crate::locale::delete_pack(&tag)
}

/// Re-label the tray after a language change, so the setting takes effect
/// without a restart.
#[tauri::command]
pub fn tray_relabel(
    app: AppHandle,
    labels: Option<std::collections::BTreeMap<String, String>>,
) -> Result<()> {
    // Adopted before the redraw, not after: `relabel` reads the catalog while
    // it builds, so setting it afterwards would leave the menu one language
    // behind until the next call.
    crate::tray::set_labels(labels)?;
    crate::tray::relabel(&app);
    Ok(())
}

// ---------------------------------------------------------------- OS integration

/// Open a path in the user's editor.
///
/// Unlike `open_path` (which the frontend does through the opener plugin), this
/// needs real logic: find an editor, and fall back to the OS handler rather
/// than failing when there is none.
#[tauri::command(async)]
pub fn open_in_editor(state: State<'_, AppState>, path: String) -> Result<()> {
    let target = std::path::PathBuf::from(&path);
    if !target.exists() {
        return Err(Error::not_found(path));
    }

    // Confined to the workspace. The only caller passes a project directory, and
    // an editor is launched as a subprocess with this path as its argument —
    // there is no reason for the boundary to accept anything else, and "the
    // front end only ever sends good values" is not a boundary.
    let root = state.root()?;
    let (Ok(resolved), Ok(root)) = (target.canonicalize(), root.canonicalize()) else {
        return Err(Error::new(
            Code::IoError,
            format!("could not resolve {}", target.display()),
        ));
    };
    if !resolved.starts_with(&root) {
        return Err(Error::new(
            Code::InvalidInput,
            "refusing to open a path outside the StackVo directory",
        )
        .with_hint(crate::hints::ONLY_PROJECT_FOLDERS));
    }

    // An explicit preference wins; otherwise walk the catalogue in order. Both
    // paths go through `resolve_editor`, so an editor installed only as a macOS
    // bundle is launchable either way — spawning the launcher blindly, as this
    // used to, reports "no editor found" on a machine that has one.
    let configured = crate::prefs::string("editorCommand");
    let custom = crate::prefs::string("editorCustom");

    let ids: Vec<String> = match configured {
        Some(id) => vec![id],
        // `Other…` is skipped here on purpose. The walk exists for the case
        // where nobody has chosen anything, and a command line stored under a
        // choice that was never made is not a detection result — starting it
        // would be this app running something the user did not ask it to.
        None => crate::apps::editors()
            .into_iter()
            .filter(|a| a.available && a.id != crate::apps::CUSTOM)
            .map(|a| a.id)
            .collect(),
    };

    for id in ids {
        let Some(launch) = crate::apps::resolve_editor(&id, custom.as_deref()) else {
            continue;
        };
        if launch.spawn_with(target.as_os_str()) {
            return Ok(());
        }
    }

    Err(Error::new(Code::NotFound, "No editor found.").with_hint(crate::hints::CHOOSE_AN_EDITOR))
}

/// Ask the OS for a folder.
///
/// `(async)` is load-bearing, and its absence is what froze the window. Tauri
/// runs a *synchronous* command on the main thread — there is no command
/// threadpool for one, which is what the note here used to claim. On macOS the
/// panel itself must run on the main thread too, so `blocking_pick_folder`
/// schedules it there and blocks the caller until it closes: called from the
/// main thread, that is the main thread waiting for work only the main thread
/// can do. The panel still appeared, because AppKit runs it on a nested run
/// loop, and everything behind it stopped drawing for as long as it was open.
///
/// The attribute moves the body onto a blocking task, which is the arrangement
/// the plugin documents: block a worker, leave the main thread to draw the
/// window and run the panel.
#[tauri::command(async)]
pub fn workspace_pick(
    app: AppHandle,
    state: State<'_, AppState>,
    watcher: State<'_, crate::watcher::Handle>,
) -> Result<Option<Workspace>> {
    use tauri_plugin_dialog::DialogExt;

    let picked = app.dialog().file().blocking_pick_folder();

    let Some(folder) = picked else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|e| Error::new(Code::IoError, format!("could not resolve the folder: {e}")))?;

    let ws = workspace::set_projects(&path)?;
    *recover(&state.workspace) = ws.clone();
    watcher.retarget(&app_events::watcher_reporter(&app), ws.require_root().ok());
    Ok(Some(ws))
}

#[cfg(test)]
mod prefs_tests {
    use super::*;

    /// The key the startup reads is the key the defaults write.
    ///
    /// Two spellings of one preference would be a beta switch that saves under
    /// one name and is read under another — a setting that silently does
    /// nothing, which is the failure `channel.rs` exists to refuse.
    #[test]
    fn the_update_channel_default_is_stable_under_the_key_the_startup_reads() {
        let defaults = crate::prefs::defaults();
        assert_eq!(defaults[crate::channel::PREFERENCE], "stable");
        assert_eq!(
            crate::channel::Channel::parse(defaults[crate::channel::PREFERENCE].as_str().unwrap()),
            Some(crate::channel::Channel::Stable)
        );
    }

    /// The failure this guards: two settings changed at once, one silently lost.
    ///
    /// Exercised through the real merge-and-write path rather than a copy of it,
    /// so the lock being removed actually breaks the test.
    #[test]
    fn concurrent_preference_writes_do_not_lose_each_other() {
        // crate::prefs::path() is a single fixed location per user, so this test writes
        // where the app writes. It restores whatever was there.
        let path = match crate::prefs::path() {
            Ok(p) => p,
            Err(_) => return,
        };
        let original = std::fs::read_to_string(&path).ok();

        let _ = prefs_set(serde_json::json!({
            "theme": "system", "locale": null, "editorCommand": null
        }));

        let keys = ["theme", "locale", "editorCommand", "notifyOnBuild"];
        let values = [
            serde_json::json!("dark"),
            serde_json::json!("tr"),
            serde_json::json!("code"),
            serde_json::json!(false),
        ];

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(keys.len()));
        let handles: Vec<_> = keys
            .iter()
            .zip(values.iter())
            .map(|(k, v)| {
                let (k, v) = ((*k).to_string(), v.clone());
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    prefs_set(serde_json::json!({ k: v })).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }

        let after = prefs_get().unwrap();
        assert_eq!(after["theme"], "dark");
        assert_eq!(after["locale"], "tr");
        assert_eq!(after["editorCommand"], "code");
        assert_eq!(after["notifyOnBuild"], false);

        match original {
            Some(text) => std::fs::write(&path, text).unwrap(),
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}
