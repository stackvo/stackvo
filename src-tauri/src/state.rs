//! What the window holds between commands.
//!
//! `AppState` is managed once at startup (`lib.rs`) and read by the commands,
//! the tray and the background loops in [`crate::background`]. It holds no
//! Tauri type — it is a bag of `Mutex`es — but it is the *window's* memory, so
//! it sits in the entry band beside the code that manages it: the CLI and the
//! MCP server keep none of it, and nothing below `commands.rs` takes it. What a
//! domain function needs from it (a root, a registry, a watch table) is handed
//! down as that value.

use crate::error::Result;
use crate::stats::Sampler;
use crate::workspace::{self, Workspace};
use std::sync::Mutex;

/// container name -> (unix seconds, cpu %, memory %). Owned by `stats_store`,
/// which is also what loads it at startup and writes it back after each round.
use crate::stats_store::StatsHistory;

/// Take a lock on app state, recovering from poisoning instead of skipping.
///
/// Poisoning means some other thread panicked while holding this mutex. None of
/// the state behind these locks is left *structurally* invalid by that: they are
/// a cached `Workspace`, a `HashMap` of abort handles and a `HashMap` of sample
/// series, and the operations are `insert`, `remove` and `retain`. So the real
/// choice is between carrying on with the data and refusing to touch it — and
/// refusing was, until now, spelled `if let Ok(mut x) = …lock()`, which does
/// nothing at all and says nothing about it.
///
/// Each of those silences had a specific cost. A `workspace_set` whose cache
/// write is skipped leaves every later command resolving the directory the user
/// just navigated away from. A log stream whose handle is never recorded cannot
/// be aborted, and `container_logs_close` still answers `Ok(())` — the tail runs
/// until the process exits. A skipped `stats_history.retain` never drops dead
/// containers, so the series grow without bound.
///
/// `prefs_set` already chose recovery for its write lock. This is the rest of
/// the file agreeing with it rather than each call site deciding alone.
pub(crate) fn recover<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// CPU percentages and network rates are deltas, so the sampler must persist
/// between calls. The workspace is cached to avoid re-walking the discovery
/// candidates on every command.
pub struct AppState {
    pub sampler: Mutex<Sampler>,
    pub workspace: Mutex<Workspace>,
    /// Live log tails, so `container_logs_close` can cancel the reader task
    /// instead of leaving it streaming into a window nobody is watching.
    pub log_streams: Mutex<std::collections::HashMap<String, tokio::task::AbortHandle>>,
    /// container name -> (timestamp, cpu %, memory %). Sampled in the
    /// background so the dashboard has history to draw on its first render.
    pub stats_history: Mutex<StatsHistory>,
    /// What each container has cost, accumulated from the same samples.
    ///
    /// Beside the history rather than derived from it, because the two want
    /// opposite things from time: the history is a two-hour window drawn as a
    /// chart, and this is a running total nobody may lose. See
    /// [`crate::usage`].
    pub usage: Mutex<crate::usage::Ledger>,
    /// Which projects have already been reported over budget today, so the
    /// notice arrives once rather than every sixty seconds for the rest of the
    /// afternoon. Keyed `<date>/<project>`; a new day is a new key, which is
    /// what makes tomorrow's first breach an event again.
    pub budget_notified: Mutex<std::collections::BTreeSet<String>>,
    /// One operation per subject. The front end's busy flag is per view; this
    /// is the boundary that the tray, a second view and a shortcut all share.
    pub inflight: crate::inflight::Registry,
    /// What repeated looks at a supervisord have shown — restart counts and
    /// flapping. Held here because it is the one thing in that feature with a
    /// memory: a snapshot on its own cannot say that a process keeps coming
    /// back, and two views of the same server have to agree about it.
    pub supervisor_watch: Mutex<crate::supervisor::Watch>,
    /// What each watched process looked like last time, so the background
    /// watch reports changes rather than announcing a broken process every
    /// twenty seconds for as long as nobody fixes it.
    pub supervisor_alarms: Mutex<crate::supervisor::Alarms>,
    // The generation lock that used to sit here is process-wide now and lives
    // with the operation it guards, in `ops`, so the CLI and the MCP server
    // take the same one the window does.
    /// The DNS responder, when it is running.
    ///
    /// A handle rather than a "should it run" setting, because whether the
    /// socket is bound is the only honest answer to "is this working" — a
    /// preference saying yes over a port something else took would be a screen
    /// that lies. The flag stops the thread; the join handle is kept so
    /// stopping actually waits for it rather than leaving a socket bound behind
    /// a `false`.
    pub dns: Mutex<Option<crate::dns::Responder>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            sampler: Mutex::new(Sampler::new()),
            workspace: Mutex::new(workspace::resolve()),
            log_streams: Mutex::new(std::collections::HashMap::new()),
            // Read back rather than started empty, so the first detail view
            // after a launch has a sparkline instead of one point. Anything
            // that expired while the app was closed is dropped on the way in —
            // see `stats_store`, where that filter is the whole difficulty.
            stats_history: Mutex::new(
                crate::stats_store::path()
                    .map(|p| crate::stats_store::load_from(&p, crate::stats_store::now()))
                    .unwrap_or_default(),
            ),
            usage: Mutex::new(
                crate::usage::path()
                    .map(|p| crate::usage::load_from(&p))
                    .unwrap_or_default(),
            ),
            budget_notified: Mutex::new(std::collections::BTreeSet::new()),
            inflight: crate::inflight::Registry::new(),
            supervisor_watch: Mutex::new(crate::supervisor::Watch::default()),
            supervisor_alarms: Mutex::new(crate::supervisor::Alarms::default()),
            dns: Mutex::new(None),
        }
    }

    /// The workspace root, or the reason there is not one.
    pub(crate) fn root(&self) -> Result<std::path::PathBuf> {
        recover(&self.workspace).require_root()
    }

    /// The workspace root, holding project `name`'s one-operation guard.
    pub(crate) fn project_op(
        &self,
        name: &str,
    ) -> Result<(std::path::PathBuf, crate::inflight::Guard)> {
        self.op(format!("project:{name}"))
    }

    /// The workspace root, holding the whole stack's one-operation guard.
    pub(crate) fn stack_op(&self) -> Result<(std::path::PathBuf, crate::inflight::Guard)> {
        self.op("stack".to_string())
    }

    /// The workspace root, holding instance `id`'s one-operation guard.
    pub(crate) fn instance_op(
        &self,
        id: &str,
    ) -> Result<(std::path::PathBuf, crate::inflight::Guard)> {
        self.op(format!("instance:{id}"))
    }

    fn op(&self, key: String) -> Result<(std::path::PathBuf, crate::inflight::Guard)> {
        let root = self.root()?;
        let busy = self.inflight.acquire(key)?;
        Ok((root, busy))
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------- DNS

/// The suffix this workspace's names end in.
pub(crate) fn dns_suffix(state: &AppState) -> String {
    state
        .root()
        .ok()
        .map(|root| crate::certs::suffix(&root))
        .unwrap_or_else(|| crate::config::DEFAULT_TLD_SUFFIX.to_string())
}

pub(crate) fn dns_state(state: &AppState, suffix: &str) -> crate::dns::Status {
    let running = recover(&state.dns);
    let live = running.as_ref().filter(|r| r.suffix == suffix);
    crate::dns::status(suffix, live.is_some(), live.is_some_and(|r| r.tcp))
}

/// Bind the sockets and serve, for a suffix that is not already being served.
///
/// Idempotent for the same suffix and a restart for a different one: a
/// workspace whose TLD changed must not leave a responder serving the old one,
/// which would answer for names nothing renders any more and refuse the ones it
/// does.
pub(crate) fn start_responder(state: &AppState, suffix: &str) -> Result<()> {
    {
        let mut slot = recover(&state.dns);
        if let Some(running) = slot.take() {
            if running.suffix == suffix {
                *slot = Some(running);
                return Ok(());
            }
            running.stop();
        }
    }

    let responder = crate::dns::Responder::start(suffix)?;
    *recover(&state.dns) = Some(responder);
    Ok(())
}

/// Follow the suffix when it changes, so the responder never serves the old one.
///
/// Only for a responder that is already running: this is a restart, never a
/// start. Turning the feature on is a decision somebody makes on the DNS pane,
/// not a side effect of editing `.env`.
pub(crate) fn restart_dns_if_running(state: &AppState) {
    let suffix = dns_suffix(state);
    let stale = recover(&state.dns)
        .as_ref()
        .is_some_and(|running| running.suffix != suffix);
    if stale {
        let _ = start_responder(state, &suffix);
    }
}
