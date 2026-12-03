use super::*;

// ---------------------------------------------------------------- metrics

#[tauri::command]
pub fn host_stats(state: State<'_, AppState>) -> Result<HostStats> {
    let mut sampler = recover(&state.sampler);
    Ok(sampler.sample())
}

#[tauri::command]
pub async fn docker_system_resources() -> Result<SystemResources> {
    engine::system_resources().await
}

/// Which stack member holds the bytes — the per-project answer the aggregate
/// numbers in `docker_system_resources` cannot give.
#[tauri::command]
pub async fn docker_disk_usage() -> Result<Vec<engine::DiskOwner>> {
    engine::disk_attribution().await
}

// ---------------------------------------------------------------- inspect

#[tauri::command]
pub async fn container_inspect(name: String) -> Result<engine::ContainerDetails> {
    engine::inspect(&name).await
}

#[tauri::command]
pub async fn container_stats(name: String) -> Result<engine::ContainerStats> {
    engine::container_stats(&name).await
}

// ---------------------------------------------------------------- logs

#[tauri::command]
pub async fn container_logs_open(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    tail: Option<u32>,
    follow: Option<bool>,
) -> Result<String> {
    use futures_util::StreamExt;

    let stream_id = events::next_operation_id("logs");
    let stream = engine::logs_stream(&name, tail.unwrap_or(200), follow.unwrap_or(true))?;

    let handle = {
        let app = app.clone();
        let stream_id = stream_id.clone();
        let container = name.clone();

        tokio::spawn(async move {
            futures_util::pin_mut!(stream);
            while let Some(line) = stream.next().await {
                app_events::emit(
                    &app,
                    "logs:line",
                    events::LogLineEvent {
                        stream_id: stream_id.clone(),
                        container: container.clone(),
                        line: line.text,
                        stream: line.stream.to_string(),
                        source: None,
                        historic: None,
                    },
                );
            }
            // A non-following tail ends on its own; tell the UI so it can stop
            // showing a live indicator.
            app_events::emit(
                &app,
                "logs:closed",
                serde_json::json!({ "streamId": stream_id }),
            );
        })
        .abort_handle()
    };

    recover(&state.log_streams).insert(stream_id.clone(), handle);

    Ok(stream_id)
}

#[tauri::command]
pub fn container_logs_close(state: State<'_, AppState>, stream_id: String) -> Result<()> {
    if let Some(handle) = recover(&state.log_streams).remove(&stream_id) {
        handle.abort();
    }
    Ok(())
}

/// The log files this project writes, as opposed to what its container prints.
///
/// Deliberately engine-free: these are read from the host, and a container that
/// died during boot is exactly when its log matters and exactly when there is
/// nothing left to `docker exec` into.
#[tauri::command]
pub fn app_logs(state: State<'_, AppState>, name: String) -> Result<Vec<applog::LogFile>> {
    applog::candidates(&state.root()?, &name)
}

/// How often a followed file is checked for new bytes.
///
/// Polled rather than watched: a filesystem notification still only tells you
/// *that* something changed, so the read-the-delta path has to exist either
/// way, and one `stat` twice a second is cheaper than a watcher per open file.
const APP_LOG_POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// Follow one of those files, emitting the same events a container stream does.
///
/// The event shape is shared with `container_logs_open` on purpose: the viewer
/// renders one kind of line, and giving files their own event pair would have
/// meant a second listener in the frontend that could drift from the first.
#[tauri::command]
pub async fn app_log_open(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    id: String,
    tail_bytes: Option<u64>,
) -> Result<String> {
    let root = state.root()?;
    // Resolved before the task is spawned, so a bad id is an error the caller
    // gets rather than a stream that opens and immediately says nothing.
    let path = applog::resolve(&root, &name, &id)?;

    let stream_id = events::next_operation_id("applog");
    let (text, mut offset) = applog::tail(&path, tail_bytes.unwrap_or(64 * 1024))?;

    let handle = {
        let app = app.clone();
        let stream_id = stream_id.clone();
        let subject = name.clone();

        tokio::spawn(async move {
            let emit = |chunk: &str| {
                for line in chunk.lines() {
                    app_events::emit(
                        &app,
                        "logs:line",
                        events::LogLineEvent {
                            stream_id: stream_id.clone(),
                            container: subject.clone(),
                            line: line.to_string(),
                            // A file has one stream. Reporting stdout keeps the
                            // renderer's stderr colouring meaningful instead of
                            // painting whole files red.
                            stream: "stdout".to_string(),
                            // One file, named once when the stream opened.
                            source: None,
                            historic: None,
                        },
                    );
                }
            };

            emit(&text);

            loop {
                tokio::time::sleep(APP_LOG_POLL).await;
                match applog::read_since(&path, offset) {
                    Ok((chunk, next)) => {
                        offset = next;
                        if !chunk.is_empty() {
                            emit(&chunk);
                        }
                    }
                    // The file was deleted under us — a rotation that renamed
                    // rather than truncated. Stop rather than spin on an error
                    // once every poll for as long as the pane stays open.
                    Err(_) => break,
                }
            }

            app_events::emit(
                &app,
                "logs:closed",
                serde_json::json!({ "streamId": stream_id }),
            );
        })
        .abort_handle()
    };

    recover(&state.log_streams).insert(stream_id.clone(), handle);

    Ok(stream_id)
}

// --------------------------------------------------- across every project

/// Every log file every project writes, newest first.
///
/// The picker for the cross-project tail, and — because it needs no engine —
/// the one list in the app that is complete with Docker stopped.
#[tauri::command]
pub fn app_logs_all(state: State<'_, AppState>) -> Result<Vec<applog::ProjectLogFile>> {
    applog::candidates_all(&state.root()?)
}

/// How often the fanout re-discovers files.
///
/// Rediscovery is not free the way a `stat` is — it walks the log directories
/// of every project — so it runs on its own, much slower clock than the read.
/// Thirty seconds is the largest gap that still feels immediate when a daily
/// channel rolls over or a project is created while the pane is open.
const FANOUT_SCAN: std::time::Duration = std::time::Duration::from_secs(30);

/// Follow every project at once.
///
/// Live only, and deliberately: see `applog::Fanout`. Nothing here parses a
/// timestamp, so the only ordering this can honestly claim across files is the
/// order the bytes arrive in — true for new output, invented for old. History
/// stays in the per-project viewer, which reads one file and can show all of
/// it. Closed with `container_logs_close`, like every other stream.
#[tauri::command]
pub async fn app_logs_all_open(
    app: AppHandle,
    state: State<'_, AppState>,
    projects: Option<Vec<String>>,
) -> Result<FanoutStream> {
    let root = state.root()?;
    let only = projects.unwrap_or_default();

    // The first scan happens before the task is spawned, and its result is
    // *returned* rather than emitted. An event would race the caller: the task
    // can emit before the frontend has the stream id it filters events by, and
    // the coverage line would then stay blank until the next rediscovery
    // thirty seconds later. Only updates are events, because only updates have
    // somewhere to arrive.
    let mut fanout = applog::Fanout::new(&root);
    let first = fanout.scan(&only);

    let stream_id = events::next_operation_id("applog");

    let handle = {
        let app = app.clone();
        let stream_id = stream_id.clone();

        tokio::spawn(async move {
            let mut since_scan = std::time::Duration::ZERO;
            loop {
                tokio::time::sleep(APP_LOG_POLL).await;

                for line in fanout.poll() {
                    app_events::emit(
                        &app,
                        "logs:line",
                        events::LogLineEvent {
                            stream_id: stream_id.clone(),
                            container: line.project,
                            line: line.text,
                            stream: "stdout".to_string(),
                            source: Some(line.id),
                            // The seed, so the UI can draw the live boundary
                            // after it rather than passing old lines off as
                            // output that just arrived.
                            historic: line.historic.then_some(true),
                        },
                    );
                }

                since_scan += APP_LOG_POLL;
                if since_scan >= FANOUT_SCAN {
                    since_scan = std::time::Duration::ZERO;
                    // Scanned *after* the poll, so the files being dropped this
                    // round have already given up their last lines.
                    let scan = fanout.scan(&only);
                    app_events::emit(
                        &app,
                        "logs:sources",
                        serde_json::json!({
                            "streamId": stream_id,
                            "followed": scan.followed,
                            "total": scan.total,
                            "projects": scan.projects,
                        }),
                    );
                }
            }
        })
        .abort_handle()
    };

    recover(&state.log_streams).insert(stream_id.clone(), handle);

    Ok(FanoutStream {
        stream_id,
        followed: first.followed,
        total: first.total,
        projects: first.projects,
    })
}

/// An open fanout, with the coverage it starts on.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanoutStream {
    pub stream_id: String,
    /// Files being followed now.
    pub followed: usize,
    /// Files that exist. Larger than `followed` means the 60-file cap bit.
    pub total: usize,
    pub projects: usize,
}

// ---------------------------------------------------------- crash reports

/// Crash reports this install has not been told about yet.
///
/// `PRIVACY.md` promises no telemetry and no crash reporting service, and this
/// keeps that promise exactly: nothing leaves the machine. What it fixes is
/// that the application could crash, write a perfectly good report, and never
/// mention it — so somebody who would happily have attached one to a bug report
/// never learned there was anything to attach.
///
/// Read-only, and cheap: a directory listing of at most ten files.
#[tauri::command]
pub fn crash_reports() -> Result<Vec<crate::crash::Report>> {
    Ok(crate::crash::unseen())
}

/// Record that the notice has been shown, so it does not repeat every launch.
///
/// Separate from reading them, because the two are different moments: the
/// window asks on open and marks when the person has actually seen the line.
/// Marking on read would dismiss a notice nobody looked at — which is the same
/// as not having one.
#[tauri::command]
pub fn crash_reports_seen() -> Result<()> {
    crate::crash::mark_seen();
    Ok(())
}

// ---------------------------------------------------------------- stats history

/// Recorded CPU/memory samples for a container.
///
/// The web UI kept these in memory in the dashboard container, so the history
/// died whenever that container restarted. Here it lives in the app's own data
/// directory and survives restarts of both the app and the stack.
#[tauri::command]
pub fn container_stats_history(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<serde_json::Value>> {
    let history = recover(&state.stats_history);

    Ok(history
        .get(&engine::container_name(&name))
        .map(|samples| {
            samples
                .iter()
                .map(|(t, cpu, mem)| serde_json::json!({ "t": t, "cpu": cpu, "memory": mem }))
                .collect()
        })
        .unwrap_or_default())
}

// ---------------------------------------------------------------- preflight

/// Everything that has to be true before the app can do its job.
///
/// Called before the first screen: the alternative is an app that opens on an
/// empty dashboard and answers every click with a different error.
#[tauri::command]
pub async fn preflight() -> crate::preflight::Preflight {
    crate::preflight::run().await
}

/// Do the one thing a fixable requirement needs.
///
/// Audited for `mkcert` and only for `mkcert`: that arm fetches an executable
/// over the network and leaves it where a shell will run it, which is the act
/// `tooling_install` is audited for — and a trail whose answer to "did this
/// machine download a binary" depends on which screen the button was on is a
/// trail that answers nothing. Creating a Docker network is not that.
#[tauri::command]
pub async fn preflight_fix(id: String) -> Result<()> {
    let outcome = crate::preflight::fix(&id).await;
    if id == "mkcert" {
        crate::audit::record(
            "tooling_install",
            &id,
            crate::audit::Outcome::from(outcome.is_ok()),
        );
    }
    outcome
}

// ------------------------------------------------------------------ doctor

/// The full diagnosis: the boot gate's rows plus the failures that arrive
/// later — a port already taken (named), hosts entries missing, generated
/// config older than its inputs, disk held by unused images and volumes.
///
/// Each finding pairs with a repair the app already knows how to do:
/// `preflight_fix`, `hosts_apply` (behind its reviewed diff), `generate_run`,
/// `docker_prune`. The report only diagnoses; every repair stays behind its
/// own command so the confirmation flows are not bypassed.
#[tauri::command]
pub async fn doctor(state: State<'_, AppState>) -> Result<crate::doctor::Doctor> {
    let root = state.root().ok();
    Ok(crate::doctor::run(root.as_deref()).await)
}

/// Remove an extension the build cannot install, and re-report.
///
/// The one repair in this panel that changes a file the *user* wrote, which is
/// why it is worth being exact about what it does: **nothing about the running
/// stack changes.** The generator already drops the extension silently, so it
/// is already missing from every built container — this only stops the manifest
/// claiming something the container never had.
#[tauri::command]
pub async fn doctor_drop_extension(
    app: AppHandle,
    state: State<'_, AppState>,
    subject: String,
    extension: String,
) -> Result<crate::doctor::Doctor> {
    let root = state.root()?;

    // `.env` has several writers, and a manifest edit races the watcher.
    let _busy = state.inflight.acquire("doctor")?;

    crate::doctor::drop_extension(&root, &subject, &extension)?;

    app_events::emit(
        &app,
        "manifest:changed",
        serde_json::json!({ "project": subject, "reason": "extension-removed" }),
    );

    Ok(crate::doctor::run(Some(&root)).await)
}

/// Everything a bug report needs, written to a file the user chose.
///
/// `logs_info` above can point at the log folder, and that was the whole of the
/// support story: find the newest of seven daily files, know that the doctor
/// output is a separate thing, remember the version and the platform. Most
/// people attach one log and the first reply asks for the other four things.
///
/// `path` comes from the system save dialog, like `mail_attachment_save`'s —
/// the front end names no destination this process did not receive from the
/// user. Everything that goes in is masked on the way; `diagnostics` explains
/// why it is masked twice.
#[tauri::command]
pub async fn diagnostics_bundle(
    state: State<'_, AppState>,
    path: String,
) -> Result<crate::diagnostics::Bundle> {
    // Best effort on the workspace: a bundle from a machine with no workspace
    // selected is exactly the bundle somebody needs when the app will not get
    // that far, so a missing root narrows the contents rather than refusing.
    let root = state.root().ok();
    crate::diagnostics::write(root.as_deref(), std::path::Path::new(&path)).await
}

/// Hold somebody else's machine against this one.
///
/// ## The oldest complaint in the category, and the answer nobody has
///
/// "It works on my machine" is what every product here says the container
/// solves, and the container does not: the same compose file on two Docker
/// versions is two different things. This app was already the only one that
/// packages the state of a machine; what it could not do was put two of them
/// side by side.
///
/// So the bundle now carries a flat, path-free, credential-free fingerprint —
/// see [`crate::diagnostics::facts`] — and this compares theirs with the one
/// this machine has *right now*, rather than with a stored copy. Comparing
/// against a snapshot of ourselves would answer a question nobody asked; the
/// question is always "what is different **now**".
///
/// `path` is a file the user picked. A whole bundle or the one file out of it,
/// because both are what people actually send.
#[tauri::command]
pub async fn diagnostics_compare(
    state: State<'_, AppState>,
    path: String,
) -> Result<crate::diagnostics::Comparison> {
    // Their side first: a file that cannot be read is the answer, and there is
    // no reason to walk this machine to find that out.
    let theirs = crate::diagnostics::facts_from_file(std::path::Path::new(&path))?;
    let root = state.root().ok();
    let mine = crate::diagnostics::facts(root.as_deref()).await;
    Ok(crate::diagnostics::compare(&mine, &theirs))
}

/// What each container has cost today, and which projects are over budget.
///
/// ## Why this is a total rather than a chart
///
/// The dashboard already draws CPU and memory as they are *now*, and "now" is
/// the wrong tense for the question people actually ask about Docker, which is
/// what it cost them over an afternoon. Every product in this category has the
/// same cost and none of them measures it — see [`crate::usage`] for why being
/// the one that does is a better position than denying it.
///
/// `date` is `YYYY-MM-DD` UTC and defaults to today. Days older than the
/// retention window are simply absent rather than an error: a record that only
/// keeps a month says so by having nothing there.
#[tauri::command]
pub async fn usage_report(
    state: State<'_, AppState>,
    date: Option<String>,
) -> Result<crate::usage::Report> {
    usage_report_for(&state, date.as_deref()).await
}

/// The report, without the command wrapper, so the background sampler can ask
/// the same question the screen does.
pub(crate) async fn usage_report_for(
    state: &AppState,
    date: Option<&str>,
) -> Result<crate::usage::Report> {
    let date = date
        .map(str::to_string)
        .unwrap_or_else(|| crate::usage::day_of(crate::crash::now_secs()));

    let day = recover(&state.usage).day(&date);

    // The two sets that turn a container name into a kind. Read from the same
    // places the rest of the app reads them, so a name is classified the way it
    // is everywhere else rather than by a rule invented here. Both degrade to
    // empty without a workspace, which makes every row `stack` — true, and the
    // honest answer for a machine with no workspace open.
    let (mut projects, mut services) = (
        std::collections::BTreeSet::new(),
        std::collections::BTreeSet::new(),
    );
    if let Ok(root) = state.root() {
        if let Ok(list) = list_projects(&root).await {
            projects.extend(list.into_iter().map(|p| p.name));
        }
        if let Ok(table) = crate::instances::Table::load(&root) {
            services.extend(table.instances.iter().map(|i| i.id.clone()));
        }
    }

    Ok(crate::usage::report(
        &date,
        &day,
        &projects,
        &services,
        &usage_budgets(),
    ))
}

/// The budgets, out of the preferences file.
///
/// Read on every report rather than cached, because the alternative is a
/// budget somebody just typed that does not apply until a restart — and this is
/// a file read of a few hundred bytes, once a minute at worst.
fn usage_budgets() -> std::collections::BTreeMap<String, crate::usage::Budget> {
    let Ok(prefs) = prefs_get() else {
        return Default::default();
    };
    let Some(budgets) = prefs.get("usageBudgets").and_then(|v| v.as_object()) else {
        return Default::default();
    };

    budgets
        .iter()
        .map(|(name, value)| {
            let number = |key: &str| value.get(key).and_then(serde_json::Value::as_f64);
            (
                name.clone(),
                crate::usage::Budget {
                    cpu_minutes: number("cpuMinutes"),
                    gb_hours: number("gbHours"),
                },
            )
        })
        .collect()
}

/// What this project depends on, read from its own lock files.
///
/// ## The asymmetry
///
/// `pkg.rs` verifies every file of every service package against a digest
/// before it runs. Meanwhile the project beside it pulls four hundred libraries
/// out of `composer.lock` and `package-lock.json` and nothing here has ever
/// looked at them — which is the wrong way round, because those are somebody
/// else's code in far greater quantity, running with the developer's own
/// permissions.
///
/// No network. [`crate::deps`] carries the reasoning, and the half that needs
/// one is [`deps_advisories`], deliberately a separate call.
#[tauri::command]
pub async fn deps_report(state: State<'_, AppState>, name: String) -> Result<crate::deps::Report> {
    let (locks, deps) = read_dependencies(&state.root()?, &name)?;
    Ok(crate::deps::report(locks, &deps))
}

/// Ask whether any of them has a published advisory.
///
/// ## What is sent, and why this is its own button
///
/// The **names and versions** of the project's dependencies go to
/// `api.osv.dev`. No identifier, no project name, no path — and it is still a
/// disclosure, so it is a separate action with its own sentence rather than
/// something folded into the report above. `PRIVACY.md` says the same thing in
/// the same words, and `privacy_claims.rs` holds it there.
///
/// The whole local half works with no network for ever. This is the only call
/// in the pair that leaves the machine.
///
/// Not audited: nothing on this machine is changed. The trail is for acts
/// somebody has to account for, and asking a public database a question about
/// version numbers is not one — the disclosure is on the screen, before the
/// press, which is where a consent decision belongs.
#[tauri::command]
pub async fn deps_advisories(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::deps::Report> {
    let (locks, deps) = read_dependencies(&state.root()?, &name)?;
    let mut report = crate::deps::report(locks, &deps);

    // A failure propagates rather than yielding an empty list. "Nothing was
    // found" and "I could not ask" must never look the same on a security
    // screen, and `advisories: None` is what the report already means by the
    // second.
    report.advisories = Some(crate::deps::advisories(&deps).await?);
    Ok(report)
}

/// Telescope, Horizon and Pulse — the way in, and the precondition nobody says.
///
/// ## Why this is not a link
///
/// All three open in `local` without authentication and this app already serves
/// the project on its own domain, so `https://shop.loc/horizon` works today.
/// Nothing anywhere says it exists, so nobody clicks it — and a link on its own
/// would still leave the useful half undone, because each of the three goes
/// **quietly empty** for a reason the developer cannot see: Horizon wants a
/// `redis` queue connection and a five-minute `horizon:snapshot`, Telescope
/// wants its migrations and a daily prune, Pulse refuses SQLite storage and
/// needs a long-running `pulse:check`.
///
/// ## The limit, and where it is written
///
/// This reads `.env` and `composer.lock`. It does **not** read `config/*.php`,
/// and a project that has run `config:cache` can make both of them lie. So
/// every observation carries the key it read and the value it found rather than
/// a verdict, and the caveat sits beside the row rather than at the top of the
/// pane. [`crate::dashboards`] carries the reasoning.
///
/// Nothing is changed. The two scheduled jobs this offers are added through
/// `scheduler_save`, which is the schedule's only writer.
#[tauri::command]
pub async fn dashboards_report(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::dashboards::Report> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let (_, deps) = read_dependencies(&root, &name)?;

    let manifest = manifest::read(&dir.join("stackvo.json"), &name).ok();
    let domain = manifest.as_ref().and_then(|m| m.domain.clone());
    let schedule = manifest.map(|m| m.schedule).unwrap_or_default();

    // Which of this project's workers are actually up. Asked of the engine
    // rather than assumed from the manifest: a worker that was started and has
    // since died is exactly the case a dashboard's empty page is a symptom of.
    let running: Vec<crate::worker::Kind> = crate::worker::status_all()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.project == name && w.running)
        .map(|w| w.kind)
        .collect();

    Ok(crate::dashboards::report(
        &dir,
        domain.as_deref(),
        &deps,
        &schedule,
        &running,
    ))
}

/// `git bisect`, with the environment the commit was written against.
///
/// ## What is new here, and it is not the bisect
///
/// `git bisect` is thirty years old and this does not improve on it. What it
/// adds is the half `git` cannot know about: **which environment the commit
/// under test expected.** `stackvo.json` has always travelled with the
/// repository and, since [`crate::lock`], `stackvo.lock` does too — so at every
/// step this reads both *at that revision*, without touching the working tree,
/// and says how this machine differs.
///
/// That difference is the reason a bisect can accuse an innocent commit: old
/// code running against a new runtime is not the experiment anybody thought
/// they were running.
///
/// ## It reports and does not install
///
/// [`crate::bisect`] carries the reasoning. The short form is that bringing the
/// environment along would mean replacing containers whose volumes hold the
/// developer's data, twenty times over a ten-step search, to answer a question
/// about a diff.
#[tauri::command]
pub async fn bisect_status(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::bisect::Status> {
    let root = state.root()?;
    let dir = workspace::require_projects_root(&root)?.join(&name);
    Ok(crate::bisect::status(
        &dir,
        &root,
        &crate::instances::Table::load(&root).unwrap_or_default(),
    )
    .await)
}

/// Begin one. `bad` is where the behaviour is, `good` is where it is not.
///
/// Audited, with `start` in the detail, because this is the call that detaches
/// HEAD — see the promise in [`crate::audit`].
#[tauri::command]
pub async fn bisect_start(
    state: State<'_, AppState>,
    name: String,
    bad: String,
    good: String,
) -> Result<crate::bisect::Status> {
    let root = state.root()?;
    let dir = workspace::require_projects_root(&root)?.join(&name);

    let outcome = crate::bisect::start(&dir, &bad, &good).await;
    crate::audit::record_with(
        "bisect",
        &name,
        crate::audit::Outcome::from(outcome.is_ok()),
        Some(format!("start {bad}..{good}")),
    );
    outcome?;

    Ok(crate::bisect::status(
        &dir,
        &root,
        &crate::instances::Table::load(&root).unwrap_or_default(),
    )
    .await)
}

/// Record a verdict for the commit that is checked out, and move on.
///
/// `skip` is offered beside `good` and `bad` because git offers it and leaving
/// it out is worse than it looks: a commit that will not build has to be marked
/// *something*, and without a third answer people mark it `good`, which poisons
/// the search in a way nothing downstream can detect.
#[tauri::command]
pub async fn bisect_mark(
    state: State<'_, AppState>,
    name: String,
    verdict: crate::bisect::Verdict,
) -> Result<crate::bisect::Status> {
    let root = state.root()?;
    let dir = workspace::require_projects_root(&root)?.join(&name);

    let outcome = crate::bisect::mark(&dir, verdict).await;
    crate::audit::record_with(
        "bisect",
        &name,
        crate::audit::Outcome::from(outcome.is_ok()),
        Some(format!("{verdict:?}").to_lowercase()),
    );
    outcome?;

    Ok(crate::bisect::status(
        &dir,
        &root,
        &crate::instances::Table::load(&root).unwrap_or_default(),
    )
    .await)
}

/// Stop, and put the checkout back on the branch it started from.
///
/// Always available, including when the search has already found its answer:
/// the found screen is a detached HEAD like every other step, and a person who
/// has copied the hash still has a repository to put back.
#[tauri::command]
pub async fn bisect_reset(state: State<'_, AppState>, name: String) -> Result<()> {
    let root = state.root()?;
    let dir = workspace::require_projects_root(&root)?.join(&name);

    let outcome = crate::bisect::reset(&dir).await;
    crate::audit::record_with(
        "bisect",
        &name,
        crate::audit::Outcome::from(outcome.is_ok()),
        Some("reset".to_string()),
    );
    outcome
}

/// Credentials sitting where they should not be.
///
/// ## The direction nothing went
///
/// `secrets.rs` moves a password out of `.env` and into the OS keystore, which
/// is the direction somebody takes **after** they know there is a problem. The
/// other one — *"there is an AWS key in your `.env` that is not in the
/// keystore"*, and harder, *"that key is in a file git is tracking"* — did not
/// exist, so nobody found out until the repository was already public.
///
/// `name` scopes the tracked-file half to one project's repository. Without it
/// only `.env` is read, which is the answer for a machine with no project
/// open.
#[tauri::command]
pub async fn leaks_scan(
    state: State<'_, AppState>,
    name: Option<String>,
) -> Result<crate::leaks::Report> {
    let root = state.root()?;
    let dir = match &name {
        Some(name) => Some(workspace::project_dir(&root, name)?),
        None => None,
    };
    Ok(crate::leaks::scan(&root, dir.as_deref()).await)
}

/// Where the log is, how big it is, and whether there is one at all.
///
/// A support instruction of "send me your log" is only actionable if the app
/// can point at it. The path differs per platform and none of the three is
/// somewhere a user would think to look.
#[tauri::command]
pub fn logs_info() -> serde_json::Value {
    let dir = crate::logging::dir();
    let newest = crate::logging::newest_file();

    serde_json::json!({
        "directory": dir.as_ref().map(|d| d.display().to_string()),
        "newestFile": newest.as_ref().map(|f| f.display().to_string()),
        "totalBytes": dir.as_ref().map(|d| crate::logging::total_bytes(d)).unwrap_or(0),
    })
}

/// The record of what cannot be taken back, so somebody can be shown it.
///
/// `audit.rs` was written from eighteen call sites and read from none — of 309
/// commands here, not one named it. A record that only a person who knows the
/// file format and the log directory can produce is most of the cost of a
/// record and none of the benefit, and the module's own stated audience is
/// "whoever has to account for the machine", which is usually not the person
/// who wrote it.
///
/// Newest first, and capped: the file is the one thing in this app that never
/// rotates, so an uncapped read is the wrong shape on exactly the machine where
/// the trail matters most. The total is returned alongside so a screen showing
/// fifty of nine thousand can say so instead of implying it is the history.
#[tauri::command]
pub fn audit_trail(limit: Option<usize>) -> crate::audit::Trail {
    // Two hundred is a screenful of scrolling rather than a guess about
    // storage: it is what a person reads before they reach for a filter, and a
    // caller that wants more says so.
    crate::audit::tail(limit.unwrap_or(200).min(2000))
}

/// Put one recorded act back.
///
/// ## Why the plan is read rather than worked out
///
/// The compensation was built **before** the tool ran, out of the state the
/// call was about to change, and stored on the line — see [`crate::undo`]. A
/// plan computed here would be computed against a machine that has since
/// changed: what `stackvo_stack_down` stopped exists only before it ran.
///
/// So this executes what was written down, and refuses everything else. The
/// three refusals are the interesting part:
///
///   * **an act with no compensation** — a restart, a generate, a reissue. The
///     line says why in its own words and this repeats it rather than inventing
///     a second explanation.
///   * **an act that did not happen** — a refused or failed call carries no
///     plan, because reversing something that never ran is a change nobody
///     asked for.
///   * **an act already put back** — the trail is append-only, so the original
///     line still reads as it did; `undone` is the join with the undo that
///     names it, and pressing the button twice must not run the steps twice.
///
/// The steps go through `mcp::call` rather than through this module's own
/// commands, because the plan is written in tool names and executing it any
/// other way would let the record and the act drift apart. It is a sequence and
/// not a transaction: if the fourth of six fails, the first three stay done and
/// what comes back names the one that stopped it.
#[tauri::command]
pub async fn audit_undo(at: String) -> Result<crate::audit::Undone> {
    use crate::error::{Code, Error};

    let trail = crate::audit::tail(2000);
    let entry = trail
        .entries
        .iter()
        .find(|e| e.at == at)
        .ok_or_else(|| Error::not_found(format!("an audit entry at {at}")))?;

    if entry.undone {
        return Err(Error::new(
            Code::Conflict,
            format!("{} on {} was already put back", entry.action, entry.subject),
        ));
    }

    let steps = match &entry.undo {
        Some(crate::undo::Undo::Steps { steps }) => steps.clone(),
        Some(crate::undo::Undo::None { because }) => {
            return Err(Error::new(
                Code::Unsupported,
                format!("{} cannot be put back: {because}", entry.action),
            ))
        }
        None => {
            return Err(Error::new(
                Code::Unsupported,
                format!(
                    "{} was not recorded with a compensation — it did not change anything",
                    entry.action
                ),
            ))
        }
    };

    let action = entry.action.clone();
    let subject = entry.subject.clone();
    // The grant is `everything()` and that is not a hole: this is the app, the
    // person is at the keyboard, and what runs is a plan the app wrote itself.
    // A grant here would be the assistant's limit applied to the human undoing
    // the assistant, which is the wrong way round.
    let grant = crate::grant::Grant::everything();

    let mut done = 0;
    let mut failure = None;
    for step in &steps {
        match crate::mcp::call(&step.tool, &step.arguments, &grant).await {
            Ok(_) => done += 1,
            Err(e) => {
                failure = Some((step.tool.clone(), e));
                break;
            }
        }
    }

    let outcome = crate::audit::Outcome::from(failure.is_none());

    let detail = match &failure {
        None => format!("{action} on {subject}, {done} step(s)"),
        Some((tool, e)) => format!(
            "{action} on {subject}, {done} of {} step(s) — {tool} failed: {}",
            steps.len(),
            e.message
        ),
    };

    // Recorded whichever way it went. A half-completed undo is the line
    // somebody most needs to find later, and it is the one an unrecorded
    // failure would hide.
    crate::audit::record_undone(subject, outcome, Some(detail), &at);

    match failure {
        None => Ok(crate::audit::Undone {
            steps: steps.len(),
            done,
        }),
        Some((_, e)) => Err(e),
    }
}

/// What an administrator has decided on this machine, if anything.
///
/// Every field here exists so a Settings pane can explain itself rather than
/// just refusing. A greyed-out field with no reason reads as a broken app; one
/// that says which file it came from is something the user can act on, even if
/// the action is to go and ask somebody.
///
/// `error` is returned rather than logged for the reason [`crate::policy`]
/// gives: a policy that quietly did nothing is one the administrator who
/// deployed it believes is in force. Somebody has to see it, and the machine
/// where it is visible is this one.
#[tauri::command]
pub fn policy_status() -> serde_json::Value {
    let policy = crate::policy::current();
    serde_json::json!({
        "active": policy.is_active(),
        "source": policy.source().map(|p| p.display().to_string()),
        // The keys only. A managed value is not a secret, but this is a
        // status call and the values are already on the wire through
        // `env_get` — with its redaction, which this would be a way around.
        "managed": policy.settings().keys().collect::<Vec<_>>(),
        "locked": policy.locked().iter().collect::<Vec<_>>(),
        "registryPrefix": policy.registry_prefix(),
        // The market block, as an administrator set it. Reported in full rather
        // than as a single "constrained" flag: the whole reason the Settings
        // pane shows this is so a person who has just been refused an install
        // can read *which* rule refused it, and a boolean would send them to
        // support instead.
        "market": {
            "constrained": policy.constrains_market(),
            "registryUrl": policy.market().registry_url,
            "offlineBundle": policy.market().offline_bundle
                .as_ref().map(|p| p.display().to_string()),
            "requireSignature": policy.market().require_signature,
            "allowedPackages": policy.market().allowed_packages.iter().collect::<Vec<_>>(),
            "allowedRegistries": policy.market().allowed_registries.iter().collect::<Vec<_>>(),
            // Two rules that refuse an action and were not on the wire. The
            // comment above says why they have to be: a person who has just
            // been refused reads this pane to find out which rule did it, and a
            // rule that is enforced and unreported sends them to support.
            "allowedSources": policy.market().allowed_sources.iter().collect::<Vec<_>>(),
            "allowOverrides": policy.market().allow_overrides,
            "autoUpdate": policy.market().auto_update,
            // The count, not the keys. A public key is not a secret and this is
            // still a status call; the number is what answers "did my key
            // arrive", which is the question an administrator has.
            "additionalKeys": policy.market().additional_keys.len(),
        },
        // The ten images this application runs and did not build, resolved
        // against the policy in force. Reported here rather than in a pane of
        // their own because the two questions are one question: "what will this
        // machine pull, and from where" — `registryPrefix` answers the second
        // half and was already here, and until now nothing answered the first.
        //
        // Six of them ship on `latest`, which is the tag this repository
        // forbids third-party packages from using. `moving` is computed after
        // the pin, so a row an administrator has fixed stops being flagged —
        // one that stayed flagged would be a screen that lies about a setting
        // that worked.
        "images": crate::images::listed(),
        "error": policy.error(),
    })
}

/// Every file under a directory, depth first, symlinks not followed.
///
/// Small and local because the one caller wants exactly this: the generated
/// tree is a handful of directories deep and a missing or unreadable one is an
/// empty answer rather than an error — a workspace that has generated nothing
/// has nothing to be non-compliant about.
fn walk_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => stack.push(path),
                Ok(kind) if kind.is_file() => out.push(path),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

/// Which clause of that policy is actually holding on this machine.
///
/// [`policy_status`] answers what the file says. This answers whether any of it
/// is in force here, which is a different question and the one the person who
/// deployed the file has. [`crate::compliance`] carries the reasoning; the work
/// here is gathering the evidence it holds the policy against.
///
/// Every measurement below is of state that is **already on disk** — the `.env`
/// as written, the generated tree, the package directory, the remembered
/// source, the override files, the manifests. Nothing is spawned and the engine
/// is never asked, because a compliance report that cannot be produced with
/// Docker stopped is one nobody can run when they most need it.
#[tauri::command]
pub async fn policy_compliance(state: State<'_, AppState>) -> Result<crate::compliance::Report> {
    let root = state.root()?;
    // Every measurement reads files, so the gathering runs off the async workers.
    tauri::async_runtime::spawn_blocking(move || {
        let policy = crate::policy::current();

        // ---- what the workspace's own file says ------------------------------
        //
        // `Env::parse` rather than `Env::load`: load applies the policy last, so
        // asking the loaded environment whether the policy took effect is asking a
        // question whose answer is `true` by construction. `stated` is the accessor
        // that already tells the file's keys apart from the embedded defaults, so
        // only what somebody actually wrote gets compared.
        let text = std::fs::read_to_string(root.join(".env")).unwrap_or_default();
        let written = crate::config::Env::parse(&text);
        let env_file: std::collections::BTreeMap<String, String> = policy
            .settings()
            .keys()
            .filter_map(|key| written.stated(key).map(|v| (key.clone(), v.to_string())))
            .collect();

        // ---- what the mirror did and did not reach ---------------------------
        //
        // The question is asked of each file by the mirror itself: if rewriting the
        // bytes on disk would change them, the mirror has not been applied to them.
        // A second scanner here would be a second opinion about build stages, about
        // references that already name a registry and about the three this app
        // leaves alone — and the wrong one would be this one's.
        let generated = policy.registry_prefix().map(|prefix| {
            let mut files = Vec::new();
            let dir = root.join("generated");
            for path in walk_files(&dir) {
                let label = path
                    .strip_prefix(&dir)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                if !crate::policy::rewrites(&label) {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                files.push(crate::compliance::Generated {
                    would_change: crate::policy::rewrite(&content, prefix) != content,
                    label,
                });
            }
            files
        });

        // ---- what is installed -----------------------------------------------
        //
        // Straight off the package tree rather than through the cached index: a
        // package installed from a source that is no longer listed is exactly the
        // one a compliance report must not lose sight of, and the index would not
        // name it.
        let packages = crate::pkg::Tree::open(&root).ok().map(|tree| {
            use crate::pkg::Catalogue;
            let mut out = Vec::new();
            for service in tree.services() {
                for version in tree.versions(&service) {
                    let image = tree
                        .manifest(&service, &version)
                        .map(|m| m.image.reference());
                    out.push(crate::compliance::Package {
                        service: service.clone(),
                        version,
                        image,
                    });
                }
            }
            out
        });

        // ---- what the projects declare ---------------------------------------
        //
        // Read here rather than through `list_projects`, which asks the engine. The
        // two facts wanted are in the manifest and nowhere else, and a report that
        // needed Docker running to say whether hooks are disabled would be a report
        // about the wrong thing.
        let mut projects = Vec::new();
        if let Some(dir) = crate::workspace::projects_root(&root) {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.') || !path.is_dir() {
                    continue;
                }
                let Ok(manifest) = manifest::read(&path.join("stackvo.json"), name) else {
                    continue;
                };
                let steps: usize = crate::hooks::Event::ALL
                    .iter()
                    .map(|event| manifest.hooks.steps(*event).len())
                    .sum();
                projects.push(crate::compliance::ProjectFacts {
                    name: name.to_string(),
                    host_steps: manifest.hooks.host_steps().len(),
                    steps,
                    providers: manifest.providers.len(),
                    push_providers: manifest
                        .providers
                        .iter()
                        .filter(|p| p.offers(crate::provider::Direction::Push))
                        .count(),
                });
            }
        }

        let images = crate::images::listed();
        let source = crate::market::remembered(&root).ok().flatten();
        let overrides = crate::overrides::all(&root);

        Ok(crate::compliance::measure(
            policy,
            &crate::compliance::Observed {
                env_file: &env_file,
                generated: generated.as_deref(),
                images: &images,
                packages: packages.as_deref(),
                source: source.as_ref(),
                overrides: &overrides,
                projects: &projects,
            },
        ))
    })
    .await
    .map_err(|e| {
        Error::new(
            Code::IoError,
            format!("the report could not be gathered: {e}"),
        )
    })?
}
