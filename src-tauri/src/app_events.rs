//! The window's end of progress reporting: the only place an event meets an
//! `AppHandle`.
//!
//! Entry band, beside `lib.rs`. Everything below `commands.rs` reports through
//! [`crate::progress::ProgressSink`] and is handed a [`Sink`] by whoever holds
//! the handle — a command, the setup in `lib.rs`, a background loop in
//! [`crate::background`]. That is what keeps `events.rs`, `supervisor.rs`,
//! `watcher.rs`, `octane.rs` and `pty.rs` free of Tauri types: they ask for a
//! sink, and a test hands them a `Recording` while the app hands them this.

use crate::progress::ProgressSink;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

/// Emit and swallow. A failed emit means the window is gone, which is not a
/// reason to fail the operation that was reporting progress.
pub fn emit<P: Serialize + Clone>(app: &AppHandle, event: &str, payload: P) {
    let _ = app.emit(event, payload);
}

/// The desktop window, seen as the Tauri-free abstraction in
/// [`crate::progress`].
///
/// This impl is the whole seam. `to_value` in `progress::emit` and Tauri's own
/// serialisation produce the same JSON for the payload structs,
/// `#[serde(rename_all)]` and `skip_serializing_if` included — pinned by a test
/// in `progress`, because "the same JSON" is exactly the kind of claim that is
/// true until it is not. Key order survives the trip because `serde_json` is
/// built with `preserve_order`.
#[derive(Clone)]
pub struct Sink(AppHandle);

impl ProgressSink for Sink {
    fn event(&self, name: &str, payload: serde_json::Value) {
        let _ = self.0.emit(name, payload);
    }
}

/// The window-backed sink, spelled as a helper so call sites read
/// `&app_events::sink(&app)` rather than each constructing it.
pub fn sink(app: &AppHandle) -> Sink {
    Sink(app.clone())
}

/// The same sink, owned and shareable, for work that outlives the call that
/// started it — a watcher thread, a terminal's reader, a background loop.
pub fn shared(app: &AppHandle) -> Arc<dyn ProgressSink> {
    Arc::new(sink(app))
}

/// What the file watcher reports through: the window's sink, and the app's own
/// tokio runtime for the Octane reload its (non-async) thread starts.
pub fn watcher_reporter(app: &AppHandle) -> crate::watcher::Reporter {
    crate::watcher::Reporter {
        sink: shared(app),
        runtime: tauri::async_runtime::handle().inner().clone(),
    }
}
