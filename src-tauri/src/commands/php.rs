use super::*;

// ------------------------------------------------------------------ xdebug

// --------------------------------------------------------- the IDE half (Xdebug)

/// The three values an IDE needs, who is listening, and each IDE's state.
///
/// Read-only, and it is the read half of a pair the way `agents_status` is:
/// what is on disk in the project, plus the one fact that is not in any file —
/// whether anything is actually listening on the debug port.
#[tauri::command]
pub async fn ide_debug_status(
    state: State<'_, AppState>,
    project: String,
) -> Result<crate::ide::Status> {
    let root = state.root()?;
    crate::ide::status(&root, &project).await
}

/// Write the debug configuration into one IDE's file in the project.
///
/// Audited for the same reason `agents_install` is: it writes into a file the
/// user owns and almost certainly commits.
#[tauri::command]
pub fn ide_debug_apply(
    state: State<'_, AppState>,
    project: String,
    target: String,
) -> Result<String> {
    let root = state.root()?;
    let outcome = crate::ide::apply(&root, &project, &target);

    crate::audit::record_with(
        "ide_debug_apply",
        &project,
        crate::audit::Outcome::from(outcome.is_ok()),
        outcome.as_ref().ok().cloned(),
    );
    outcome
}

/// Take it back out again. The rest of the file stays.
#[tauri::command]
pub fn ide_debug_remove(
    state: State<'_, AppState>,
    project: String,
    target: String,
) -> Result<String> {
    let root = state.root()?;
    crate::ide::remove(&root, &project, &target)
}

// ---------------------------------- the editor inside the container itself

/// Whether this project's container can carry an editor, and the address.
///
/// Read-only, and every field of it is derived: the container name, the
/// workdir and the mount table are read at the moment of asking, so a project
/// that was rebuilt into another shape a second ago answers for the shape it
/// has now. See src-tauri/src/editor.rs.
#[tauri::command]
pub async fn editor_status(
    state: State<'_, AppState>,
    project: String,
) -> Result<crate::editor::Status> {
    let root = state.root()?;
    crate::editor::status(&root, &project).await
}

/// Open VS Code *on the container*, and answer with the address it opened.
///
/// The judgement is made here rather than trusted from the screen: the same
/// `status` the pane rendered is read again, and a container that has stopped
/// or lost its mount in between is refused with the reason. A disabled button
/// is not a check.
#[tauri::command]
pub async fn editor_attach(state: State<'_, AppState>, project: String) -> Result<String> {
    let root = state.root()?;
    let status = crate::editor::status(&root, &project).await?;
    crate::editor::open(&status.readiness)
}

/// Write the file PhpStorm opens the running container with.
///
/// The other editor needs a file rather than an address, and the file names
/// this machine's own compose files — so it is written under `generated/`,
/// never into the project, and re-derived rather than kept. Answers with the
/// path, because pointing PhpStorm at it is the user's next act.
#[tauri::command]
pub async fn editor_jetbrains_write(state: State<'_, AppState>, project: String) -> Result<String> {
    let root = state.root()?;
    let status = crate::editor::status(&root, &project).await?;
    crate::editor::write_jetbrains(&root, &project, &status.readiness.workdir)
}

// ------------------------------------------------------------------- php-spx

/// Whether SPX is switched on, built, mounted, and what it has recorded.
#[tauri::command]
pub async fn spx_status(state: State<'_, AppState>, name: String) -> Result<crate::spx::Status> {
    let root = state.root()?;
    crate::spx::status(&root, &name).await
}

/// Switch it on or off for one project.
///
/// Writes the flag and re-renders the overlay, so the reply describes something
/// that is true rather than something the next compose command will make true.
/// Switching on without a build is refused rather than stored: an overlay that
/// mounted an empty directory over the extension path would stop PHP starting
/// at all, which is a much worse failure than a button that says no.
#[tauri::command]
pub async fn spx_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<crate::spx::Status> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("spx")?;

    let status = crate::spx::status(&root, &name).await?;
    if enabled && !status.supported {
        return Err(Error::new(
            Code::Unsupported,
            format!("{name} is not a PHP project"),
        ));
    }
    if enabled && !status.built {
        return Err(Error::new(
            Code::NotFound,
            format!(
                "php-spx has not been built for PHP {}",
                status.php_version.as_deref().unwrap_or("?")
            ),
        )
        .with_hint(crate::hints::SPX_NEEDS_BUILDING));
    }

    // Read-modify-write rather than a fresh document: the same file carries the
    // sampling period and the built-ins flag, and a switch that reset them
    // would quietly turn a sampled profiler back into a tracing one.
    let mut config = crate::spx::read_config(&root, &name);
    config.enabled = enabled;
    crate::spx::write_config(&root, &name, &config)?;
    crate::spx::sync(&root);

    app_events::emit(
        &app,
        "spx:changed",
        serde_json::json!({ "project": name, "enabled": enabled }),
    );
    crate::spx::status(&root, &name).await
}

/// How much detail a recording carries.
///
/// Separate from `spx_set` because it is a different decision: the switch says
/// whether the extension is mounted at all, and this says what it does when
/// asked to record. Folding the two together would mean a pane that cannot
/// change the sampling period without also restating whether the profiler is
/// on.
///
/// These reach a recording **this app** starts — through the cookie on a
/// recorded request, and through the environment of a recorded command. They do
/// not reach one started in SPX's own control panel, which has its own controls
/// for the same two settings; `spx::ini` documents why the extension's ini
/// cannot carry them.
#[tauri::command]
pub async fn spx_options(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    sampling_period: Option<u32>,
    builtins: Option<bool>,
) -> Result<crate::spx::Status> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("spx")?;
    workspace::project_dir(&root, &name)?;

    let mut config = crate::spx::read_config(&root, &name);
    if let Some(period) = sampling_period {
        // A period longer than a second samples a page load once, which is not
        // a profile of anything. The ceiling is a guard on a number that comes
        // from a screen, not a considered maximum.
        if period > 1_000_000 {
            return Err(Error::new(
                Code::InvalidInput,
                "a sampling period is in microseconds and cannot exceed a second",
            ));
        }
        config.sampling_period = period;
    }
    if let Some(wanted) = builtins {
        config.builtins = wanted;
    }

    crate::spx::write_config(&root, &name, &config)?;
    crate::spx::sync(&root);

    app_events::emit(
        &app,
        "spx:changed",
        serde_json::json!({ "project": name, "enabled": config.enabled }),
    );
    crate::spx::status(&root, &name).await
}

/// Record one request, without a browser.
///
/// This is the piece the pane could not do before: SPX's own control panel is
/// the documented way in, and it needs a person, a browser and a cookie. The
/// trigger is also a plain request header — php-spx's README profiles a page
/// with `curl --cookie "SPX_ENABLED=1; SPX_KEY=…"` — so the app can send the
/// request itself and have the recording appear in the list beside the rest.
///
/// The reply is the report that was produced, found by diffing the directory
/// rather than read out of the response: SPX writes the pair as the request
/// shuts down and says nothing about it in the response.
#[tauri::command]
pub async fn spx_record_request(
    state: State<'_, AppState>,
    name: String,
    path: Option<String>,
) -> Result<crate::spx::Report> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    // No session: this is a request somebody is making now, not one being
    // repeated. Sending a captured cookie here would silently record a
    // different visitor's page than the address the person typed.
    record_request(&state, &root, &name, path.as_deref().unwrap_or("/"), None).await
}

/// Send one request with the profiler on, and hand back the recording it made.
///
/// Extracted from the command above so [`request_replay`] runs *the same*
/// request rather than a second implementation of one — the two would drift on
/// exactly the details that make a replay comparable to the original: the
/// profiler cookie, the redirect policy, and the observation window that
/// `request_explain` later joins statements against.
async fn record_request(
    state: &State<'_, AppState>,
    root: &std::path::Path,
    name: &str,
    path: &str,
    session: Option<crate::capture::Session>,
) -> Result<crate::spx::Report> {
    let name = name.to_string();
    let root = root.to_path_buf();
    let path = Some(path.to_string());

    // One recording of a project at a time. The new report is found by diffing
    // the directory, and two recordings racing would each be able to claim the
    // other's.
    let _busy = state.inflight.acquire(format!("spx:record:{name}"))?;

    let status = crate::spx::status(&root, &name).await?;
    if !status.enabled || status.active != Some(true) {
        return Err(Error::new(
            Code::Conflict,
            format!("the profiler is not in {name}'s running container"),
        )
        .with_hint(crate::hints::SPX_RECORD_NEEDS_THE_MOUNT));
    }
    let domain = status.domain.as_deref().ok_or_else(|| {
        Error::new(
            Code::Unsupported,
            format!("{name} has no address to send a request to"),
        )
    })?;

    let url = crate::spx::request_url(domain, path.as_deref().unwrap_or("/"))?;
    let config = crate::spx::read_config(&root, &name);
    let profiler_key = crate::spx::key(&root)?;

    // Every key already on disk, so the one this request writes can be told
    // apart from the twenty a person recorded in the browser this morning.
    let before: std::collections::HashSet<String> = crate::spx::list(&root, &name)
        .into_iter()
        .map(|report| report.key)
        .collect();

    // The clock, on this side of the request. This is what makes the window
    // `request_explain` joins statements to an **observation** rather than
    // arithmetic over `exec_ts` — see `explain::Window::of` for the premise
    // that removes, and `spx::record_observed` for where it is kept.
    let opened = host_seconds();
    let code = crate::spx::send_as(
        &url,
        &crate::spx::trigger_cookie(&profiler_key, &config),
        session.as_ref(),
    )
    .await?;

    // The report lands during the request's own shutdown, which can finish
    // after the response has been flushed. A few tries beats a sleep long
    // enough to always be right.
    for attempt in 0..20 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        if let Some(fresh) = crate::spx::list(&root, &name)
            .into_iter()
            .find(|report| !before.contains(&report.key))
        {
            // Closed here rather than after `send` returned: php-spx writes the
            // pair during shutdown, so the request is not over until the file
            // exists. A window that ended at the response would cut off the
            // statements of everything the request did after flushing it.
            crate::spx::record_observed(
                &root,
                &name,
                &fresh.key,
                crate::spx::Observed {
                    from: opened,
                    to: host_seconds(),
                },
            );
            return Ok(fresh);
        }
    }

    // The status is in the message because it usually is the explanation: a 404
    // is a path that reaches no PHP at all, and "recorded nothing" on its own
    // would send somebody looking at the profiler for it.
    Err(Error::new(
        Code::NotFound,
        format!("{name} answered {code}, and the profiler recorded nothing"),
    )
    .with_hint(crate::hints::SPX_RECORDED_NOTHING))
}

/// Send a recorded request again, and hand back both recordings.
///
/// ## The verb the instruments were waiting for
///
/// `explain.rs` opens by saying that no new measurement is needed, and it was
/// right about its own view. It is right about this one too: everything a
/// replay needs already exists — the recording that names a request, the sender
/// that can issue one with the profiler on, the observation window that lets
/// the query log be joined to it. What was missing was the act.
///
/// The loop this closes is the commonest one in performance work and it takes
/// four steps today: change the code, open the site, find the page, come back
/// and hunt for the new recording in a list of twenty. This is that loop as one
/// call, and it answers with **both** reports so the two can be read side by
/// side rather than by remembering a number.
///
/// ## What it will not do, and why that is written down rather than attempted
///
/// A recording names the request *line* and nothing else — see
/// [`crate::explain::replayable`]. A POST re-sent without its body and its
/// session is a different request, and one that usually answers 419. So it is
/// refused with the reason instead of run, because a result that looks like an
/// answer and is not is worse than a refusal.
/// ## K-5: binding the replay to a snapshot
///
/// The refusal above was lifted for a POST once a session could be captured,
/// and what took its place is a request that **does the thing again** — a
/// second order, a second charge, a second row. That is not a reason to refuse
/// it: somebody replaying a POST is doing it on purpose. It is a reason to
/// offer the one thing that makes pressing it twice safe, which this
/// application already has — a **named database snapshot**.
///
/// `snapshot` restores one before the second run. Four rules, and each of them
/// is a refusal rather than a convenience:
///
/// | Rule | Why |
/// | --- | --- |
/// | Restored **before** the replay, never after | Restoring afterwards would discard what the replay did, which is the thing somebody replayed a POST to look at |
/// | The restore takes its own **safety copy** first | The same net `db_restore` puts under an ordinary restore, and for the same reason: pressing a button on a profiling screen must not be the irreversible act |
/// | **Never chosen automatically** | This app cannot know which snapshot holds the state the original ran under. Picking one would be answering a question nobody asked with data it does not have |
/// | It buys **repeatability, not comparability** | The `before` recording ran against whatever state existed at the time, and nothing recorded what that was. A snapshot means the replay can be run again from a stated point; it does not make the two numbers a controlled experiment, and the report carries the name so the premise is on screen |
#[tauri::command]
pub async fn request_replay(
    state: State<'_, AppState>,
    name: String,
    key: String,
    snapshot: Option<ReplaySnapshot>,
) -> Result<crate::explain::Replay> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let before = crate::spx::list(&root, &name)
        .into_iter()
        .find(|report| report.key == key)
        .ok_or_else(|| Error::not_found(format!("recording {key}")))?;

    // `Unsupported` rather than `InvalidInput`: the caller did nothing wrong
    // and there is no argument to correct. The recording is what it is.
    //
    // Read whatever was captured for this project — an empty list on every
    // machine that has never armed a window, which is the ordinary case, and
    // then this behaves exactly as it did before capture existed.
    let sessions = crate::capture::read(&root, &name);
    let (path, session) = crate::explain::replayable_with(&before, &sessions)?;

    // The snapshot, when one was named — before the request and not after.
    let restored = match &snapshot {
        Some(chosen) => Some(restore_before_replay(&state, &root, chosen).await?),
        None => None,
    };

    let after = record_request(&state, &root, &name, &path, session.cloned()).await?;

    // Deliberately not audited, and not because it is harmless: it sends a real
    // request to the person's own site, which runs their code. It is the same
    // act `spx_record_request` performs, that one is not audited either, and
    // `audit.rs` states the bar this falls under — a trail that records routine
    // traffic is one nobody reads, and a trail nobody reads is not evidence.
    // Auditing one half of an identical pair would be worse than auditing
    // neither.
    Ok(crate::explain::Replay {
        wall_time_us: after.wall_time_us as i64 - before.wall_time_us as i64,
        peak_memory: after.peak_memory as i64 - before.peak_memory as i64,
        before,
        after,
        restored,
    })
}

/// Which snapshot a replay should start from.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySnapshot {
    /// The service the snapshot belongs to — snapshots live per service, and
    /// two services may hold one with the same name.
    pub service: String,
    /// The snapshot's own name, as `db_snapshots` reports it.
    pub name: String,
}

/// Put a named snapshot back, so the second run starts where it is told to.
///
/// A thin composition of two things that already exist, and deliberately not a
/// second implementation of either: `safety_snapshot` is the net `db_restore`
/// puts under every restore, and `db::restore` is the restore itself. Returns
/// the name that was restored, so the caller can put it beside the numbers.
///
/// **A failure stops the replay.** Somebody who named a snapshot asked for the
/// second run to start from it; sending the request anyway would run it from a
/// state they did not choose and report a number under a premise that is not
/// true.
async fn restore_before_replay(
    state: &State<'_, AppState>,
    root: &std::path::Path,
    chosen: &ReplaySnapshot,
) -> Result<String> {
    // Validated before it is joined to a path, as everywhere else a name
    // reaches the filesystem.
    let name = crate::snapshot::safe_name(&chosen.name)?;
    let path = crate::snapshot::path_for(root, &chosen.service, &name)?;
    if !path.is_file() {
        return Err(Error::not_found(format!(
            "snapshot {name} of {}",
            chosen.service
        )));
    }

    safety_snapshot(state, &chosen.service).await?;

    // The same one-at-a-time key `db_operation` takes, and taken after the
    // safety copy for the reason `safety_snapshot` gives: holding it across
    // both would deadlock against the copy this exists to make.
    let _busy = state.inflight.acquire(format!("db:{}", chosen.service))?;
    db::restore(root, &chosen.service, &path, |_| {}).await?;

    crate::audit::record_with(
        "db_restore",
        &chosen.service,
        crate::audit::Outcome::Ok,
        Some(format!("{name}, before a replay")),
    );
    Ok(name)
}

/// Whether this project is recording the sessions its requests run under.
///
/// [`crate::capture`] carries the reasoning. The short form: replaying a POST
/// needs the request's cookies and body, which means writing somebody's session
/// token to disk — so it is off until asked for, armed in minutes, and turning
/// it off deletes what it took.
///
/// The captured values are never in this answer. `cookies` is a count of names
/// and `bodyBytes` is a size: the screen has to be able to say *what would be
/// sent* without being a second place the credential exists.
#[tauri::command]
pub fn capture_status(state: State<'_, AppState>, name: String) -> Result<serde_json::Value> {
    let root = state.root()?;
    let window = crate::capture::armed(&root, &name);
    let sessions = crate::capture::read(&root, &name);

    Ok(serde_json::json!({
        "armed": window.is_some(),
        "remainingMinutes": window
            .as_ref()
            .map(|w| w.remaining_minutes(&crate::snapshot::now_rfc3339())),
        "expires": window.as_ref().map(|w| w.expires.clone()),
        "maxMinutes": crate::capture::MAX_MINUTES,
        // The outer flag, so the pane can say why arming would be refused
        // before somebody presses it. `capture::arm` is what enforces it; this
        // is the same fact offered early, which is the difference between a
        // sentence and an error.
        "bridge": crate::capture::bridge_on(&root, &name),
        "captured": sessions.len(),
        // Described, never quoted. Newest last, and only the last few: this is
        // a screen that says "there is something to replay", not a log.
        "recent": sessions
            .iter()
            .rev()
            .take(5)
            .map(|s| {
                let mut described = serde_json::to_value(s.describe()).unwrap_or_default();
                if let Some(map) = described.as_object_mut() {
                    map.insert("request".into(), serde_json::json!(s.request));
                }
                described
            })
            .collect::<Vec<_>>(),
    }))
}

/// Start recording, for a stated number of minutes.
///
/// Audited, and this is the sharpest case in the whole trail: the act being
/// recorded is a decision to write credentials to disk. The entry carries the
/// project and the length — never a cookie, never a body, for the reason
/// [`crate::leaks`] already wrote down about its own findings.
#[tauri::command]
pub fn capture_arm(
    state: State<'_, AppState>,
    name: String,
    minutes: u32,
) -> Result<crate::capture::Window> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let outcome = crate::capture::arm(&root, &name, minutes);
    crate::audit::record_with(
        "capture_arm",
        &name,
        crate::audit::Outcome::from(outcome.is_ok()),
        Some(format!("{minutes} minutes")),
    );
    outcome
}

/// Stop, and delete what was captured.
///
/// Audited with the count, because "how many were deleted" is the half somebody
/// checking afterwards actually wants — and because a disarm that found nothing
/// and a disarm that removed forty are different facts about a machine.
#[tauri::command]
pub fn capture_disarm(state: State<'_, AppState>, name: String) -> Result<crate::capture::Cleared> {
    let root = state.root()?;
    let outcome = crate::capture::disarm(&root, &name);
    crate::audit::record_with(
        "capture_arm",
        &name,
        crate::audit::Outcome::from(outcome.is_ok()),
        outcome
            .as_ref()
            .ok()
            .map(|c| format!("disarmed, {} deleted", c.deleted)),
    );
    outcome
}

/// The host clock, in the unit and epoch every other source on the axis uses.
///
/// Seconds since the epoch with fractions, which is what the debug bridge's
/// `microtime` writes and what `UNIX_TIMESTAMP` gives back for a statement. A
/// clock that will not read answers zero, which `record_observed` refuses —
/// so the window falls back to the arithmetic rather than pinning the request
/// to 1970, where nothing at all falls inside it.
fn host_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs_f64())
        .unwrap_or(0.0)
}

/// Record one of the project's own commands.
///
/// The same catalogue the quick-command buttons use, so the frontend still
/// names an **id** and never a program — see `quickcmd.rs` for why that rule is
/// the whole security model here. What this adds is the environment: a CLI run
/// defaults to a flat profile on standard error and writes no file, so
/// `SPX_REPORT=full` is what makes it a recording.
#[tauri::command]
pub async fn spx_record_command(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let status = crate::spx::status(&root, &name).await?;
    if !status.enabled || status.active != Some(true) {
        return Err(Error::new(
            Code::Conflict,
            format!("the profiler is not in {name}'s running container"),
        )
        .with_hint(crate::hints::SPX_RECORD_NEEDS_THE_MOUNT));
    }

    let spec = crate::quickcmd::resolve(&root, &name, &id)?;
    if spec.interactive {
        // `artisan tinker` under a profiler is a terminal this app does not own
        // and a report that is written when the person types `exit`. The other
        // ten commands in the catalogue are the ones worth profiling.
        return Err(Error::new(
            Code::Unsupported,
            format!("{} is interactive; a recording has to finish", spec.display),
        ));
    }

    let container = crate::engine::container_name(&name);
    let config = crate::spx::read_config(&root, &name);
    let args = crate::spx::record_argv(&container, &spec.argv, &crate::spx::trigger_env(&config));
    let operation_id = events::next_operation_id("spx");

    app_events::emit(
        &app,
        "build:start",
        serde_json::json!({
            "project": name, "operationId": operation_id, "command": spec.display.clone()
        }),
    );

    // The same two things `spx_record_request` keeps, for the same reason: the
    // keys that already existed, so the one this run writes can be told from
    // them, and the clock on this side of it. A command is a slower subject
    // than a page load — a queue worker or a migration — which makes the
    // arithmetic's unmeasured premise about `exec_ts` cost more here, not less.
    let before: std::collections::HashSet<String> = crate::spx::list(&root, &name)
        .into_iter()
        .map(|report| report.key)
        .collect();
    let opened = host_seconds();

    let handle = app.clone();
    let subject = name.clone();
    let op_id = operation_id.clone();
    tauri::async_runtime::spawn(async move {
        let _ = runner::run_operation(
            &app_events::sink(&handle),
            runner::Operation::docker(
                &op_id,
                &subject,
                ("build:progress", "build:success"),
                &args,
                &root,
            ),
        )
        .await;

        // After the operation, whatever it exited with. A command that failed
        // half way still profiled the half it ran, and that recording is one
        // somebody will open — the failure is often the reason they are looking.
        if let Some(fresh) = crate::spx::list(&root, &subject)
            .into_iter()
            .find(|report| !before.contains(&report.key))
        {
            crate::spx::record_observed(
                &root,
                &subject,
                &fresh.key,
                crate::spx::Observed {
                    from: opened,
                    to: host_seconds(),
                },
            );
        }
    });

    Ok(operation_id)
}

/// Where one recording spent its time.
///
/// Reads the trace half of the pair, which until now only SPX's own web UI
/// could. The list could say a request took 900 ms and nothing about which
/// function held it.
#[tauri::command]
pub fn spx_report(
    state: State<'_, AppState>,
    name: String,
    key: String,
) -> Result<crate::spx::Analysis> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    crate::spx::analyse(&root, &name, &key, crate::spx::HOTSPOTS)
}

/// Build the extension for this project's PHP version.
///
/// A throwaway container of the project's own image, so the ABI cannot
/// disagree with the php-fpm that will load the result — see `spx.rs`. Long
/// enough to belong in the operation console: it installs a compiler, clones a
/// repository and runs `make`.
#[tauri::command]
pub async fn spx_build(app: AppHandle, state: State<'_, AppState>, name: String) -> Result<String> {
    let (root, _busy) = state.project_op(&name)?;

    let file = workspace::project_dir(&root, &name)?.join("stackvo.json");
    let manifest = crate::manifest::read(&file, &name)?;
    let php = manifest.php.as_ref().ok_or_else(|| {
        Error::new(
            Code::Unsupported,
            format!(
                "{name} is a {} project; php-spx is PHP-only",
                manifest.runtime
            ),
        )
    })?;

    let out = crate::spx::build_dir(&root, &php.version);
    std::fs::create_dir_all(&out)
        .map_err(|e| Error::io(format!("creating {}", out.display()), e))?;

    let script = crate::spx::build_script(crate::spx::SOURCE_REF, crate::spx::SOURCE_URL);
    let args = crate::spx::build_args(&crate::spx::image_name(&name), &out, &script);
    let operation_id = events::next_operation_id("spx");

    let outcome = runner::run_operation(
        &app_events::sink(&app),
        runner::Operation::docker(
            &operation_id,
            &name,
            ("spx:progress", "spx:done"),
            &args,
            &root,
        ),
    )
    .await;

    // A build that failed leaves whatever it managed to copy, and `built`
    // treats an extension's presence as proof of a usable build. Clearing it is
    // the difference between "try again" and a mount that stops PHP starting.
    if outcome.is_err() {
        let _ = std::fs::remove_file(crate::spx::extension_path(&root, &php.version));
    }
    outcome.map(|()| operation_id)
}

/// Delete one recorded profile — both halves of it.
#[tauri::command]
pub fn spx_delete(state: State<'_, AppState>, name: String, key: String) -> Result<()> {
    crate::spx::remove(&state.root()?, &name, &key)
}

/// Delete every recorded profile for one project.
#[tauri::command]
pub fn spx_clear(state: State<'_, AppState>, name: String) -> Result<serde_json::Value> {
    let (count, bytes) = crate::spx::clear(&state.root()?, &name)?;
    Ok(serde_json::json!({ "removed": count, "bytes": bytes }))
}

/// Whether Xdebug is asked for, compiled in, and live — three separate answers.
#[tauri::command]
pub async fn xdebug_status(
    state: State<'_, AppState>,
    name: String,
) -> Result<xdebug::XdebugStatus> {
    let root = state.root()?;
    xdebug::status(&root, &name).await
}

/// Turn it on or off for one project.
#[tauri::command]
pub async fn xdebug_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<xdebug::XdebugStatus> {
    let root = state.root()?;

    // The manifest write and the overlay render have to land together: a
    // second toggle interleaving between them would render an overlay from a
    // half-written set of manifests.
    let _busy = state.inflight.acquire("xdebug")?;

    let status = xdebug::set(&root, &name, enabled).await?;
    app_events::emit(
        &app,
        "xdebug:changed",
        serde_json::json!({ "project": name, "enabled": status.enabled }),
    );
    Ok(status)
}

// ------------------------------------------------------------ debug bridge

/// Turn capture on or off, with no container involved.
///
/// A file appears in a directory that is already mounted, and the next request
/// reads it. That is the whole operation — no compose command, no recreate, no
/// waiting for a worker to cycle. It is the difference this feature exists for.
#[tauri::command]
pub async fn debug_bridge_set(
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<()> {
    let root = state.root()?;
    crate::debugbridge::set_enabled(&root, &name, enabled)?;

    // Seeded here rather than on the first poll, and the difference is one
    // second of somebody's attention: switching capture on and dispatching a
    // job straight away is the normal way to use this, and a seed that happens
    // a poll later takes that job's own line as the history to start after.
    // `set_enabled` dropped the cursor, so this writes where the worker is
    // *now* and ingests nothing.
    if enabled {
        crate::queuelog::ingest(&root, &name).await;
    }
    Ok(())
}

/// Events recorded after the `since`th one.
///
/// A cursor rather than a stream, because the producer is a file a container
/// appends to and there is nothing to subscribe to. The count the caller last
/// saw is enough: events are only ever appended, so everything past that index
/// is new, and a caller that missed a poll catches up rather than losing them.
#[tauri::command]
pub async fn debug_bridge_events(
    state: State<'_, AppState>,
    name: String,
    since: Option<usize>,
) -> Result<serde_json::Value> {
    let root = state.root()?;

    // The queue's half, folded into the same file before it is read. Only
    // while capture is on: the worker's log is there either way, and reading a
    // container's output once a second for a project nobody is watching is a
    // cost with no reader. See `queuelog` for why jobs arrive from the host at
    // all.
    if crate::debugbridge::sentinel_path(&root, &name).is_file() {
        crate::queuelog::ingest(&root, &name).await;
    }

    crate::debugbridge::rotate_if_large(&root, &name);

    let all = crate::debugbridge::read_events(&root, &name);
    let since = since.unwrap_or(0);

    // A cursor past the end means the file was cleared or rotated under the
    // caller. Starting again beats returning nothing for ever.
    let start = if since > all.len() { 0 } else { since };
    Ok(serde_json::json!({
        "total": all.len(),
        "events": &all[start..],
    }))
}

#[tauri::command]
pub fn debug_bridge_clear(state: State<'_, AppState>, name: String) -> Result<()> {
    crate::debugbridge::clear(&state.root()?, &name)
}

/// Every project the bridge could serve, and which of them are capturing.
///
/// The question the per-project pane cannot answer: *which* of eight projects
/// just dumped something. That is the same reason the log viewer grew a page —
/// you ask it before you know which project to open — and it is what a page
/// needs in order to poll only the projects worth polling.
///
/// Reads files and one container inspection per project; no engine, no
/// compose. With Docker down every row still reports whether capture is on,
/// because that is a file on the host and true either way.
#[tauri::command]
pub async fn debug_bridge_overview(state: State<'_, AppState>) -> Result<serde_json::Value> {
    let root = state.root()?;
    let mut out = Vec::new();

    // The first thing the pane does is ask for this, so it is where a bridge
    // left behind by an older build gets replaced — before the first poll comes
    // back, and without anybody having to restart a container or know that a
    // bridge is a file at all.
    crate::debugbridge::refresh(&root);

    let Some(projects) = workspace::projects_root(&root) else {
        return Ok(serde_json::json!([]));
    };
    let Ok(dirs) = std::fs::read_dir(&projects) else {
        return Ok(serde_json::json!([]));
    };

    let mut names: Vec<String> = dirs
        .flatten()
        .filter(|d| d.path().is_dir())
        .filter_map(|d| d.file_name().to_str().map(str::to_string))
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();

    for name in names {
        // A project the bridge cannot serve is not a row: the page is a list of
        // places dumps can come from, and a Node project is not one.
        let Ok(status) = crate::debugbridge::status(&root, &name).await else {
            continue;
        };
        if !status.supported {
            continue;
        }
        out.push(serde_json::json!({
            "project": name,
            "enabled": status.enabled,
            "mounted": status.mounted,
            "running": status.running,
            "events": status.events,
        }));
    }

    Ok(serde_json::Value::Array(out))
}

// ------------------------------------------------------------------ profiler

/// What Xdebug is set up to do for this project, and what it has recorded.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilerStatus {
    /// The Xdebug state this is layered on. Profiling is a *mode* of the
    /// existing toggle, not a second switch: the extension has to be compiled
    /// in either way, and two switches for one extension is two states to
    /// explain instead of one.
    pub xdebug: xdebug::XdebugStatus,
    pub mode: xdebug::Mode,
    /// Whether Xdebug's `develop` rides along with that mode.
    ///
    /// Beside the mode rather than inside it because `xdebug.mode` is a list
    /// and `develop` is not an alternative to stepping — it is what makes
    /// `var_dump` readable and puts a stack trace on a warning, and Herd's own
    /// documented configuration pairs the two.
    pub develop: bool,
    /// What `XDEBUG_MODE` is actually set to — `debug`, or `debug,develop`.
    ///
    /// Rendered here rather than in the front end so that the screen and the
    /// overlay cannot disagree about what was applied.
    pub mode_value: String,
    /// The header a request needs when profiling is on: Xdebug is left on
    /// `start_with_request=trigger` so an idle stack does not write a
    /// multi-megabyte file per page load.
    pub trigger: String,
    pub profiles: Vec<crate::profile::ProfileFile>,
    /// Recorded traces. Beside the profiles rather than mixed in with
    /// them: they are read by a different parser and answer a different
    /// question, and a list that interleaved the two would make a person check
    /// the file name to know which view they were about to open.
    pub traces: Vec<crate::profile::ProfileFile>,
    /// Total bytes the profiles hold — this fills a disk fast.
    pub bytes: u64,
    pub directory: String,
}

/// The name Xdebug looks for in a cookie, GET, POST or the environment.
const TRIGGER: &str = "XDEBUG_TRIGGER";

#[tauri::command]
pub async fn profiler_status(state: State<'_, AppState>, name: String) -> Result<ProfilerStatus> {
    let root = state.root()?;
    let profiles = crate::profile::list(&root, &name)?;
    let traces = crate::trace::list(&root, &name)?;

    let config = xdebug::read_config(&root, &name);

    Ok(ProfilerStatus {
        bytes: profiles.iter().chain(traces.iter()).map(|p| p.bytes).sum(),
        directory: crate::profile::host_dir(&root, &name).display().to_string(),
        mode: config.mode,
        develop: config.develop,
        mode_value: xdebug::mode_value(config.mode, config.develop),
        trigger: TRIGGER.to_string(),
        xdebug: xdebug::status(&root, &name).await?,
        profiles,
        traces,
    })
}

/// Switch between stepping and profiling.
///
/// Not a set: the two modes want opposite start triggers — stepping wants to
/// connect on the next request, profiling wants a trigger so an idle stack does
/// not fill the disk — so `debug,profile` would have to break one of them.
#[tauri::command]
pub async fn profiler_set_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    mode: xdebug::Mode,
    develop: Option<bool>,
) -> Result<ProfilerStatus> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.join("stackvo.json").is_file() {
        return Err(Error::not_found(format!("project {name}")));
    }

    let _busy = state.inflight.acquire("xdebug")?;

    let path = xdebug::mode_path(&root, &name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;
    }
    // Absent means "leave it as it was", not "off": the mode picker and the
    // develop switch are two controls over one file, and a picker that silently
    // cleared the other one every time it was used would be a setting nobody
    // could keep.
    let develop = develop.unwrap_or_else(|| xdebug::read_config(&root, &name).develop);
    let text = serde_json::to_string_pretty(&xdebug::ModeConfig { mode, develop })
        .map_err(|e| Error::new(Code::IoError, format!("serialising the mode: {e}")))?;
    crate::atomic::write(&path, &format!("{text}\n"))?;

    // So the ini and the overlay exist before the next compose call rather than
    // being written by it — and so the reply describes a state that is real.
    xdebug::sync(&root);

    app_events::emit(
        &app,
        "xdebug:changed",
        serde_json::json!({ "project": name, "mode": mode }),
    );
    profiler_status(state, name).await
}

/// One recorded profile, aggregated.
#[tauri::command]
pub fn profiler_read(
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<crate::profile::Report> {
    crate::profile::read(&state.root()?, &name, &id)
}

/// The same profile as a call tree, for the flame view.
///
/// `profiler_read` answers "where did the time go" — a table of the
/// costliest functions — and cannot answer "what called that", which is the
/// question a flame view exists for. Separate from `profiler_read` rather than
/// a field on it: the table is what the pane opens with and the tree is
/// thousands of nodes, so a page that only wanted the top sixty would carry the
/// whole graph across the boundary to ignore it.
///
/// A call tree and not, strictly, a flame graph — see [`crate::profile::call_tree`]
/// for what cachegrind holds and what it does not.
#[tauri::command]
pub fn profiler_tree(
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<Vec<crate::profile::Frame>> {
    let report = crate::profile::read(&state.root()?, &name, &id)?;
    Ok(crate::profile::call_tree(&report))
}

/// One recorded trace, folded into a flame graph.
///
/// And the reason it can be called one. `profiler_tree` draws what
/// cachegrind holds — summed edges, so a function called from two places is one
/// box carrying both — and says so. A trace holds the stacks themselves, so the
/// same function under two callers is two boxes with their own widths, which is
/// what a flame graph means.
#[tauri::command]
pub fn profiler_flame(
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<crate::trace::Flame> {
    crate::trace::read(&state.root()?, &name, &id)
}

#[tauri::command]
pub fn profiler_delete(state: State<'_, AppState>, name: String, id: String) -> Result<()> {
    let root = state.root()?;
    // One button on a list that holds both kinds. Which parser reads a file is
    // this app's business, not something to make somebody choose from a menu.
    if id.starts_with(crate::trace::PREFIX) {
        return crate::trace::delete(&root, &name, &id);
    }
    crate::profile::delete(&root, &name, &id)
}

/// Remove every recorded profile **and trace**. Returns how many, and how much
/// was freed.
///
/// Both, because they share a directory and a disk: a "clear" that left the
/// traces behind would report freeing thirty megabytes while the folder still
/// held three hundred, which is the kind of number people plan around.
#[tauri::command(async)]
pub fn profiler_clear(state: State<'_, AppState>, name: String) -> Result<serde_json::Value> {
    let root = state.root()?;
    let (mut removed, mut freed) = crate::profile::clear(&root, &name)?;

    let dir = crate::profile::host_dir(&root, &name);
    for file in crate::trace::list(&root, &name)? {
        if std::fs::remove_file(dir.join(&file.id)).is_ok() {
            removed += 1;
            freed += file.bytes;
        }
    }
    Ok(serde_json::json!({ "removed": removed, "freed": freed }))
}

// ------------------------------------------------ the performance layer

/// What this project's heavy directories cost, and where they live.
#[tauri::command]
pub async fn perf_status(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::perf::Layer>> {
    crate::perf::status(&state.root()?, &name).await
}

/// Move one directory into a named volume, or put it back on the host.
///
/// The order matters and is the whole of why this is a command rather than two:
/// **the copy happens before the setting is written**. A setting saved first and
/// a failed copy afterwards leaves a project configured to read an empty volume
/// — which is a site that 500s on the next request, from a switch that reported
/// success.
///
/// Turning it *off* copies nothing and deletes nothing. The volume stays where
/// it is until somebody says otherwise (`perf_forget`), because what is in it
/// may be the only copy of a `vendor/` that took ten minutes to build.
#[tauri::command]
pub async fn perf_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    path: String,
    enabled: bool,
) -> Result<Vec<crate::perf::Layer>> {
    let root = state.root()?;
    crate::perf::checked_path(&path)?;
    let _busy = state.inflight.acquire("perf")?;

    if enabled {
        // Seeding first, and only when the host has something to seed from: a
        // project whose dependencies are not installed yet has nothing to lose
        // and the tooling will fill the volume itself.
        let source = workspace::project_dir(&root, &name)?.join(&path);
        if source.is_dir() {
            crate::perf::seed(&root, &name, &path).await?;
        }
    }

    let mut config = crate::perf::read(&root, &name);
    config.volumes.retain(|p| p != &path);
    if enabled {
        config.volumes.push(path.clone());
        config.volumes.sort();
    }
    crate::perf::write(&root, &name, &config)?;

    // So the overlay exists before the next compose call rather than being
    // written by it, and so the reply describes a state that is real.
    crate::perf::sync(&root);

    app_events::emit(
        &app,
        "perf:changed",
        serde_json::json!({ "project": name, "path": path, "enabled": enabled }),
    );
    crate::perf::status(&root, &name).await
}

/// Copy a volume back onto the host so an editor can index it.
#[tauri::command]
pub async fn perf_export(
    state: State<'_, AppState>,
    name: String,
    path: String,
) -> Result<serde_json::Value> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("perf")?;
    let bytes = crate::perf::export(&root, &name, &path).await?;
    Ok(serde_json::json!({ "bytes": bytes }))
}

/// Delete the volume. Separate from turning the layer off, deliberately.
#[tauri::command]
pub async fn perf_forget(
    state: State<'_, AppState>,
    name: String,
    path: String,
) -> Result<Vec<crate::perf::Layer>> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("perf")?;
    crate::perf::drop_volume(&name, &path).await?;
    crate::perf::status(&root, &name).await
}

// ----------------------------------------------------------------- php.ini

/// The project's PHP overrides: what is on disk, what the container has, and
/// whether the two agree — three separate answers, like Xdebug's.
#[tauri::command]
pub async fn php_ini_status(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::phpini::PhpIniStatus> {
    let root = state.root()?;
    crate::phpini::status(&root, &name).await
}

/// Write directives. `null` removes one; removing the last removes the file.
#[tauri::command]
pub async fn php_ini_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    patch: std::collections::BTreeMap<String, Option<String>>,
) -> Result<crate::phpini::PhpIniStatus> {
    let root = state.root()?;

    // The file write and the overlay render have to land together, for the same
    // reason as Xdebug: a second edit interleaving between them would render an
    // overlay from a half-written set of files.
    let _busy = state.inflight.acquire("php_ini")?;

    let status = crate::phpini::set(&root, &name, &patch).await?;
    app_events::emit(
        &app,
        "php_ini:changed",
        serde_json::json!({ "project": name, "exists": status.exists }),
    );
    Ok(status)
}

/// Change the manifest's PHP line the way a verify finding asks: the version,
/// the extensions, or both.
///
/// The write half of two findings. `phpVersion` says `composer.json` resolves
/// to a PHP the manifest does not name; `phpExtension` says it requires an
/// extension the manifest does not build in. Both repairs were a sentence
/// telling somebody which line of which file to edit, and the sentence was
/// right every time — which is what makes it a button.
///
/// Through `manifest::read_committed` and `manifest::write`, the path
/// `doctor_drop_extension` takes: the committed file, never the overlay, so a
/// repair cannot carry this machine's overrides into the team's manifest. A
/// version this install does not build is refused rather than written — the
/// next verify would only say so, and a repair that creates the finding beside
/// it is not one. Nothing is rebuilt: the image is now behind the manifest,
/// and the report this returns says so on its `built` line.
#[tauri::command]
pub async fn project_php_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    version: Option<String>,
    add_extensions: Option<Vec<String>>,
) -> Result<crate::verify::Report> {
    let root = state.root()?;

    // The same guard the doctor's manifest edit takes: a write races the
    // watcher, and two repairs pressed quickly must not interleave.
    let _busy = state.inflight.acquire("doctor")?;

    let file = workspace::project_dir(&root, &name)?.join("stackvo.json");
    let mut manifest = manifest::read_committed(&file, &name)?;
    let php = manifest
        .php
        .as_mut()
        .ok_or_else(|| Error::new(Code::Unsupported, format!("{name} has no PHP block")))?;

    let mut changed = false;

    if let Some(version) = version
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        let supported = Env::load(&root)
            .map(|env| env.list("SUPPORTED_LANGUAGES_PHP_VERSIONS"))
            .unwrap_or_default();
        if !supported.is_empty() && !supported.contains(&version) {
            return Err(Error::new(
                Code::InvalidInput,
                format!(
                    "PHP {version} is not one this install builds ({})",
                    supported.join(", ")
                ),
            ));
        }
        if php.version != version {
            php.version = version;
            changed = true;
        }
    }

    for extension in add_extensions.unwrap_or_default() {
        // Spelled the way the manifest spells them, and never twice.
        let extension = extension.trim().to_ascii_lowercase();
        if extension.is_empty()
            || php
                .extensions
                .iter()
                .any(|have| have.eq_ignore_ascii_case(&extension))
        {
            continue;
        }
        php.extensions.push(extension);
        changed = true;
    }

    // Already as asked is not an error: the state the caller wanted is the
    // state on disk, and the fresh report below is the whole of the answer.
    if changed {
        manifest::write(&file, &manifest)?;
        app_events::emit(
            &app,
            "manifest:changed",
            serde_json::json!({ "project": name, "reason": "php-set" }),
        );
    }

    crate::verify::verify_project(&root, &name).await
}

/// Whether Octane is what serves this project, and whether the reload is armed.
///
/// ## The bug this answers
///
/// Octane boots the application once and keeps it in memory, so an edited file
/// changes nothing — a route added to `routes/web.php` does not exist until the
/// workers are replaced, and the developer reloads the page, sees a 404, and
/// goes looking for the mistake in their own code.
///
/// Laravel's answer is `octane:start --watch`, and its price is Node and
/// chokidar **inside the image**: a second file watcher polling a bind mount
/// this application is already watching. So the answer here is one action,
/// `octane:reload`, optionally attached to the watcher that is already running.
/// It adds nothing to the image. See [`crate::octane`].
#[tauri::command]
pub async fn octane_status(state: State<'_, AppState>, name: String) -> Result<OctaneStatus> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;
    // The workspace's own default, through the one derivation there is: a
    // second reading of `SUPPORTED_SERVERS_DEFAULT` here is how one setting
    // grew three answers the last time (`config::DEFAULT_SERVER`).
    let default = crate::config::Env::load(&root)?.default_server();
    let server = manifest.server_or(&default).to_string();

    Ok(OctaneStatus {
        octane: crate::octane::is_octane(&server),
        server,
        auto_reload: crate::octane::enabled_in(&prefs_get()?, &name),
        watched: crate::octane::WATCHED
            .iter()
            .map(|s| s.to_string())
            .collect(),
    })
}

/// What this project's server is, and whether saves reload it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OctaneStatus {
    /// What the manifest says serves it, resolved through the workspace default
    /// — the one derivation, so the pane and the generator cannot disagree.
    pub server: String,
    /// Whether that server is one `octane:start` drives. `nginx`, `apache` and
    /// `caddy` read the file on every request, so there is nothing to reload
    /// and the button is not offered.
    pub octane: bool,
    pub auto_reload: bool,
    /// The paths a save has to be under to count. Octane's own watch list,
    /// reported so the pane can say what it reacts to rather than describe it.
    pub watched: Vec<String>,
}

/// Turn the automatic reload on or off for one project.
///
/// **Off by default, and the default cannot be anything else**: a reload that
/// arrives while a request is being served kills that request. Somebody has to
/// decide that is a trade they want.
///
/// A preference rather than a manifest field. The manifest travels with the
/// repository and describes what the project *is*; this is what one developer
/// wants on one machine, and a colleague should not inherit it from a `git
/// pull`.
#[tauri::command]
pub async fn octane_auto_reload(
    _state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<OctaneStatus> {
    let mut map = prefs_get()?
        .get(crate::octane::PREF_KEY)
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(object) = map.as_object_mut() {
        object.insert(name.clone(), serde_json::Value::Bool(enabled));
    }
    // The whole map in one key: `prefs_set` merges shallowly, so sending only
    // this project's entry would drop every other project's.
    prefs_set(serde_json::json!({ crate::octane::PREF_KEY: map }))?;

    octane_status(_state, name).await
}

/// Replace this project's Octane workers now.
///
/// `octane:reload` rather than a restart: the server replaces its workers and
/// the socket stays open, so nothing outside notices beyond the requests that
/// were already in flight.
#[tauri::command]
pub async fn octane_reload(state: State<'_, AppState>, name: String) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    if !engine::inspect(&name)
        .await
        .map(|d| d.running)
        .unwrap_or(false)
    {
        return Err(Error::new(Code::Conflict, format!("{name} is not running"))
            .with_hint(crate::hints::START_PROJECT_FOR_COMMANDS));
    }

    let mut lines = Vec::new();
    let output = runner::stream(
        "docker",
        &crate::octane::reload_args(&name),
        &root,
        |line| {
            lines.push(line.to_string());
        },
    )
    .await?;

    if !output.success {
        return Err(Error::new(
            Code::Conflict,
            format!("octane:reload failed: {}", lines.join("\n")),
        ));
    }
    Ok(lines.join("\n"))
}

/// What it would take for `stackvo artisan dusk` to work here.
///
/// ## Two pieces, and neither works without the other
///
/// The **sidecar** is not the hard half: `imports.rs` already recognises Sail's
/// `selenium` service by name and the manifest has supported sidecars since
/// W-01, so a chromium container can be expressed today.
///
/// The hard half is the one no `docker-compose.yml` fixes. Dusk drives a
/// browser and that browser has to open `https://<domain>` — from inside a
/// container that does not know this machine's certificate authority. A test
/// that falls over on a certificate warning is a failure that reads as an
/// application bug, and the developer goes looking in their own code.
///
/// Nothing here runs a test suite. See [`crate::dusk`].
#[tauri::command]
pub async fn dusk_plan(state: State<'_, AppState>, name: String) -> Result<crate::dusk::Plan> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let (_, deps) = read_dependencies(&root, &name)?;

    let manifest = manifest::read(&dir.join("stackvo.json"), &name).ok();
    let domain = manifest
        .as_ref()
        .and_then(|m| m.domain.clone())
        .unwrap_or_else(|| name.clone());
    let declared = manifest
        .as_ref()
        .is_some_and(|m| m.sidecars.get(crate::dusk::SIDECAR_ID).is_some());

    let container = crate::sidecar::container_name(&name, crate::dusk::SIDECAR_ID);
    let running = engine::stackvo_containers()
        .await
        .ok()
        .and_then(|c| c.values().find(|i| i.name == container).map(|i| i.running))
        .unwrap_or(false);

    Ok(crate::dusk::plan(
        &dir,
        &name,
        &domain,
        &deps,
        declared,
        running,
        // Dusk hits a real database rather than a transaction that gets rolled
        // back, and a branch with a database of its own is this application's
        // own answer to that. Reported, never done for somebody.
        crate::worktree::login_of(&root, &name).is_some(),
    ))
}

/// Declare the browser container, and write Dusk's environment file.
///
/// Two writes, both of them refusals as much as writes: the sidecar is written
/// into `stackvo.json` through the type the manifest reader itself produces, so
/// a block written here is one the reader accepts; and `.env.dusk.local` is
/// written **only when it is not already there**, because that file overrides
/// the project's `.env` for the length of a run and overwriting somebody's copy
/// would silently change what their suite tests.
///
/// The project's `DuskTestCase` is not touched. The driver, the window size and
/// the Chrome flags are the repository's code, and this application does not
/// write PHP into somebody's tests.
#[tauri::command]
pub async fn dusk_apply(state: State<'_, AppState>, name: String) -> Result<crate::dusk::Plan> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;

    {
        let _busy = state.inflight.acquire(format!("project:{name}"))?;
        let path = dir.join("stackvo.json");
        let mut manifest = manifest::read_committed(&path, &name)?;
        manifest
            .sidecars
            .insert(crate::dusk::SIDECAR_ID, crate::dusk::sidecar());
        manifest::write(&path, &manifest)?;
    }

    let env_path = dir.join(crate::dusk::ENV_FILE);
    if !env_path.is_file() {
        let domain = manifest::read(&dir.join("stackvo.json"), &name)
            .ok()
            .and_then(|m| m.domain)
            .unwrap_or_else(|| name.clone());
        crate::atomic::write(&env_path, &crate::dusk::env_file(&name, &domain))?;
    }

    crate::audit::record_with(
        "dusk_apply",
        &name,
        crate::audit::Outcome::Ok,
        Some(crate::dusk::image()),
    );

    dusk_plan(state, name).await
}

/// One step of the trust step, and what it said.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuskTrustStep {
    pub id: String,
    /// The whole line, so the pane can show what was run rather than describe
    /// it. Nothing parses this back.
    pub command: String,
    pub ok: bool,
    /// Whatever the command said, merged in arrival order.
    pub output: String,
    /// A failure here does not make the ones after it wrong.
    pub optional: bool,
}

/// Teach the browser's container to trust this machine's certificate authority.
///
/// ## Why this is three results and not one boolean
///
/// The CA has to reach two places inside that container, and they fail
/// separately: the **system bundle**, which is what `curl` and the JVM read,
/// and the **NSS database**, which is what Chromium reads. The second needs a
/// tool that is not in every image, so it is reported as itself rather than
/// folded into "trust failed" — a step that says `certutil: not found` is a
/// sentence somebody can act on.
///
/// ## And why it has to be done again
///
/// It writes into the container's writable layer, so **recreating the container
/// loses it**. That is a property of the approach rather than a bug in it, it
/// is not hidden, and the pane says so beside the button.
#[tauri::command]
pub async fn dusk_trust(state: State<'_, AppState>, name: String) -> Result<Vec<DuskTrustStep>> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let ca = crate::certs::ca_path(&root);
    if !ca.is_file() {
        return Err(Error::new(
            Code::NotFound,
            "this machine has no certificate authority yet".to_string(),
        ));
    }

    let container = crate::sidecar::container_name(&name, crate::dusk::SIDECAR_ID);
    let up = engine::stackvo_containers()
        .await
        .ok()
        .and_then(|c| c.values().find(|i| i.name == container).map(|i| i.running))
        .unwrap_or(false);
    if !up {
        return Err(Error::new(
            Code::Conflict,
            format!("{container} is not running"),
        ));
    }

    let mut out = Vec::new();
    for step in crate::dusk::trust_steps(&name, &ca.display().to_string()) {
        let mut lines = Vec::new();
        let result = runner::stream("docker", &step.args, &root, |line| {
            lines.push(line.to_string());
        })
        .await;

        let ok = result.as_ref().map(|o| o.success).unwrap_or(false);
        if let Err(error) = &result {
            lines.push(error.message.clone());
        }

        out.push(DuskTrustStep {
            id: step.id.to_string(),
            command: format!("docker {}", step.args.join(" ")),
            ok,
            output: lines.join("\n"),
            optional: step.optional,
        });

        // A required step that failed makes the ones after it meaningless: an
        // `update-ca-certificates` over a file that was never copied would
        // report success over nothing.
        if !ok && !step.optional {
            break;
        }
    }

    crate::audit::record_with(
        "dusk_trust",
        &name,
        crate::audit::Outcome::from(out.iter().all(|s| s.ok || s.optional)),
        None,
    );
    Ok(out)
}

/// The MCP servers this project itself publishes, and whether they are
/// registered in a way that can start here.
///
/// ## The break this reports
///
/// `php artisan boost:install` writes a `.mcp.json` into the project holding
/// **`php artisan boost:mcp`** — a command line that assumes a `php` on the
/// host. There is none, by decision (`tooling.rs`), so Laravel's own installer
/// leaves a configuration that cannot start, and the failure shows up in
/// somebody's assistant rather than in the tool that wrote it.
///
/// Three of the project's own files are read and nothing else: `composer.lock`
/// for whether the packages are even installed, `routes/ai.php` for the servers
/// this project registered by name, and the per-project client configurations
/// for what stands today. No network. Nothing is changed — the repair is
/// [`boost_register`], with its own press.
#[tauri::command]
pub async fn boost_status(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::boost::Report> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let (_, deps) = read_dependencies(&root, &name)?;

    // The domain is the manifest's, and its absence is not an error: a project
    // that has never been generated has no domain yet, and the only thing that
    // costs is the URL beside a `Mcp::web()` route.
    let domain = manifest::read(&dir.join("stackvo.json"), &name)
        .ok()
        .and_then(|m| m.domain);

    Ok(crate::boost::report(
        &dir,
        &engine::container_name(&name),
        domain.as_deref(),
        &deps,
    ))
}

/// Point one client configuration at the server inside the container.
///
/// Read, replace one entry, write back — [`crate::agents`]'s three rules,
/// borrowed whole: a file that does not parse is refused rather than rewritten,
/// everything else in it survives, and the previous contents are kept beside it
/// as `.stackvo-backup`. An entry that already runs this server keeps the name
/// it had, because a renamed entry is a second server in somebody's client
/// rather than a repaired first one.
#[tauri::command]
pub async fn boost_register(
    state: State<'_, AppState>,
    name: String,
    file: String,
    server: String,
) -> Result<String> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;

    let Some(target) = crate::boost::file(&file) else {
        return Err(Error::new(
            Code::InvalidInput,
            format!("unknown configuration file {file}"),
        ));
    };
    let Some(server) = crate::boost::Server::parse_id(&server) else {
        return Err(Error::new(
            Code::InvalidInput,
            format!("unknown server {server}"),
        ));
    };

    let path = dir.join(target.path);
    crate::atomic::rewrite_with_backup(&path, |existing| {
        crate::boost::register(
            existing,
            target.shape,
            &engine::container_name(&name),
            &server,
        )
    })?;

    crate::audit::record_with(
        "boost_register",
        &name,
        crate::audit::Outcome::Ok,
        Some(format!("{} — {}", target.path, server.id())),
    );

    Ok(path.display().to_string())
}
