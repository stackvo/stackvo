//! The IPC surface — see `contracts/ipc.json`.
//!
//! Every command returns `Result<T, Error>`. On success the payload crosses the
//! boundary directly; there is no `{ success, data }` envelope and therefore no
//! way to express the old "HTTP 200 with success:false" ambiguity.
//!
//! One module, in files by subject: each submodule holds the commands for one
//! thing the window manages, with the private helpers only they call and the
//! tests of both. `pub use` lifts every command back to `commands::name`, the
//! path `lib.rs`'s `generate_handler!` and the CLI, the MCP server and the tray
//! call it by, so a command's path does not say which file it lives in. A
//! helper two or more submodules call lives here, below the list, private —
//! a submodule sees its parent's private items through `use super::*`.

use crate::app_events;
use crate::applog;
use crate::certs;
use crate::config::Env;
use crate::connect;
use crate::contracts::env_schema;
use crate::db;
use crate::detect;
use crate::engine::{self, EngineStatus, SystemResources};
use crate::env_writer;
use crate::error::{Code, Error, Result};
use crate::events::{self, Lifecycle, SubjectEvent};
use crate::hosts;
use crate::inventory::{
    build_catalog, list_projects, list_services, Catalog, DeclaredPort, Project, Service,
};
use crate::mail;
use crate::manifest::{self, Manifest};
use crate::pty::{self, PtyTarget};
use crate::runner;
use crate::state::{recover, AppState};
use crate::stats::HostStats;
use crate::workspace::{self, Workspace};
use crate::xdebug;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use tauri::{AppHandle, State};

// Projects: their lifecycle, manifest, hooks, adoption, scaffolding, deletion.
mod project;
pub use project::*;

// A project's branches checked out side by side.
mod worktree;
pub use worktree::*;

// Service instances and the services a project declares.
mod instance;
pub use instance::*;

// The package market, its overrides and package authoring.
mod market;
pub use market::*;

// What gets generated: compose, the generator, `.env`, the catalogue,
// templates, migration and presets.
mod stack;
pub use stack::*;

// Names and reachability: DNS, hosts, certificates, LAN, tunnels, the landing
// page, routes and egress.
mod network;
pub use network::*;

// PHP tooling: SPX, the debug bridge, the profiler, Xdebug and the IDE,
// php.ini, the performance layer, Octane, Dusk, request capture and replay.
mod php;
pub use php::*;

// Data: databases, the query log, snapshots, moving a database, mail.
mod data;
pub use data::*;

// Processes: workers, the scheduler, supervisord, quick commands, the REPL,
// the dev server and terminals.
mod processes;
pub use processes::*;

// Providers, imports from rival tools, Stripe, OAuth and devcontainer export.
mod providers;
pub use providers::*;

// Production images: release builds and pushes.
mod release;
pub use release::*;

// Looking at the machine: logs, stats, usage, containers, the doctor,
// preflight, diagnostics, crash reports, audit, policy, leaks, bisect, deps.
mod observe;
pub use observe::*;

// The app itself: workspace, preferences, locale, tray, window, updater,
// system accent, OS integration, secrets, assistants and tooling, the web
// surface, QR.
mod app;
pub use app::*;

// ================================================================ shared helpers

/// Copy what a restore is about to replace, and keep the last few.
///
/// **A failure here stops the restore**, and that is the whole of it: the
/// caller asked for a net, so doing the irreversible thing without one would be
/// answering a different question than the one they answered. The error names
/// what failed, and unticking the box is the way past it.
///
/// The lock is taken and released here rather than held across the restore.
/// `db_operation` acquires the same key, so holding it would deadlock against
/// the operation this exists to protect — and the gap between the two is not a
/// race worth guarding: the only thing that could slip in is another operation
/// on the same database, which is the user doing two things at once.
async fn safety_snapshot(state: &State<'_, AppState>, service: &str) -> Result<()> {
    let root = state.root()?;
    let name = crate::snapshot::safety_name(&crate::snapshot::stamp(std::time::SystemTime::now()));
    let path = crate::snapshot::path_for(&root, service, &name)?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;
    }

    {
        let _busy = state.inflight.acquire(format!("db:{service}"))?;
        crate::db::dump(&root, service, &path, |_| {}).await?;
    }

    // Pruned here rather than by the scheduler, because the schedule defaults
    // to Off and a net that only tidies up when a feature nobody switched on
    // runs is a disk that fills.
    for stale in crate::snapshot::expired_safety(
        &crate::snapshot::list(&root),
        service,
        crate::snapshot::SAFETY_KEEP,
    ) {
        let _ = crate::snapshot::remove(&root, service, &stale);
    }

    crate::audit::record_with(
        "db_safety_snapshot",
        service,
        crate::audit::Outcome::Ok,
        Some(name),
    );
    Ok(())
}

/// Make a new project's domain resolve, the moment the project exists.
///
/// The counterpart of `sync_service_host`, and the same argument: routing was
/// written and the container was ready, but the name went nowhere, so the
/// browser answered `ERR_NAME_NOT_RESOLVED` for a project the app had just
/// reported as created. Everything else creation needs — the Dockerfile, the
/// compose entry, the Traefik labels — is generated in-process; this was the
/// one step left to the README.
///
/// Only when the line is actually missing. Every hosts write shows the system's
/// authentication prompt, and asking for a password to write something already
/// there is the kind of prompt people learn to click through.
///
/// Never fatal, and deliberately not part of the create transaction: the
/// project is on disk and generated either way, a rollback here would delete
/// work over a file the user can also fix from the Domains pane, and refusing
/// the password prompt is a choice, not a failure.
async fn sync_project_host(app: &AppHandle, manifest: &Manifest) {
    sync_hosts_for(app, wanted_hosts(manifest)).await;
}

/// Every name one project answers on that a hosts file can carry.
fn wanted_hosts(manifest: &Manifest) -> Vec<String> {
    manifest
        .domain
        .iter()
        .cloned()
        .chain(
            manifest
                .extra_hostnames()
                .into_iter()
                .filter(|a| crate::manifest::resolves_through_hosts(a)),
        )
        .filter(|d| hosts::is_valid_domain(d))
        .collect()
}

/// Write whichever of `wanted` the hosts file does not have yet — in one write.
///
/// One elevation prompt for all of them rather than one per name: a project
/// with three tenant subdomains asking three times for the same password is a
/// project people stop adding subdomains to.
///
/// Split out of [`sync_project_host`] for `project_adopt_many`. That comment
/// was right and its scope was one project too small: adopting twelve folders
/// as twelve calls asked for the password twelve times, which is the same
/// mistake one level up. The batch collects every name first and arrives here
/// once.
async fn sync_hosts_for(app: &AppHandle, wanted: Vec<String>) {
    // Deduplicated, because the batch concatenates several projects' names and
    // two of them may declare the same alias. `hosts::apply` writes what it is
    // given, so a repeat here is a repeated line in `/etc/hosts`.
    let mut seen = std::collections::BTreeSet::new();
    let wanted: Vec<String> = wanted
        .into_iter()
        .filter(|d| seen.insert(d.clone()))
        .collect();

    let configured = hosts::status_for(&wanted);
    let missing: Vec<String> = wanted
        .into_iter()
        .filter(|d| !configured.iter().any(|e| &e.domain == d && e.configured))
        .collect();

    if missing.is_empty() {
        return;
    }

    match hosts::apply(&missing, &[]) {
        Ok(plan) => app_events::emit(
            app,
            "hosts:changed",
            serde_json::json!({ "added": plan.add, "removed": plan.remove }),
        ),
        Err(e) => {
            tracing::warn!(error = %e.message, "hosts entries not written")
        }
    }
}

/// Make the certificate describe the workspace as it is now.
///
/// Called after a project appears and after one goes away, because both change
/// the answer. A new domain that resolves and routes but is not on the
/// certificate is a full-page browser interstitial, and the fix was a trip to
/// Settings → Certificates to press Reissue — a step the app knew was needed
/// the moment the manifest was written, and made the user discover. A deleted
/// project leaves the opposite: a name the certificate still vouches for that
/// nothing serves.
///
/// `certs::plan` already answers "does this need reissuing" — new names, stale
/// names, expired, missing — so this asks it rather than deciding again. When
/// nothing changed, nothing runs: every reissue rewrites the key pair and makes
/// Traefik reread it, and the common case (`shop.<suffix>`, already inside the
/// wildcard) changes nothing at all.
///
/// `install_ca: false`, deliberately. Issuing writes inside the workspace and
/// needs nothing; installing the CA touches four system trust stores and can
/// raise an authentication prompt, which is a once-per-machine setup step the
/// requirements gate owns and not something to spring on someone who pressed
/// Create. Never fatal for the same reason as the hosts entry.
async fn sync_certificate(app: &AppHandle, state: &AppState, root: &std::path::Path) {
    // The same guard `cert_apply` takes, for the same reason: two reissues at
    // once write one pair of files from two argument lists. A reissue already
    // running is not worth queueing behind — the Certificates pane reports
    // whatever it leaves behind.
    let Ok(_busy) = state.inflight.acquire("certs") else {
        tracing::warn!("a reissue was already running; certificate left alone");
        return;
    };

    match certs::plan(root, false).await {
        Ok(plan) if !plan.changed => return,
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(error = %e.message, "certificate not reissued");
            return;
        }
    }

    match certs::apply(root, false).await {
        Ok(plan) => app_events::emit(
            app,
            "certs:changed",
            serde_json::json!({ "added": plan.add, "removed": plan.remove }),
        ),
        Err(e) => tracing::warn!(error = %e.message, "certificate not reissued"),
    }
}

/// Both lock files, and which packages the project itself asks for.
///
/// One reader for the two commands above, so the set that is reported and the
/// set that is queried cannot come apart — a report saying four hundred and a
/// query asking about three hundred would be worse than either alone.
fn read_dependencies(
    root: &std::path::Path,
    name: &str,
) -> Result<(Vec<String>, Vec<crate::deps::Dep>)> {
    let dir = workspace::require_projects_root(root)?.join(name);
    let read = |file: &str| std::fs::read_to_string(dir.join(file)).ok();

    let mut locks = Vec::new();
    let mut deps = Vec::new();

    if let Some(lock) = read("composer.lock") {
        let direct =
            crate::deps::direct_from_composer_json(&read("composer.json").unwrap_or_default());
        deps.extend(crate::deps::parse_composer_lock(&lock, &direct));
        locks.push("composer.lock".to_string());
    }

    if let Some(lock) = read("package-lock.json") {
        let direct =
            crate::deps::direct_from_package_json(&read("package.json").unwrap_or_default());
        deps.extend(crate::deps::parse_package_lock(&lock, &direct));
        locks.push("package-lock.json".to_string());
    }

    Ok((locks, deps))
}

/// Every container this project owns: the web one, its worker sidecars, and a
/// tunnel if one was ever opened.
///
/// Stop-only was the old behaviour, and a stopped container is still a name
/// Docker will refuse to reuse, still a row in `docker ps -a`, and still the
/// thing that makes recreating a project under the same name fail.
async fn remove_project_containers(name: &str) {
    let mut ids = vec![
        name.to_string(),
        crate::tunnel::container_id(name),
        // The tunnel's guard, if authentication was ever switched on. It
        // outlives the tunnel by design — it is started before the sidecar and
        // removed with it — so a project deleted while one is up would leave an
        // nginx container holding a name and a password for a project that no
        // longer exists.
        crate::tunnelid::guard_id(name),
    ];
    ids.extend(
        crate::worker::Kind::ALL
            .iter()
            .map(|kind| crate::worker::container_id(name, *kind)),
    );

    for id in ids {
        if let Err(e) = engine::remove_container(&id).await {
            tracing::warn!(container = %id, error = %e.message, "container not removed");
        }
    }
}

/// Take a deleted project's name back out of `/etc/hosts`.
///
/// The mirror of `sync_project_host`, and it inherits that function's one hard
/// rule from `sync_service_host`: only lines StackVo wrote come back out. A
/// line somebody added by hand stays, even for a project being deleted — a
/// tool that removes entries it did not write is a tool nobody trusts with
/// that file again.
async fn drop_project_host(app: &AppHandle, manifest: &Manifest) {
    let managed = hosts::mapped_domains().1;

    // Every name that was written for this project, not just the main one:
    // deleting a project and leaving its three tenant subdomains behind is how
    // a hosts file fills up with names for directories that are gone.
    let remove: Vec<String> = manifest
        .domain
        .iter()
        .cloned()
        .chain(manifest.extra_hostnames())
        .filter(|d| hosts::is_valid_domain(d))
        .filter(|d| managed.contains(&d.to_ascii_lowercase()))
        .collect();

    if remove.is_empty() {
        return;
    }

    match hosts::apply(&[], &remove) {
        Ok(plan) => app_events::emit(
            app,
            "hosts:changed",
            serde_json::json!({ "added": plan.add, "removed": plan.remove }),
        ),
        Err(e) => {
            tracing::warn!(error = %e.message, "hosts entries not removed")
        }
    }
}

/// `remove_dir_all`, retried when the tree gains an entry while it is emptied.
///
/// Reported as `Directory not empty (os error 66)` deleting a project nothing
/// was running. `remove_dir_all` reads a directory, unlinks what it read, then
/// `rmdir`s it — and anything that writes into that directory in between makes
/// the final `rmdir` fail. On macOS the usual author is Finder putting
/// `.DS_Store` back into a folder it has open; an editor's swap file and an
/// indexer do the same thing. Nothing is wrong with the deletion, it simply
/// lost a race, and the second pass finds the directory almost empty.
///
/// Bounded, and only for the two errors that are actually races. A permission
/// error — a `storage/` tree a container wrote as root, say — is a real refusal
/// and is reported on the first attempt rather than three seconds later.
async fn remove_project_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::io::ErrorKind;
    const ATTEMPTS: u32 = 3;

    for attempt in 1..=ATTEMPTS {
        // A whole project tree, so off the async workers.
        let owned = dir.to_path_buf();
        let removed = tauri::async_runtime::spawn_blocking(move || std::fs::remove_dir_all(owned))
            .await
            .map_err(std::io::Error::other)?;
        let error = match removed {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };

        let racy = matches!(
            error.kind(),
            ErrorKind::DirectoryNotEmpty | ErrorKind::ResourceBusy
        );
        if attempt == ATTEMPTS || !racy {
            return Err(error);
        }

        tracing::warn!(
            dir = %dir.display(),
            attempt,
            error = %error,
            "the project directory gained an entry while it was being removed; retrying"
        );
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    unreachable!("the loop returns on the last attempt")
}

async fn bulk(app: &AppHandle, phase: Lifecycle) -> Result<Vec<String>> {
    let containers = engine::stackvo_containers().await?;
    let mut touched = Vec::new();
    let mut failed = Vec::new();

    for (id, info) in containers {
        // Skip work that would be a no-op anyway.
        let needed = match phase.pending {
            "starting" => !info.running,
            "stopping" => info.running,
            _ => true,
        };
        if !needed {
            continue;
        }

        let result = match phase.pending {
            "starting" => engine::start_container(&id).await,
            "stopping" => engine::stop_container(&id).await,
            _ => engine::restart_container(&id).await,
        };

        match result {
            Ok(()) => {
                app_events::emit(
                    app,
                    &format!("service:{}", phase.done),
                    SubjectEvent::service(&id).running(phase.running_after),
                );
                touched.push(id);
            }
            Err(e) => {
                tracing::warn!(container = %id, error = %e.message, "bulk action failed");
                failed.push(id);
            }
        }
    }

    // Named after the sweep rather than at the first one: a container that
    // would not stop is not a reason to leave the rest running. But it is
    // reported — answering `Ok` with a shorter list left the toolbar looking
    // as though nothing had happened and nothing to say why.
    if !failed.is_empty() {
        failed.sort();
        return Err(Error::new(
            Code::Conflict,
            format!(
                "{} of {} containers could not be {}: {}",
                failed.len(),
                failed.len() + touched.len(),
                phase.done,
                failed.join(", ")
            ),
        ));
    }

    Ok(touched)
}

/// The window's way of regenerating as one step of a larger command: the
/// shared body in [`crate::ops::generate`], reporting to the window.
async fn generate(
    app: &AppHandle,
    root: &std::path::Path,
    operation_id: &str,
    scope: &str,
) -> Result<()> {
    crate::ops::generate(&app_events::sink(app), root, operation_id, scope)
        .await
        .map(|_| ())
}

/// The command layer's source, as one text: every file of `commands/`,
/// `mod.rs` first.
///
/// For the tests that read the layer's own source. Read when the test runs
/// rather than with `include_str!`, which names one file: a file added to the
/// directory is read without anybody remembering to add it to a list.
#[cfg(test)]
pub(crate) fn layer_source() -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("src/commands is readable")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort_by_key(|p| (p.file_name().is_none_or(|n| n != "mod.rs"), p.clone()));
    files
        .iter()
        .map(|file| std::fs::read_to_string(file).expect("a command file is readable") + "\n")
        .collect()
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    /// A poisoned lock still hands over the data, and the write lands.
    ///
    /// Written against a real poisoning rather than a simulated one: a thread
    /// panics while holding the guard, which is the only way the standard
    /// library sets the flag. The nine call sites this replaced would each have
    /// taken the `else` branch here and returned having done nothing.
    #[test]
    fn a_poisoned_lock_is_recovered_rather_than_skipped() {
        let lock = std::sync::Arc::new(Mutex::new(vec!["before"]));

        let poisoner = std::sync::Arc::clone(&lock);
        let died = std::thread::spawn(move || {
            let _guard = poisoner.lock().unwrap();
            panic!("while holding the lock");
        })
        .join();
        assert!(died.is_err(), "the thread was supposed to panic");
        assert!(
            lock.is_poisoned(),
            "a panic under the guard poisons the lock"
        );

        recover(&lock).push("after");

        assert_eq!(
            *recover(&lock),
            vec!["before", "after"],
            "the value survives the poisoning and the write is applied"
        );
    }

    /// The silent pattern does not come back.
    ///
    /// `if let Ok(mut x) = …lock()` compiles, reads as handling, and does
    /// nothing on the one path it exists for. It survived ten months and 556
    /// tests precisely because a skipped cache write and a skipped registry
    /// insert both look exactly like success from the outside — there is no
    /// observable behaviour for a test to assert on. So the gate is on the
    /// source: the command layer locks through `recover` or it does not lock.
    #[test]
    fn no_lock_in_this_file_is_taken_by_the_silently_skipping_pattern() {
        // The window's state, its locks and the background jobs that take them
        // left this file for `state.rs` and `background.rs`; the rule went with
        // them rather than staying behind to guard a file that no longer has
        // most of the locks.
        let layer = super::layer_source();
        for (file, source) in [
            ("the command layer", layer.as_str()),
            ("state.rs", include_str!("../state.rs")),
            ("background.rs", include_str!("../background.rs")),
        ] {
            assert_no_skipped_lock(file, source);
        }
    }

    fn assert_no_skipped_lock(file: &str, source: &str) {
        // Everything but the `#[cfg(test)]` items. The test modules deliberately
        // poison a mutex by hand, and a scanner that reads its own source finds
        // its own search string. Each skipped item runs from its attribute to the
        // first closing brace back at the left margin, which rustfmt guarantees
        // is the item's own. Splitting at the first attribute instead skipped
        // everything after a test helper near the top of the file.
        let mut in_test_item = false;
        let production: Vec<(usize, &str)> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| {
                if line.starts_with("#[cfg(test)]") {
                    in_test_item = true;
                } else if in_test_item && line.starts_with('}') {
                    in_test_item = false;
                    return false;
                }
                !in_test_item
            })
            .collect();
        assert!(
            production.len() > source.lines().count() / 2,
            "the scan should cover most of {file}"
        );

        let offenders: Vec<_> = production
            .into_iter()
            .filter(|(_, line)| line.contains(".lock()"))
            // `recover`'s own body, and the doc comment naming the pattern it
            // replaced. The async `generate_lock` is a Tokio mutex, which has no
            // poisoning to skip.
            .filter(|(_, line)| !line.trim_start().starts_with("///"))
            .filter(|(_, line)| !line.contains("unwrap_or_else"))
            .filter(|(_, line)| !line.contains(".await"))
            .map(|(i, line)| format!("  line {}: {}", i + 1, line.trim()))
            .collect();

        assert!(
            offenders.is_empty(),
            "these in {file} take a std Mutex without going through `recover`:\n{}",
            offenders.join("\n")
        );
    }
}

#[cfg(test)]
mod tests {
    /// A command that waits for a person must not wait on the main thread.
    ///
    /// Tauri runs a synchronous command on the main thread; only `async fn` or
    /// `#[tauri::command(async)]` moves it off. Two commands here blocked there
    /// on something only a human could finish — the folder panel and the
    /// administrator prompt — and both froze the window for exactly as long as
    /// the person took. `workspace_pick` even carried a comment asserting the
    /// opposite ("Tauri's command threadpool is already off it"), which is why
    /// this is a test rather than a note: the belief was written down, and it
    /// was wrong.
    ///
    /// Reads the source because the property is about the attribute, and the
    /// attribute is invisible to anything else. The same trick `tray.rs` is
    /// checked with in `app-shell.spec.js`.
    #[test]
    fn a_command_that_waits_for_a_person_is_not_on_the_main_thread() {
        let source = crate::commands::layer_source();

        // Calls that do not return until somebody has clicked, typed or
        // dismissed something. Not "slow" calls — slow is a different problem
        // with a different fix, and listing them here would make this test a
        // performance opinion instead of a correctness one.
        const WAITS_FOR_A_PERSON: [&str; 3] = [
            "blocking_pick_folder",
            "blocking_pick_file",
            // Elevation: `osascript … with administrator privileges` on macOS,
            // `pkexec` on Linux. Both put up a password prompt and block.
            "hosts::apply(",
        ];

        let mut offenders = Vec::new();

        for block in source.split("#[tauri::command").skip(1) {
            let Some((attribute, rest)) = block.split_once('\n') else {
                continue;
            };
            // `(async)]` — anything else on that line is a plain command.
            let off_main_thread =
                attribute.contains("(async)") || rest.trim_start().starts_with("pub async fn");

            let Some(name) = rest
                .split_once("fn ")
                .and_then(|(_, after)| after.split_once('('))
                .map(|(n, _)| n.trim())
            else {
                continue;
            };

            // Two things end up in a segment that are not part of its body, and
            // both were found by this test reporting `open_in_editor` for a
            // call it does not make.
            //
            // The next command's doc comment: it sits *before* the attribute
            // that terminates the segment, so prose about `blocking_pick_folder`
            // lands in the previous command. Comments are dropped, which is
            // right regardless — a call named in a sentence is not a call.
            //
            // And the test module, which trails the last command and holds the
            // list below as string literals.
            let body: String = block
                .split("\n#[cfg(test)]")
                .next()
                .unwrap_or(block)
                .lines()
                .map(|line| match line.find("//") {
                    Some(at) => &line[..at],
                    None => line,
                })
                .collect::<Vec<_>>()
                .join("\n");

            for call in WAITS_FOR_A_PERSON {
                if body.contains(call) && !off_main_thread {
                    offenders.push(format!("{name} calls {call}"));
                }
            }
        }

        assert!(
            offenders.is_empty(),
            "these block the main thread until a person acts — mark them \
             #[tauri::command(async)]: {offenders:?}"
        );

        // A guard over an empty set passes for the wrong reason, and this one
        // greps for strings that a refactor could rename out from under it.
        let seen = WAITS_FOR_A_PERSON
            .iter()
            .filter(|call| source.contains(*call))
            .count();
        assert!(
            seen >= 2,
            "expected to be checking real calls, matched {seen} of the list"
        );
    }
}
