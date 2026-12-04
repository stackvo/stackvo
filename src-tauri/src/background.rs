//! The app's unattended work: what runs on a timer, or on a thread, for as long
//! as the window process lives.
//!
//! Entry band. These hold the `AppHandle` because they are the app — started
//! once from `lib.rs`'s setup, reading the window's [`AppState`] and posting to
//! the window. What each of them *does* is a call into a module below: the
//! supervisor sweep, the engine's event stream, the snapshot schedule, the
//! stats sampler, the DNS responder. They used to be helpers in `commands.rs`
//! that no command called.

use crate::app_events;
use crate::engine;
use crate::state::{recover, AppState};
use tauri::{AppHandle, Manager};

/// Start every background job. Called once, from the setup in `lib.rs`.
pub fn spawn_background_jobs(handle: &AppHandle) {
    // The one background loop the supervisor pane has, and it is here rather
    // than in a screen because that is the whole point of it: a notification
    // matters when nobody is looking, and a poll that only runs while its page
    // is open can only tell somebody what is already in front of them. It
    // watches the servers that asked to be watched and nothing else.
    let supervisor_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let sink = app_events::sink(&supervisor_handle);
        loop {
            tokio::time::sleep(crate::supervisor::WATCH_INTERVAL).await;
            let state = supervisor_handle.state::<AppState>();
            let swept = match state.root() {
                Ok(root) => {
                    crate::supervisor::sweep(
                        &sink,
                        &root,
                        &state.supervisor_watch,
                        &state.supervisor_alarms,
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            if let Err(e) = swept {
                // A workspace that has moved, or an engine that is not there.
                // Logged rather than raised: this is a background loop, and
                // there is no caller to hand an error to.
                tracing::debug!("supervisor watch: {}", e.message);
            }
        }
    });

    // Answer for this workspace's names, if the machine is already asking us
    // for them.
    //
    // On its own thread rather than inline: the sockets bind in microseconds,
    // but the check in front of them reads a file — and on Windows asks the
    // NRPT, which spawns PowerShell — and none of that belongs in front of the
    // first frame.
    let dns_handle = handle.clone();
    std::thread::spawn(move || start_dns_if_configured(&dns_handle.state::<AppState>()));

    // Scheduled database snapshots.
    //
    // A five-minute tick rather than a timer set to the interval: the machine
    // sleeps, and a `sleep(24h)` started before the lid closed fires a day
    // late. Each tick asks when the last automatic snapshot was taken and
    // compares it with the clock, so a laptop that was shut for three days owes
    // one snapshot rather than three.
    //
    // Does nothing at all unless a schedule has been chosen, which is the
    // default — see `snapshot_settings`.
    let backup_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            // Before the first check, not after: the app has just started, the
            // engine may not be up yet, and a dump racing the stack's own boot
            // is a failed one.
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            run_due_snapshots(&backup_handle).await;
        }
    });

    // Slow tray refresh. Deliberately lazy: this is a glanceable summary, not a
    // dashboard, and hammering the daemon from a background timer would be
    // rude.
    let tray_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            crate::tray::refresh(tray_handle.clone()).await;
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        }
    });

    // Push, not poll. The engine broadcasts container transitions and its own
    // availability; listening beats refetching on a timer, and it is what lets
    // the UI react to a container dying on its own.
    let events_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let mut last_reachable: Option<bool> = None;
        loop {
            let status = engine::status().await;
            if last_reachable != Some(status.reachable) {
                last_reachable = Some(status.reachable);
                // "Docker was down at 14:02 and back at 14:05" answers most of
                // the reports that arrive as "it stopped working".
                tracing::info!(
                    reachable = status.reachable,
                    socket = ?status.socket_path,
                    error = ?status.error,
                    "engine reachability changed"
                );
                app_events::emit(&events_handle, "engine:status_changed", status.clone());
            }

            if status.reachable {
                let emitter = events_handle.clone();
                // Returns when the connection drops — normal on a Docker
                // restart, so we simply reconnect below.
                let _ = engine::watch_container_events(move |name, action, running| {
                    let id = name
                        .strip_prefix(engine::CONTAINER_PREFIX)
                        .unwrap_or(&name)
                        .to_string();
                    app_events::emit(
                        &emitter,
                        "container:state_changed",
                        serde_json::json!({
                            "name": name, "id": id,
                            "state": action, "running": running
                        }),
                    );
                })
                .await;
            }

            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    });

    // Per-container history, so a freshly opened detail view has a sparkline
    // instead of a single point. The web UI sampled this too, but kept it in
    // the dashboard container, so it died on restart.
    //
    // The interval follows the window: nobody is reading a sparkline that is
    // not on screen, and this was the app's only unattended recurring call to
    // the daemon. See `stats_sample_interval` for why it slows down rather than
    // stopping.
    let stats_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            sample_container_stats(&stats_handle).await;

            // A window that cannot be asked is treated as visible. The failure
            // mode of guessing the other way is a sparkline that quietly
            // samples five times too slowly for the life of the process, which
            // nothing would report.
            let visible = stats_handle
                .get_webview_window(crate::MAIN_WINDOW)
                .map(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false))
                .unwrap_or(true);

            tokio::time::sleep(stats_sample_interval(visible)).await;
        }
    });
}

/// Answer for this workspace's names at launch, when the machine already asks.
///
/// The gap this closes was the whole feature's worst failure: somebody switches
/// local DNS on, quits the app, and every project domain stops resolving —
/// because the machine is still pointed at a port nothing is bound to, and the
/// only way back is a switch in a settings pane they have no reason to visit.
///
/// The condition is read off the machine rather than out of a preference file.
/// A resolver file that names us *is* the record that this was turned on, and
/// it cannot drift from what the machine actually does the way a second copy in
/// a settings file would.
fn start_dns_if_configured(state: &AppState) {
    let suffix = crate::state::dns_suffix(state);
    if !crate::dns::configured(&suffix) {
        return;
    }
    match crate::state::start_responder(state, &suffix) {
        Ok(()) => tracing::info!(suffix = %suffix, "answering for this workspace's names"),
        // Not fatal and not a dialog: the machine is pointed at a port
        // something else holds, which the DNS pane reports in words when it is
        // opened. Failing the whole launch over it would be worse.
        Err(e) => tracing::warn!(error = %e.message, "the DNS responder did not start"),
    }
}

/// The scheduler's one tick: take what is due, then prune what has expired.
///
/// Runs from a background loop and never from a command. Everything it can fail
/// at is a reason to do nothing rather than to report: the engine is down, the
/// database is not running, the workspace has moved. A backup feature that
/// raises a dialog because Docker was closed is one people switch off.
async fn run_due_snapshots(app: &AppHandle) {
    let (schedule, keep) = snapshot_settings();
    if schedule == crate::snapshot::Schedule::Off {
        return;
    }

    let state = app.state::<AppState>();
    let Ok(root) = state.root() else { return };

    // Only what is actually running. Dumping a stopped database produces a
    // failed `docker exec` and, before `db::dump` removes it, a zero-byte file
    // that looks exactly like a backup.
    let Ok(targets) = crate::db::targets(&root).await else {
        return;
    };

    for target in targets.into_iter().filter(|t| t.running) {
        let service = target.service.clone();
        let last = crate::snapshot::last_automatic(&root, &service);
        if !crate::snapshot::is_due(schedule, last, std::time::SystemTime::now()) {
            continue;
        }

        let name =
            crate::snapshot::auto_name(&crate::snapshot::stamp(std::time::SystemTime::now()));
        let Ok(path) = crate::snapshot::path_for(&root, &service, &name) else {
            continue;
        };
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                continue;
            }
        }

        // Serialised against the manual buttons through the same key, so a
        // scheduled dump cannot start while somebody is restoring.
        let Ok(_busy) = state.inflight.acquire(format!("db:{service}")) else {
            continue;
        };

        match crate::db::dump(&root, &service, &path, |_| {}).await {
            Ok(bytes) => {
                tracing::info!(service = %service, bytes, "scheduled snapshot taken");
                app_events::emit(
                    app,
                    "db:snapshot",
                    serde_json::json!({ "service": service, "name": name, "bytes": bytes }),
                );
            }
            Err(e) => {
                tracing::warn!(service = %service, error = %e.message, "scheduled snapshot failed");
                continue;
            }
        }

        for stale in crate::snapshot::expired(&crate::snapshot::list(&root), keep) {
            if crate::snapshot::remove(&root, &service, &stale).is_ok() {
                tracing::info!(service = %service, snapshot = %stale, "expired snapshot removed");
            }
        }
    }
}

/// The schedule and the retention window, from preferences.
///
/// Defaults are `off` and 7 — off because a feature that starts writing
/// hundreds of megabytes without being asked is one people find out about when
/// a disk fills, and 7 because that is a week of daily copies.
fn snapshot_settings() -> (crate::snapshot::Schedule, usize) {
    let prefs = crate::prefs::path()
        .map(|p| crate::prefs::read_from(&p))
        .unwrap_or_default();
    let schedule = prefs
        .get("backupSchedule")
        .and_then(|v| v.as_str())
        .map(crate::snapshot::Schedule::parse)
        .unwrap_or_default();
    let keep = prefs
        .get("backupKeep")
        .and_then(|v| v.as_u64())
        .unwrap_or(7)
        .clamp(1, 100) as usize;
    (schedule, keep)
}

/// How often to sample per-container stats, given whether anyone can see them.
///
/// Stretched rather than stopped when the window is away. Stopping would be the
/// obvious saving and the wrong one: this series exists so that opening a
/// project's detail view shows a sparkline instead of a single point, and a
/// sampler that idles while hidden hands back an empty chart at exactly the
/// moment somebody looks at it. Five times slower keeps the history continuous
/// — coarser, but continuous — for a fifth of the daemon calls.
///
/// The tray's own 15-second refresh is deliberately *not* gated on this. A tray
/// that stops updating while the window is closed has lost the one job it has.
fn stats_sample_interval(window_visible: bool) -> std::time::Duration {
    std::time::Duration::from_secs(if window_visible { 60 } else { 300 })
}

/// One round of per-container sampling, called from the background timer.
///
/// Bounded to the last 120 samples (two hours at the 60s interval) — an app
/// left open for a week must not accumulate an unbounded series per container.
async fn sample_container_stats(app: &AppHandle) {
    let Ok(containers) = engine::stackvo_containers().await else {
        return;
    };
    let now = crate::crash::now_secs() as u64;

    // Hold the state handle across the loop: taking it per iteration creates a
    // temporary that the MutexGuard outlives.
    let state = app.state::<AppState>();

    // Drop series for containers that no longer exist. Each series is capped at
    // 120 samples, but nothing was capping the number of series: a project
    // deleted, or a container renamed, left its history behind for the lifetime
    // of the process. Slow, but unbounded, and this is a long-running app.
    //
    // `stackvo_containers` lists with all(true), so a stopped container is still
    // here and keeps its history — the detail page draws it for a container that
    // is not running.
    let live: std::collections::HashSet<String> = containers
        .keys()
        .map(|id| engine::container_name(id))
        .collect();
    recover(&state.stats_history).retain(|name, _| live.contains(name));

    for (id, info) in containers {
        if !info.running {
            continue;
        }
        let Ok(stats) = engine::container_stats(&id).await else {
            continue;
        };

        let name = engine::container_name(&id);

        {
            let mut history = recover(&state.stats_history);
            let series = history.entry(name.clone()).or_default();
            series.push((now, stats.cpu_percent, stats.memory_percent));
            if series.len() > 120 {
                let excess = series.len() - 120;
                series.drain(0..excess);
            }
        }

        // The same reading, kept rather than discarded after two hours. The
        // percentage is what the chart wants; the total is what "what did this
        // cost me today" wants, and neither can be derived from the other
        // afterwards — `memory_percent` is a share of a limit that can change.
        recover(&state.usage).record(&name, now, stats.cpu_percent, stats.memory_used);
    }

    // Only after the whole round, and only what changed: the budget notice.
    over_budget_notice(app, &state).await;

    // Written after the whole round rather than after each container: one
    // atomic replacement per minute, of a file bounded by the same 120-sample
    // cap that bounds the map.
    //
    // On every round, not at shutdown. A cache only written on the way out is
    // one that is empty after precisely the exits worth surviving — a crash,
    // a force quit, a machine that lost power — and `crash.rs` exists because
    // this app does crash sometimes.
    //
    // The result is dropped on purpose. A history that cannot be written is a
    // sparkline that starts empty next launch; stopping the sampler over it
    // would trade that for a sparkline that is empty now.
    if let Some(path) = crate::stats_store::path() {
        let snapshot = recover(&state.stats_history).clone();
        let _ = crate::stats_store::save_to(&path, &snapshot);
    }

    if let Some(path) = crate::usage::path() {
        let snapshot = {
            let mut ledger = recover(&state.usage);
            ledger.prune();
            ledger.clone()
        };
        // Dropped on the same terms as the history above: a total that could
        // not be written is a day that starts again, and stopping the sampler
        // over it would trade that for no totals at all.
        let _ = crate::usage::save_to(&path, &snapshot);
    }
}

/// Say once, per project per day, that a budget has been passed.
///
/// ## Once, and why that needed state
///
/// The sampler runs every sixty seconds and a project that is over budget at
/// two o'clock is still over at half past. A notice per round would be four
/// hundred notices by the evening, which is a feature somebody switches off
/// within the hour — and the one they switch off is the one that would have
/// told them tomorrow.
///
/// So a project is announced once per **day**, keyed by date, which also means
/// the first breach tomorrow is an event again without anything having to
/// clear the set at midnight.
///
/// A budget is a **machine's** decision and lives in preferences rather than in
/// the manifest: the same repository on a colleague's laptop has different room
/// to spare, and a threshold committed to git would be one of them arguing with
/// the other in a pull request.
async fn over_budget_notice(app: &AppHandle, state: &AppState) {
    let Ok(report) = crate::commands::usage_report_for(state, None).await else {
        return;
    };

    for row in report.rows.iter().filter(|r| r.over_budget) {
        let key = format!("{}/{}", report.date, row.name);
        if !recover(&state.budget_notified).insert(key) {
            continue;
        }
        app_events::emit(
            app,
            "usage:over-budget",
            serde_json::json!({
                "project": row.name,
                "date": report.date,
                "cpuMinutes": row.cpu_seconds / 60.0,
                "gbHours": row.gb_hours,
                "budgetCpuMinutes": row.budget_cpu_minutes,
                "budgetGbHours": row.budget_gb_hours,
            }),
        );
    }
}

#[cfg(test)]
mod sampling_tests {
    use super::*;

    /// A hidden window samples slower, and still samples.
    ///
    /// The second half is the assertion that matters. "Stop polling when
    /// hidden" is the obvious reading of the saving, and it would empty the
    /// series this sampler exists to fill — the bug would appear as a detail
    /// view with one data point, blamed on the chart.
    #[test]
    fn a_hidden_window_stretches_the_interval_without_stopping_it() {
        let visible = stats_sample_interval(true);
        let hidden = stats_sample_interval(false);

        assert!(
            hidden > visible,
            "a hidden window must cost less: {hidden:?} is not longer than {visible:?}"
        );
        assert!(
            !hidden.is_zero(),
            "a hidden window still samples — the history has to stay continuous"
        );

        // Bounded on both sides. Too close together and the change buys
        // nothing; too far apart and reopening the window shows a sparkline
        // with a visible hole in it.
        let ratio = hidden.as_secs() / visible.as_secs();
        assert!(
            (2..=10).contains(&ratio),
            "the hidden interval is {ratio}× the visible one, which is outside \
             the range where this is worth doing"
        );
    }
}
