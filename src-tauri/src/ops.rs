//! The operations every surface offers, written once.
//!
//! The window (`commands.rs`), the terminal (`cli.rs`) and the MCP server
//! (`mcp.rs`) each offer "start this project", "bring the stack up" and
//! "regenerate". They used to each have their own body for them, and the
//! bodies had drifted: the window ran a project's hooks around a start and
//! the MCP server did not, the CLI's generate reported progress in a payload
//! nothing else used, and an MCP restart was a stop and a start rather than a
//! restart. Three surfaces, three slightly different operations wearing one
//! name.
//!
//! Each function here takes a workspace root and a [`ProgressSink`], and
//! nothing that knows what a window is. What the surfaces still do for
//! themselves is the part that genuinely differs between them:
//!
//! * **one operation per subject** — the window holds its in-flight guard
//!   (`AppState::project_op` and friends) around these calls. That registry is
//!   per process and only the window has several callers racing for one
//!   subject; a CLI run is one operation by construction.
//! * **the audit trail** — each surface records under its own action names
//!   (`cli_project_start`, the MCP dispatcher's per-tool record), because "who
//!   asked" is part of the answer the log gives.
//! * **where progress goes** — the window's sink posts to the webview, the CLI
//!   narrates to stderr, MCP drops it and replies with the outcome.

use crate::error::{Code, Error, Result};
use crate::events::{self, Lifecycle, SubjectEvent};
use crate::progress::{self, ProgressSink};
use crate::{engine, runner, workspace};
use serde_json::Value;
use std::path::Path;

/// Generation writes shared files — `docker-compose.projects.yml` and
/// everything under `generated/`. Many operations regenerate as one of their
/// steps, so these queue rather than fail: refusing a build because another
/// command regenerated at that instant would be wrong, but letting two writers
/// produce the same compose file is worse. A Tokio mutex because it is held
/// across the await.
///
/// Per process, which is the scope the window's `AppState` had for it — there
/// is one `AppState` per process — and now covers the CLI and the MCP server
/// too, which previously wrote with no lock at all.
static GENERATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ---------------------------------------------------------------- projects

/// Start, stop or restart a project: its hooks, the container, in that order.
///
/// `pre-stop` runs before a stop or a restart — the only moment it can work: a
/// container that has gone down has nothing to exec into. `post-start` runs
/// after a start or a restart, and only when the container came up. A restart
/// is a stop and a start, so it gets both ends; one whose hooks fired on
/// neither would be one where "restart" and "stop then start" quietly did
/// different things.
///
/// **A hook failure does not fail the operation it hangs off.** That rule is
/// [`crate::hooks::run_for_project`]'s, and it is why this returns the
/// container's outcome and nothing else.
pub async fn project_lifecycle(
    sink: &dyn ProgressSink,
    root: &Path,
    name: &str,
    phase: Lifecycle,
) -> Result<()> {
    let stops = phase.pending != events::START.pending;
    let starts = phase.running_after;

    if stops {
        crate::hooks::run_for_project(sink, root, name, crate::hooks::Event::PreStop).await;
    }
    lifecycle(sink, "project", name, phase).await?;
    if starts {
        crate::hooks::run_for_project(sink, root, name, crate::hooks::Event::PostStart).await;
    }
    Ok(())
}

// ---------------------------------------------------------------- instances

/// Start, stop or restart one service instance.
///
/// Stop and restart are the plain container call once the id is known to be in
/// the instance table. Start is the one with a decision in it — see
/// [`start_plan`]: an enabled instance whose container never got created (a
/// pull cut off halfway) is created by compose rather than refused by
/// `docker start`, and its hosts line is brought along once it is up.
pub async fn instance_lifecycle(
    sink: &dyn ProgressSink,
    root: &Path,
    id: &str,
    phase: Lifecycle,
) -> Result<()> {
    let instance = instance_of(root, id)?;
    if phase.pending != events::START.pending {
        return lifecycle(sink, "instance", id, phase).await;
    }

    // Checked with the engine rather than inferred from the table: the table
    // knows what was asked for, only the daemon knows what exists.
    let exists = engine::container_exists(id).await?;
    if start_plan(instance.enabled, exists) == StartPlan::StartContainer {
        return lifecycle(sink, "instance", id, phase).await;
    }

    let operation_id = events::next_operation_id("start");
    progress::emit(sink, "instance:starting", SubjectEvent::service(id));

    let outcome = instance_up(sink, root, id, &operation_id, "instance:started", false).await;

    match &outcome {
        // The same tail enable has, for the same reason: this is the enable
        // that never finished, and the name has to resolve once the service
        // is up. Warn-only, as there.
        Ok(()) => {
            if let Err(e) = crate::hosts::sync_service_host(root, &instance.service, true).await {
                tracing::warn!(instance = %id, error = %e.message, "hosts entry not updated");
            }
        }
        Err(e) => progress::emit(
            sink,
            "instance:error",
            SubjectEvent::service(id).error(e.message.clone()),
        ),
    }
    outcome
}

// ---------------------------------------------------------------- the stack

/// Bring the stack up in `mode`, with `profiles` for the `custom` mode.
///
/// `profiles` is a choice somebody made — the project page's "start these
/// services" — and not something derivable from the workspace: every other
/// mode names its own profiles in [`runner::profile_args`]. A surface with no
/// way to make that choice passes an empty list, and `custom` then refuses.
pub async fn stack_up(
    sink: &dyn ProgressSink,
    root: &Path,
    operation_id: &str,
    mode: &str,
    profiles: &[String],
) -> Result<()> {
    let args = runner::compose_up_args(root, mode, profiles)?;
    runner::run_operation(
        sink,
        runner::Operation::docker(
            operation_id,
            mode,
            ("compose:progress", "compose:done"),
            &args,
            root,
        ),
    )
    .await
}

/// Bring the whole stack down.
pub async fn stack_down(sink: &dyn ProgressSink, root: &Path, operation_id: &str) -> Result<()> {
    let args = runner::compose_down_args(root);
    runner::run_operation(
        sink,
        runner::Operation::docker(
            operation_id,
            "stack",
            ("compose:progress", "compose:done"),
            &args,
            root,
        ),
    )
    .await
}

// ---------------------------------------------------------------- generate

/// Regenerate as an operation of its own: announce it, then [`generate`].
///
/// `subject` as well as `scope`, and both the same string. The progress and
/// finished events this operation goes on to emit are subjected on the scope;
/// without it here the opening event fell through the reader's
/// `subject ?? project ?? service ?? "stack"` chain and opened the operation
/// against "stack" — a subject its own finish then never closed.
pub async fn generate_run(
    sink: &dyn ProgressSink,
    root: &Path,
    operation_id: &str,
    scope: &str,
) -> Result<Value> {
    progress::emit(
        sink,
        "generate:start",
        serde_json::json!({
            "operationId": operation_id,
            "scope": scope,
            "subject": scope,
        }),
    );
    generate(sink, root, operation_id, scope).await
}

/// Write the generated tree under the process-wide lock, narrating each file.
///
/// The writing is synchronous file I/O, so it runs off the async workers; its
/// events are carried back over a channel and delivered to `sink` here, in the
/// order they were emitted, so a borrowed sink is enough and every surface can
/// pass the one it has.
#[tracing::instrument(skip(sink, root), fields(root = %root.display()))]
pub async fn generate(
    sink: &dyn ProgressSink,
    root: &Path,
    operation_id: &str,
    scope: &str,
) -> Result<Value> {
    // Two generators writing docker-compose.projects.yml at once produce a file
    // that is neither.
    let _serialised = GENERATE_LOCK.lock().await;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let root = root.to_path_buf();
    let operation_id = operation_id.to_string();
    let scope = scope.to_string();
    let work = tokio::task::spawn_blocking(move || {
        generate_reported(&Forward(tx), &root, &operation_id, &scope)
    });

    // Ends when the blocking half drops its sender, which is when it returns.
    while let Some((name, payload)) = rx.recv().await {
        sink.event(&name, payload);
    }

    work.await
        .map_err(|e| Error::new(Code::IoError, format!("generation did not finish: {e}")))?
}

/// Hands events from the blocking writer back to the async caller.
struct Forward(tokio::sync::mpsc::UnboundedSender<(String, Value)>);

impl ProgressSink for Forward {
    fn event(&self, name: &str, payload: Value) {
        let _ = self.0.send((name.to_string(), payload));
    }
}

/// Shared body for the six start/stop/restart commands, which differ only by
/// verb, subject kind and event prefix.
///
/// The container half alone. A project's hooks hang off it in
/// [`project_lifecycle`], which is what a surface asking to start a *project*
/// calls; the bulk toolbar actions and the idle sweep call this directly.
#[tracing::instrument(skip(sink, phase), fields(action = phase.pending))]
pub async fn lifecycle(
    sink: &dyn ProgressSink,
    kind: &'static str,
    id: &str,
    phase: Lifecycle,
) -> Result<()> {
    // Validated even though no path is built here: the id becomes a container
    // name and a compose service name, and one rule applied at every entry
    // point is easier to keep true than five rules applied at some of them.
    // Service ids come from the catalog and are checked against it elsewhere.
    if kind == "project" || kind == "instance" {
        // An instance id is not in the service catalog and never will be — it
        // is `mysql-8-0`, derived from a pair. The shape check is the same one
        // a project name gets, and the id itself has already been looked up in
        // the instance table by the caller.
        if !workspace::is_safe_name(id) {
            return Err(Error::new(
                Code::InvalidInput,
                format!("\"{id}\" is not a valid {kind} name"),
            ));
        }
    } else {
        checked_service(id)?;
    }

    let subject = |ev: &str| format!("{kind}:{ev}");
    // An instance rides in the `service` field rather than getting one of its
    // own: the front end keys these on the id string, and a fourth shape of
    // event would be a fourth thing every listener has to know about for no
    // information it does not already have.
    let make = |id: &str| {
        if kind == "project" {
            SubjectEvent::project(id)
        } else {
            SubjectEvent::service(id)
        }
    };

    progress::emit(sink, &subject(phase.pending), make(id));

    let result = match phase.pending {
        "starting" => engine::start_container(id).await,
        "stopping" => engine::stop_container(id).await,
        _ => engine::restart_container(id).await,
    };

    match result {
        Ok(()) => {
            progress::emit(
                sink,
                &subject(phase.done),
                make(id).running(phase.running_after),
            );
            Ok(())
        }
        Err(e) => {
            progress::emit(sink, &subject("error"), make(id).error(e.message.clone()));
            Err(e)
        }
    }
}

/// Enable a service: flip the .env key, regenerate, then bring its profile up.
///
/// The profile comes from the service id itself, NOT from lowercasing the env
/// key — doing the latter is what leaves `mongo-express` unstartable (C-09).
/// Reject a service id the contract does not define, before it reaches the
/// user's .env or a compose profile. `services_list` only ever offers catalog
/// ids, so this fires on a stale caller or a typo — cases where writing a key
/// nobody reads is worse than an error.
fn checked_service(name: &str) -> Result<()> {
    if crate::contracts::env_schema().knows_service(name) {
        return Ok(());
    }
    Err(Error::not_found(format!("service {name}"))
        .with_hint(crate::hints::SERVICE_MUST_BE_IN_CATALOG))
}

/// Write the generated files and narrate it, with no `AppHandle` in sight.
///
/// Split out of [`generate`] so it can be tested. What is being pinned is the
/// *event contract*, not the file writing — `write_generated` is a separate,
/// already-testable function, and this is the layer the UI's progress pane
/// actually consumes: one `generate:progress` per file, then exactly one
/// `generate:done` carrying the outcome.
///
/// That contract had never been verified anywhere, and it has a failure mode
/// that no type catches: returning `Err` without emitting `generate:done`
/// leaves the console showing an operation that never finishes. The tests below
/// assert the terminal event on **both** paths for that reason.
///
/// In-process since the Bash CLI was retired. It used to shell out to
/// `stackvo generate`, which is why this still reports through the operation
/// events: callers await it and watch the same stream either way.
fn generate_reported(
    sink: &dyn ProgressSink,
    root: &Path,
    operation_id: &str,
    scope: &str,
) -> Result<Value> {
    let report = crate::generator::write_generated(root, scope, |label| {
        progress::emit(
            sink,
            "generate:progress",
            events::ProgressEvent {
                operation_id: operation_id.to_string(),
                subject: scope.to_string(),
                line: label.to_string(),
            },
        );
    });

    let (success, error) = match &report {
        Ok(_) => (true, None),
        Err(e) => (false, Some(e.message.clone())),
    };

    progress::emit(
        sink,
        "generate:done",
        events::FinishedEvent {
            operation_id: operation_id.to_string(),
            subject: scope.to_string(),
            success,
            duration_ms: 0,
            error,
            log_path: None,
        },
    );

    report
}

/// The instance `id` names, or "no such instance".
pub(crate) fn instance_of(root: &Path, id: &str) -> Result<crate::instances::Instance> {
    crate::instances::Table::load(root)?
        .get(id)
        .cloned()
        .ok_or_else(|| Error::not_found(format!("instance {id}")))
}

/// What Start has to do, given what is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartPlan {
    /// The container exists: `docker start`, the same call a project gets.
    StartContainer,
    /// The instance is on but has no container: compose has to create it.
    CreateContainer,
}

/// Decide between starting a container and creating one.
///
/// `docker start` needs a container, and an enabled instance does not always
/// have one. The first enable is the one that pulls the image, and a pull cut
/// off halfway (the network, a closed app, a cancelled prompt) leaves the table
/// saying "on" with nothing behind it. The row then shows a Start button that
/// can only ever answer "container not found", with a hint about building a
/// project that does not exist. Compose is the thing that creates containers,
/// so for exactly that state Start finishes what enable began.
///
/// Only for an enabled instance. A disabled one is not in the compose file, so
/// compose would refuse it by name, and the refusal every listener already
/// understands is the one the plain start produces.
fn start_plan(enabled: bool, container_exists: bool) -> StartPlan {
    if enabled && !container_exists {
        StartPlan::CreateContainer
    } else {
        StartPlan::StartContainer
    }
}

/// Regenerate and bring one instance's profile up.
///
/// The one sequence that produces a container for an instance, shared by
/// enable, settings and a start that found nothing to start. The regenerate
/// comes first for the reason `service_enable` gives: the compose file has to
/// describe the container before compose is asked to create it.
///
/// `finished_event` is the caller's, because the operations store closes a
/// row on whichever finished event the runner emits and the name is what the
/// user pressed, not what happened underneath.
pub(crate) async fn instance_up(
    sink: &dyn ProgressSink,
    root: &Path,
    id: &str,
    operation_id: &str,
    finished_event: &str,
    force_recreate: bool,
) -> Result<()> {
    generate(sink, root, operation_id, "projects_and_services").await?;

    let mut args = runner::compose_base_args(root);
    args.extend(runner::profile_args(
        "custom",
        std::slice::from_ref(&id.to_string()),
    )?);
    args.extend(["up".into(), "-d".into(), "--no-build".into()]);
    if force_recreate {
        args.push("--force-recreate".into());
    }

    runner::run_operation(
        sink,
        runner::Operation::docker(
            operation_id,
            id,
            ("instance:progress", finished_event),
            &args,
            root,
        ),
    )
    .await
}

#[cfg(test)]
mod start_plan_tests {
    use super::{start_plan, StartPlan};

    #[test]
    fn an_enabled_instance_with_no_container_is_created() {
        assert_eq!(start_plan(true, false), StartPlan::CreateContainer);
    }

    #[test]
    fn an_existing_container_is_started_whatever_the_table_says() {
        assert_eq!(start_plan(true, true), StartPlan::StartContainer);
        assert_eq!(start_plan(false, true), StartPlan::StartContainer);
    }

    #[test]
    fn a_disabled_instance_is_not_created_behind_the_tables_back() {
        assert_eq!(start_plan(false, false), StartPlan::StartContainer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ------------------------------------------------- generate reporting
    //
    // The first tests for the generate operation's event contract. It could not
    // be reached before `progress::Recording` existed: `generate` took an
    // `AppHandle` for two unrelated reasons — the managed lock and the sink —
    // and neither is available outside a running app. `generate_reported` is
    // the half that needed neither.

    /// A workspace the generator can actually run in: the skeleton the binary
    /// carries, plus a projects pointer, which is exactly what `independence`
    /// asserts is enough to render from nothing.
    fn generated_workspace(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "stackvo-generate-events-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::skeleton::install(&dir).expect("install the embedded skeleton");
        crate::workspace::point_at_projects(&dir, &dir.join("projects")).expect("projects pointer");
        // An empty instance table, because a workspace without one is refused
        // rather than rendered. Empty rather than populated: these
        // tests are about the generator reporting progress and writing files,
        // not about what a service renders to, and an empty table exercises the
        // same path with nothing to install.
        crate::instances::Table::default()
            .save(&dir)
            .expect("an empty instance table");
        dir
    }

    #[test]
    fn generating_reports_progress_then_exactly_one_terminal_event() {
        let root = generated_workspace("ok");
        let sink = crate::progress::Recording::new();

        generate_reported(&sink, &root, "generate-7", "all").expect("a skeleton must render");

        let names = sink.names();
        assert!(
            names.len() > 1,
            "the generator wrote nothing worth reporting: {names:?}"
        );
        assert!(
            names[..names.len() - 1]
                .iter()
                .all(|n| n == "generate:progress"),
            "something other than progress arrived before the end: {names:?}"
        );
        assert_eq!(
            names.iter().filter(|n| *n == "generate:done").count(),
            1,
            "the terminal event must arrive exactly once"
        );
        assert_eq!(
            names.last().map(String::as_str),
            Some("generate:done"),
            "the terminal event must be last"
        );

        // Both fields are what the operation console keys on: without the
        // subject the opening event fell through its `subject ?? project ??
        // service ?? \"stack\"` chain and opened an operation its own finish
        // never closed. That bug is what this assertion exists to prevent.
        for event in sink.events() {
            assert_eq!(event.str("operationId"), Some("generate-7"));
            assert_eq!(event.str("subject"), Some("all"));
        }

        let done = sink.last("generate:done").unwrap();
        assert_eq!(done.get("success"), Some(&serde_json::Value::Bool(true)));
        assert_eq!(done.get("error"), Some(&serde_json::Value::Null));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The failure mode no type catches: returning `Err` without emitting the
    /// terminal event leaves the console showing an operation that never ends.
    #[test]
    fn a_failed_generate_still_closes_its_operation() {
        // A path with no skeleton and no projects pointer — the generator has
        // nothing to read and no directory to write into.
        let root = std::env::temp_dir().join(format!(
            "stackvo-generate-events-missing-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let sink = crate::progress::Recording::new();

        let error = generate_reported(&sink, &root, "generate-8", "all")
            .expect_err("a workspace that does not exist cannot render");

        let done = sink
            .last("generate:done")
            .expect("a failed operation must still emit its terminal event");
        assert_eq!(done.get("success"), Some(&serde_json::Value::Bool(false)));
        assert_eq!(
            done.str("error"),
            Some(error.message.as_str()),
            "the event and the returned error must say the same thing"
        );
    }

    /// The premise of the whole module: the same call with nowhere to report to
    /// does the same work. This is the path `stackvo-mcp` takes.
    #[test]
    fn generating_without_a_sink_produces_the_same_files() {
        let root = generated_workspace("headless");
        generate_reported(&crate::progress::Null, &root, "generate-9", "all")
            .expect("headless must not change the outcome");

        assert!(
            root.join("generated").join("stackvo.yml").is_file(),
            "the generator did not write with a silent sink"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// What every surface now calls. The writing happens on a blocking thread
    /// and its events come back over a channel, so the thing to pin is that the
    /// caller's sink still sees exactly what `generate_reported` emits, in the
    /// same order, ending in the one terminal event.
    #[tokio::test]
    async fn the_async_path_delivers_the_same_events_in_order() {
        let root = generated_workspace("async");
        let direct = crate::progress::Recording::new();
        generate_reported(&direct, &root, "generate-10", "all").expect("renders");

        let forwarded = crate::progress::Recording::new();
        generate(&forwarded, &root, "generate-10", "all")
            .await
            .expect("renders through the async path");

        assert_eq!(forwarded.events(), direct.events());
        assert_eq!(
            forwarded.names().last().map(String::as_str),
            Some("generate:done")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    // ------------------------------------------------- lifecycle validation

    /// The six start/stop/restart commands share one body, and its first act is
    /// to refuse a name it does not like. That gate had never been exercised:
    /// `lifecycle` took an `AppHandle`, so reaching it from a test meant
    /// running a Tauri app.
    ///
    /// Worth a test rather than trusted to the comment above it, because the id
    /// does not stay an id — it becomes a container name and a compose service
    /// name. Nothing downstream re-checks it.
    #[tokio::test]
    async fn a_rejected_name_touches_neither_docker_nor_the_event_stream() {
        for bad in [
            "../etc",
            "a; rm -rf ~",
            "shop project",
            "",
            "-leading-dash",
            "a/b",
        ] {
            let sink = crate::progress::Recording::new();
            let error = lifecycle(&sink, "project", bad, events::START)
                .await
                .expect_err(&format!("{bad:?} was accepted as a project name"));

            assert_eq!(error.code, Code::InvalidInput, "for {bad:?}");
            assert!(
                sink.is_empty(),
                "{bad:?} was announced to the UI before it was refused: {:?}",
                sink.names()
            );
        }
    }

    /// A service id has to be in the shipped catalog. A name that merely looks
    /// like one is not, and the difference is what stops an arbitrary string
    /// reaching `docker start`.
    ///
    /// `NotFound` rather than `InvalidInput`, and deliberately so: the name is
    /// well-formed, it just names nothing. The two codes reach the user as
    /// different translated headings, so which one this is counts as behaviour.
    #[tokio::test]
    async fn an_unknown_service_is_refused_before_anything_is_emitted() {
        let sink = crate::progress::Recording::new();
        let error = lifecycle(&sink, "service", "not-a-real-service", events::START)
            .await
            .expect_err("an id outside the catalog must be refused");

        assert_eq!(error.code, Code::NotFound);
        assert!(
            error.hint.is_some(),
            "a refusal the user can act on needs to say what is allowed"
        );
        assert!(sink.is_empty(), "got {:?}", sink.names());
    }
}
