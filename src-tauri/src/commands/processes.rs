use super::*;

// ---------------------------------------------------------- quick commands

/// The commands this project has the files to run.
#[tauri::command]
pub fn quick_commands(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::quickcmd::QuickCommand>> {
    crate::quickcmd::for_project(&state.root()?, &name)
}

/// The machine-wide commands, and what the file got wrong.
///
/// Its own command rather than a field on `quick_commands`, because the two
/// answer different questions: that one is "what can I run in *this* project",
/// this one is "what does my `commands.json` say" — a question about a file,
/// asked from Settings, with no project open.
///
/// `shadowed` is per project and is therefore *not* here. A machine-wide row is
/// only shadowed relative to a project that declares the same id, and this
/// command has no project; `quick_commands` marks each row with the file it
/// came from, which is where that distinction is visible.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineCommands {
    /// Where the file is, or would be. Shown so somebody can go and write one.
    pub path: String,
    /// Whether it is there at all — an absent file is the ordinary case, not an
    /// error, and the pane says something different for each.
    pub exists: bool,
    pub commands: crate::quickcmd::Declared,
    /// Rows the file got wrong, as `Finding`s under the `COMMAND` code — the
    /// same shape and the same code a manifest's bad `commands` block produces,
    /// because it is the same parser reporting the same rule.
    pub problems: Vec<crate::manifest::Finding>,
}

#[tauri::command]
pub fn machine_commands(state: State<'_, AppState>) -> Result<MachineCommands> {
    let root = state.root()?;
    let path = root.join(crate::quickcmd::MACHINE_FILE);
    let (commands, problems) = crate::quickcmd::machine_wide(&root);
    let problems = problems
        .into_iter()
        .map(|p| crate::manifest::Finding {
            code: "COMMAND".into(),
            path: p.path,
            message: p.message,
        })
        .collect();

    Ok(MachineCommands {
        exists: path.is_file(),
        path: path.display().to_string(),
        commands,
        problems,
    })
}

/// Run one of them, by id.
///
/// The id is looked up in the catalog and the argv is built here; the frontend
/// never names a program. Interactive commands open the user's own terminal and
/// return no operation id — there is nothing to stream, and an in-app REPL next
/// to the terminal they already configured would be the worse of the two.
#[tauri::command]
pub async fn quick_command_run(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<Option<String>> {
    let root = state.root()?;

    // Validated before the container name is built from it, as everywhere else,
    // and before the manifest is read for a declared command — resolving one
    // means reading a file under a path built from this name.
    workspace::project_dir(&root, &name)?;
    let spec = crate::quickcmd::resolve(&root, &name, &id)?;

    // A package's command runs in that service instance's own container; every
    // other row runs in the project's. Derived by `quickcmd::resolve_package`
    // from the instance rather than read out of the package, so a package can
    // no more name somebody else's container than it can name a host port.
    let container = spec
        .container
        .clone()
        .unwrap_or_else(|| crate::engine::container_name(&name));

    // `docker exec` needs something to exec into. Without this the failure is
    // Docker's "No such container", which reads as a broken button rather than
    // as a project that is not running.
    //
    // Asked of whatever this row actually runs in: checking the project while
    // executing in a service container would pass on a stopped Redis and fail
    // on a stopped project that this row does not touch.
    let subject = spec
        .container
        .as_ref()
        .map(|c| c.trim_start_matches(engine::CONTAINER_PREFIX).to_string())
        .unwrap_or_else(|| name.clone());
    let running = crate::engine::inspect(&subject)
        .await
        .map(|d| d.running)
        .unwrap_or(false);
    if !running {
        return Err(
            Error::new(Code::Conflict, format!("{subject} is not running"))
                .with_hint(crate::hints::START_PROJECT_FOR_COMMANDS),
        );
    }

    if spec.interactive {
        let preferred = crate::prefs::string("terminalApp");
        let custom = crate::prefs::string("terminalCustom");
        crate::pty::open_external_command(
            &container,
            &spec,
            preferred.as_deref(),
            custom.as_deref(),
        )?;
        return Ok(None);
    }

    // One-shot: through the operation console, like every other long-running
    // thing in this app. Reported under the `build:` family because that is the
    // one the project detail page already listens to for its own operations.
    let operation_id = events::next_operation_id("cmd");
    let argv = crate::quickcmd::exec_argv(&container, &spec);

    app_events::emit(
        &app,
        "build:start",
        serde_json::json!({
            "project": name, "operationId": operation_id, "command": spec.display.clone()
        }),
    );

    // The one row that needs a step before it: `wayfinder:generate` reads the
    // route list, and a cached one makes it generate against yesterday's
    // routes. Two argv arrays run in sequence rather than one `sh -c "a && b"`,
    // because "never a shell string" is a rule and not a habit.
    let before = (!spec.first.is_empty()).then(|| {
        crate::quickcmd::exec_argv(
            &container,
            &crate::quickcmd::Resolved {
                argv: spec.first.clone(),
                ..spec.clone()
            },
        )
    });

    let handle = app.clone();
    let subject = name.clone();
    let op_id = operation_id.clone();
    tauri::async_runtime::spawn(async move {
        // Stops if the first step fails. Generating against a route cache that
        // was not cleared is the exact failure the step exists to prevent, and
        // doing it anyway would produce wrong output with a green console above
        // it.
        if let Some(before) = before {
            // Streamed rather than run as its own operation: one operation, two
            // commands, and a console that announced success halfway through
            // would be announcing it for the half that does not matter. The
            // lines still arrive — the reader sees both commands.
            let sink = app_events::sink(&handle);
            let first = runner::stream("docker", &before, &root, |line| {
                crate::progress::emit(
                    &sink,
                    "build:progress",
                    serde_json::json!({
                        "operationId": op_id,
                        "subject": subject,
                        "line": line,
                    }),
                );
            })
            .await;

            if !first.map(|o| o.success).unwrap_or(false) {
                crate::progress::emit(
                    &sink,
                    "build:success",
                    serde_json::json!({
                        "operationId": op_id,
                        "subject": subject,
                        "success": false,
                        "durationMs": 0,
                        "error": format!("{} failed", before.join(" ")),
                    }),
                );
                return;
            }
        }

        let _ = runner::run_operation(
            &app_events::sink(&handle),
            runner::Operation::docker(
                &op_id,
                &subject,
                ("build:progress", "build:success"),
                &argv,
                &root,
            ),
        )
        .await;
    });

    Ok(Some(operation_id))
}

// ------------------------------------------------------------ the workbench

/// The runners this project has the files for.
#[tauri::command]
pub fn repl_runners(state: State<'_, AppState>, name: String) -> Result<Vec<crate::repl::Runner>> {
    crate::repl::for_project(&state.root()?, &name)
}

/// Run one snippet against the booted application, and hand back everything
/// about the run.
///
/// The frontend sends a runner **id** and a body of code. The id is what picks
/// the program — `laravel` means `php artisan tinker --execute` and nothing
/// else — so the rule `quickcmd` states survives: the webview picks, it never
/// names. The code is one argv element and never meets a shell.
///
/// Audited like every other write, and by id rather than by content: the
/// snippet is the person's own text and belongs in the pane's history, not in
/// a log somebody else reads.
#[tauri::command]
pub async fn repl_run(
    state: State<'_, AppState>,
    name: String,
    runner: String,
    code: String,
) -> Result<crate::repl::Run> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let run = crate::repl::run(&root, &name, &runner, &code).await;
    crate::audit::record_with(
        "repl_run",
        &name,
        crate::audit::Outcome::from(run.is_ok()),
        // The runner and the size, never the snippet: it is the person's own
        // text and it can hold anything they pasted into it, which is the rule
        // `env_set` above follows about values.
        Some(format!("{runner}, {} bytes", code.len())),
    );
    run
}

/// What this project has run before, newest first.
#[tauri::command]
pub fn repl_history(state: State<'_, AppState>, name: String) -> Result<Vec<crate::repl::Snippet>> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    Ok(crate::repl::history(&name))
}

/// Forget them.
#[tauri::command]
pub fn repl_history_clear(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::repl::Snippet>> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    crate::repl::forget(&name);
    Ok(crate::repl::history(&name))
}

// -------------------------------------------------------------- dev server

/// Whether a node project runs its dev server with the source mounted live.
#[tauri::command]
pub async fn devserver_status(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::devserver::DevServerStatus> {
    let root = state.root()?;
    crate::devserver::status(&root, &name).await
}

/// Turn it on or off.
#[tauri::command]
pub async fn devserver_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
    command: Option<String>,
) -> Result<crate::devserver::DevServerStatus> {
    let root = state.root()?;

    // The config write and the overlay render have to land together, for the
    // same reason as Xdebug's toggle: a second change interleaving between them
    // would render an overlay from a half-written set of files.
    let _busy = state.inflight.acquire("devserver")?;

    let status = crate::devserver::set(&root, &name, enabled, command).await?;
    app_events::emit(
        &app,
        "devserver:changed",
        serde_json::json!({ "project": name, "enabled": status.enabled }),
    );
    Ok(status)
}

// ---------------------------------------------------------------- terminals

/// Open a PTY, in a container or on the host.
///
/// `Host { cwd }` deliberately accepts any directory. Confining it would be
/// theatre: the shell it opens can `cd` anywhere the user can the moment it
/// starts, so restricting the *starting* directory restricts nothing while
/// breaking the legitimate "open a shell here" case. That is unlike
/// `open_in_editor`, where the path is the whole payload of the action.
#[tauri::command]
pub fn pty_open(
    app: AppHandle,
    registry: State<'_, pty::Registry>,
    target: PtyTarget,
    cols: u16,
    rows: u16,
) -> Result<String> {
    pty::open(app_events::shared(&app), &registry, target, cols, rows)
}

#[tauri::command]
pub fn pty_write(
    registry: State<'_, pty::Registry>,
    session_id: String,
    data: String,
) -> Result<()> {
    pty::write(&registry, &session_id, &data)
}

#[tauri::command]
pub fn pty_resize(
    registry: State<'_, pty::Registry>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<()> {
    pty::resize(&registry, &session_id, cols, rows)
}

#[tauri::command]
pub fn pty_close(registry: State<'_, pty::Registry>, session_id: String) -> Result<()> {
    pty::close(&registry, &session_id)
}

#[tauri::command(async)]
pub fn terminal_open_external(target: PtyTarget) -> Result<()> {
    let preferred = crate::prefs::string("terminalApp");
    let custom = crate::prefs::string("terminalCustom");
    pty::open_external(&target, preferred.as_deref(), custom.as_deref())
}

// ----------------------------------------------------------------- workers

/// Which workers this project can offer, from its files alone: `artisan`
/// offers queue and scheduler, `laravel/horizon` in composer.json adds
/// Horizon. A Node project gets an empty list, not an error.
#[tauri::command]
pub fn worker_options(state: State<'_, AppState>, name: String) -> Result<Vec<String>> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    Ok(crate::worker::available(&root, &name)
        .into_iter()
        .map(|k| k.as_str().to_string())
        .collect())
}

/// Every worker sidecar and its state, restart count included — Docker does
/// the healing (`--restart unless-stopped`), this makes the healing visible.
#[tauri::command]
pub async fn worker_status() -> Result<Vec<crate::worker::WorkerStatus>> {
    crate::worker::status_all().await
}

/// Start one worker as a sidecar built from the project's own image — same
/// PHP, same extensions, same bind mount, same network, so `.env` and the
/// database resolve exactly as they do for the web container.
#[tauri::command]
pub async fn worker_start(state: State<'_, AppState>, name: String, kind: String) -> Result<()> {
    let kind = crate::worker::Kind::parse(&kind)
        .ok_or_else(|| Error::new(Code::InvalidInput, format!("{kind} is not a worker kind")))?;
    let _busy = state
        .inflight
        .acquire(format!("worker:{name}:{}", kind.as_str()))?;
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    if !crate::worker::available(&root, &name).contains(&kind) {
        return Err(Error::new(
            Code::Unsupported,
            format!("{name} does not offer a {} worker", kind.as_str()),
        )
        .with_hint(crate::hints::WORKERS_ARE_DETECTED));
    }

    // The image comes from the project's web container: the one image that is
    // guaranteed to carry the right PHP and extensions for this code.
    let containers = engine::stackvo_containers().await?;
    let image = containers
        .get(&name)
        .and_then(|c| c.image.clone())
        .ok_or_else(|| {
            Error::new(Code::Conflict, format!("{name} has no built container"))
                .with_hint(crate::hints::BUILD_AND_START_FOR_WORKER)
        })?;

    let network = Env::load(&root)
        .ok()
        .and_then(|env| env.get("DOCKER_DEFAULT_NETWORK").map(str::to_string))
        .unwrap_or_else(|| crate::config::DEFAULT_NETWORK.to_string());

    // The project's own domain, for the one worker that has to be reachable
    // from a browser. Read from the manifest rather than assembled from the
    // name and the TLD: a project may carry a domain that is neither.
    let domain = crate::manifest::read(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )
    .ok()
    .and_then(|m| m.domain)
    .unwrap_or_default();

    // A routed worker with no domain would get a Traefik rule matching
    // `Host(``)` — a router that loads and matches nothing, which is the
    // failure that looks like a bug in Reverb rather than in the manifest.
    if kind.routed() && domain.is_empty() {
        return Err(Error::new(
            Code::Conflict,
            format!(
                "{name} declares no domain, so its {} worker cannot be routed",
                kind.as_str()
            ),
        ));
    }

    // Written before the container is created, and passed rather than looked
    // up inside `run_args`: a directory Docker is asked to bind and does not
    // find is a directory Docker creates, owned by root, which the bridge then
    // cannot write into and nothing says why.
    let debug = crate::debugbridge::prepare(&root, &name);

    let args = crate::worker::run_args(
        &name,
        kind,
        &image,
        &root.display().to_string(),
        &network,
        &domain,
        debug.as_ref(),
    );

    let output = crate::engine::docker_command()
        .args(&args)
        .output()
        .await
        .map_err(|e| Error::io("running docker", e))?;
    if !output.status.success() {
        return Err(Error::new(
            Code::Conflict,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

/// Stop one worker. Removal, not just stop: `--restart unless-stopped` means
/// a merely-stopped container is one engine restart away from coming back.
#[tauri::command]
pub async fn worker_stop(state: State<'_, AppState>, name: String, kind: String) -> Result<()> {
    let kind = crate::worker::Kind::parse(&kind)
        .ok_or_else(|| Error::new(Code::InvalidInput, format!("{kind} is not a worker kind")))?;
    let _busy = state
        .inflight
        .acquire(format!("worker:{name}:{}", kind.as_str()))?;

    let container = crate::engine::container_name(&crate::worker::container_id(&name, kind));
    let output = crate::engine::docker_command()
        .args(["rm", "-f", &container])
        .output()
        .await
        .map_err(|e| Error::io("running docker", e))?;
    if !output.status.success() {
        return Err(Error::new(
            Code::NotFound,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

// --------------------------------------------------- scheduled jobs (cron)

/// One project's schedule, and whether anything is running it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerView {
    pub jobs: Vec<crate::cron::JobStatus>,
    /// Is the sidecar up? A schedule with nothing running it is a list of
    /// intentions, and the screen should not let that read as "scheduled".
    pub running: bool,
    /// How often Docker has had to bring it back. A large number is a crash
    /// loop, on the same terms as a worker's.
    pub restarts: Option<i64>,
    /// Can it be started at all? A project with no built container has no
    /// image to run a job in, and the answer is that rather than an error.
    pub buildable: bool,
}

/// Read one project's schedule, with each job's last run.
#[tauri::command]
pub async fn scheduler_jobs(state: State<'_, AppState>, name: String) -> Result<SchedulerView> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = crate::manifest::read(&dir.join("stackvo.json"), &name)?;

    let containers = engine::stackvo_containers().await?;
    let sidecar = crate::cron::container_id(&name);
    let running = containers.get(&sidecar).is_some_and(|c| c.running);
    let restarts = if containers.contains_key(&sidecar) {
        engine::inspect(&sidecar)
            .await
            .ok()
            .map(|d| d.restart_count)
    } else {
        None
    };

    Ok(SchedulerView {
        jobs: crate::cron::statuses(&root, &name, &manifest.schedule),
        running,
        restarts,
        buildable: containers
            .get(&name)
            .and_then(|c| c.image.clone())
            .is_some(),
    })
}

/// Replace one project's schedule.
///
/// One command for the whole list rather than add/edit/delete verbs: the
/// schedule is a single value in `stackvo.json` and in the generated
/// directory, and three verbs would be three chances for the file and the
/// directory to disagree about what is scheduled.
///
/// A running sidecar is recreated. The tick loop reads its expressions from
/// disk every minute, so an edit would eventually take — but "eventually" is
/// up to a minute of the old schedule still firing, and the deleted job firing
/// once more after it was deleted is the report nobody can reproduce.
#[tauri::command]
pub async fn scheduler_save(
    state: State<'_, AppState>,
    name: String,
    jobs: Vec<crate::cron::Job>,
) -> Result<SchedulerView> {
    crate::cron::validate(&jobs)?;

    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }

    {
        let _busy = state.inflight.acquire(format!("project:{name}"))?;
        let path = dir.join("stackvo.json");
        let mut manifest = crate::manifest::read(&path, &name)?;
        manifest.schedule = jobs.clone();
        crate::manifest::write(&path, &manifest)?;
        crate::cron::write_schedule(&root, &name, &jobs)?;
    }

    // Recreated only if it was already up. Saving a schedule is not asking for
    // it to start running — that is a separate act, with a button of its own.
    let sidecar = crate::cron::container_id(&name);
    let was_running = engine::stackvo_containers()
        .await?
        .get(&sidecar)
        .is_some_and(|c| c.running);
    if was_running {
        scheduler_stop(state.clone(), name.clone()).await?;
        scheduler_start(state.clone(), name.clone()).await?;
    }

    scheduler_jobs(state, name).await
}

/// Start the sidecar that runs this project's schedule.
#[tauri::command]
pub async fn scheduler_start(state: State<'_, AppState>, name: String) -> Result<()> {
    let _busy = state.inflight.acquire(format!("cron:{name}"))?;
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = crate::manifest::read(&dir.join("stackvo.json"), &name)?;

    // A sidecar with nothing to run is a process in the list that means
    // nothing, and the list is where people look to find out what is running.
    if crate::cron::runnable(&manifest.schedule).is_empty() {
        return Err(Error::new(
            Code::Conflict,
            format!("{name} has no enabled scheduled job"),
        ));
    }

    // The image comes from the project's web container, on the same terms as a
    // worker's: the one image guaranteed to carry the right runtime for this
    // code.
    let containers = engine::stackvo_containers().await?;
    let image = containers
        .get(&name)
        .and_then(|c| c.image.clone())
        .ok_or_else(|| {
            Error::new(Code::Conflict, format!("{name} has no built container"))
                .with_hint(crate::hints::BUILD_AND_START_FOR_WORKER)
        })?;

    let network = Env::load(&root)
        .ok()
        .and_then(|env| env.get("DOCKER_DEFAULT_NETWORK").map(str::to_string))
        .unwrap_or_else(|| crate::config::DEFAULT_NETWORK.to_string());

    // Written before the container starts, not after: a sidecar whose schedule
    // directory does not exist yet gets it created by the engine, root-owned,
    // and the container is not root.
    crate::cron::write_schedule(&root, &name, &manifest.schedule)?;

    let args = crate::cron::run_args(
        &name,
        &image,
        &root.display().to_string(),
        &network,
        &crate::cron::schedule_dir(&root, &name)
            .display()
            .to_string(),
        &crate::cron::state_dir(&root, &name).display().to_string(),
    );

    let output = crate::engine::docker_command()
        .args(&args)
        .output()
        .await
        .map_err(|e| Error::io("running docker", e))?;
    if !output.status.success() {
        return Err(Error::new(
            Code::Conflict,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

/// Stop the sidecar. Removal, not just stop: `--restart unless-stopped` means
/// a merely-stopped container is one engine restart away from coming back.
#[tauri::command]
pub async fn scheduler_stop(state: State<'_, AppState>, name: String) -> Result<()> {
    let _busy = state.inflight.acquire(format!("cron:{name}"))?;
    let container = crate::cron::SIDECAR.container_name(&name);

    let output = crate::engine::docker_command()
        .args(["rm", "-f", &container])
        .output()
        .await
        .map_err(|e| Error::io("running docker", e))?;

    // A sidecar that was already gone is the state being asked for, not a
    // failure: `rm -f` on an absent container says "No such container".
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.contains("No such container") {
            return Err(Error::new(Code::Conflict, stderr.trim().to_string()));
        }
    }
    Ok(())
}

/// The tail of one job's log.
#[tauri::command]
pub fn scheduler_log(
    state: State<'_, AppState>,
    name: String,
    job: String,
    lines: Option<usize>,
) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    // A job id is a slug this app generated. Refusing anything else here is
    // what stops `../` from reaching a file outside the log directory.
    if job != crate::cron::slug(&job) {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{job} is not a job"),
        ));
    }
    Ok(crate::cron::log_tail(
        &root,
        &name,
        &job,
        lines.unwrap_or(500),
    ))
}

/// Run one job now, without waiting for its next tick.
///
/// Runs it **the way a tick would** — the sidecar sources its own script and
/// calls `run_job`, so the log and the last run are written by the same code
/// that writes them on a schedule. A second path here would be a second set of
/// bugs, and the first symptom would be a manual run that logged nothing.
#[tauri::command]
pub async fn scheduler_run(state: State<'_, AppState>, name: String, job: String) -> Result<()> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    if job != crate::cron::slug(&job) {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{job} is not a job"),
        ));
    }

    let container = crate::cron::SIDECAR.container_name(&name);
    let script = format!("{}/tick.sh", crate::cron::SCHEDULE_DIR);

    // `tick.sh run <job>`, and no shell anywhere: the script is named, the
    // mode is an argument and the job id is an argument. An earlier version of
    // this passed `sh -c` a fixed string, which was safe but could hang — a
    // variable the script did not recognise fell through to the tick loop, and
    // the exec never returned.
    let output = crate::engine::docker_command()
        .args(["exec", &container, "sh", &script, "run", &job])
        .output()
        .await
        .map_err(|e| Error::io("running docker", e))?;

    if !output.status.success() {
        return Err(Error::new(
            Code::Conflict,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        )
        .with_hint("the scheduler has to be running for a job to be run by hand"));
    }
    Ok(())
}

// --------------------------------------------------------------- supervisord

/// What one project's own container is running, and why not when it is not.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSupervisor {
    pub reach: crate::supervisor::Reach,
    /// Present only when it answered.
    pub snapshot: Option<crate::supervisor::Snapshot>,
    /// Declared in `stackvo.json`, enabled, and not running in the daemon.
    ///
    /// The manifest changed and nothing has applied it: the container runs
    /// the config baked into its image. `supervisor_apply` closes the gap
    /// now; a rebuild closes it later. Empty unless the daemon answered.
    pub pending: Vec<String>,
    /// Running in the daemon, not one of the image's own programs, and not
    /// declared — added by hand inside the container, or removed from the
    /// manifest. The next rebuild drops it, which is the sentence the pane
    /// needs to say before it happens rather than after.
    pub stale: Vec<String>,
}

/// The supervisord inside this project's own container.
///
/// Nothing is configured and nothing is stored: a project names its container,
/// and StackVo's own generated image for an nginx or caddy project runs
/// supervisord as its command. So the answer to "what is running in there" is
/// one `docker exec` away and has been the whole time — there was simply no
/// socket to ask through until the generated config grew one.
#[tauri::command]
pub async fn supervisor_project(
    state: State<'_, AppState>,
    name: String,
) -> Result<ProjectSupervisor> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let target = crate::supervisor::for_project(&name);

    // Asked first, and with the failure kept rather than raised: the ways this
    // can be empty send somebody to different places, and only the text of the
    // refusal says which one it is.
    let probe = target
        .exec(&["supervisorctl".to_string(), "status".to_string()])
        .await;

    let reach = match &probe {
        Ok(output) => crate::supervisor::classify(&format!("{}{}", output.stdout, output.stderr)),
        // The engine itself did not answer — nothing ran, so nothing can be
        // said about what is inside.
        Err(_) => crate::supervisor::Reach::Stopped,
    };

    if reach != crate::supervisor::Reach::Ok {
        return Ok(ProjectSupervisor {
            reach,
            snapshot: None,
            pending: Vec::new(),
            stale: Vec::new(),
        });
    }

    // The watch is taken and put back around the observation only, never held
    // across the call: a container that has gone away runs out its timeout, and
    // holding the lock through that would stop every other project's poll.
    let mut watch = std::mem::take(&mut *recover(&state.supervisor_watch));
    let looked = crate::supervisor::snapshot(&mut watch, &target).await;
    *recover(&state.supervisor_watch) = watch;

    let mut snapshot = looked?;
    crate::supervisor::attach_checks(&root, &mut snapshot).await;

    // What the manifest says against what the daemon is running. A manifest
    // that cannot be read declares nothing here rather than failing the pane:
    // the daemon answered, and that answer is the pane's business first.
    let declared = workspace::project_dir(&root, &name)
        .and_then(|dir| crate::manifest::read_effective(&dir.join("stackvo.json"), &name))
        .map(|m| m.processes)
        .unwrap_or_default();
    let groups: Vec<String> = snapshot.processes.iter().map(|p| p.group.clone()).collect();
    let (pending, stale) = crate::processes::drift(&declared, &groups);

    Ok(ProjectSupervisor {
        reach,
        snapshot: Some(snapshot),
        pending,
        stale,
    })
}

/// Where the generated config lives inside the container — the path the
/// Dockerfile `COPY`s it to and `CMD` names with `-c`.
const SUPERVISORD_CONF_IN_CONTAINER: &str = "/etc/supervisor/conf.d/supervisord.conf";

/// One `key=value` of a `[program:]` block, kept as a pair so the file's order
/// survives the trip to the screen.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorConfigEntry {
    pub key: String,
    pub value: String,
}

/// Everything there is to know about one supervised process.
///
/// Four sources, each named so the screen can say where a value came from:
/// what the daemon reports now, what the manifest declares, what the config
/// file in the container actually says, and what `/proc` measures.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorProcessDetail {
    /// A fresh row from the daemon — state, pid, uptime, description.
    pub process: crate::supervisor::Process,
    /// `image` for the two programs the generated image always carries,
    /// `manifest` for one `stackvo.json` declares, `unknown` for one the
    /// daemon is running that neither explains — added by hand in the
    /// container, and gone at the next rebuild.
    pub origin: String,
    /// The manifest's declaration, when there is one.
    pub declared: Option<crate::processes::Process>,
    /// The `[program:<group>]` block as the container's config file has it.
    /// Empty when the file has no such block — the daemon was told about the
    /// process some other way.
    pub config: Vec<SupervisorConfigEntry>,
    pub config_path: String,
    /// Memory, threads and CPU, read from `/proc` while the process has a pid.
    pub resources: Option<crate::processes::Resources>,
}

/// What one `supervisorctl` verb said.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorDaemonResult {
    pub verb: String,
    /// No line of the answer is a refusal. `stop all` on a table with one
    /// process already stopped prints `ERROR (not running)` for that row and
    /// stops the rest, so a refusal is a fact about a line and not about the
    /// verb — which is why this is a flag beside the text rather than an
    /// error instead of it.
    pub ok: bool,
    /// The daemon's own words, as `supervisorctl` printed them.
    pub output: String,
}

/// The six things somebody types at `supervisorctl` for the daemon as a whole.
///
/// `status`, `reread`, `update`, and `start`/`stop`/`restart` of `all` — a
/// fixed table, and the webview sends a verb from it and never an argument.
/// Not routed through `supervisor_control`, for two reasons that are the
/// same reason: that command answers a boolean, and this exists to show what
/// the daemon *said* — `nginx: stopped`, `queue: added process group`,
/// `ERROR: CANT_REREAD` — and `restart all` here is the daemon's own verb, one
/// command, rather than the stop-then-start pair `supervisor_control` makes.
///
/// `reread` and `update` on their own, without pushing the manifest's config
/// first, are what somebody wants after editing the file inside the container
/// by hand — `supervisor_apply` is the other order.
#[tauri::command]
pub async fn supervisor_daemon(
    state: State<'_, AppState>,
    name: String,
    verb: String,
) -> Result<SupervisorDaemonResult> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let argv: &[&str] = match verb.as_str() {
        "status" => &["status"],
        "reread" => &["reread"],
        "update" => &["update"],
        "start-all" => &["start", "all"],
        "stop-all" => &["stop", "all"],
        "restart-all" => &["restart", "all"],
        other => {
            return Err(Error::new(
                Code::InvalidInput,
                format!("`{other}` is not something to ask supervisorctl for"),
            ))
        }
    };

    let _busy = state
        .inflight
        .acquire(format!("supervisor:{name}:daemon"))?;
    let target = crate::supervisor::for_project(&name);
    let mut full = vec!["supervisorctl".to_string()];
    full.extend(argv.iter().map(|s| s.to_string()));
    let out = target.exec(&full).await?;
    let text = format!("{}{}", out.stdout, out.stderr);

    // The engine's and the socket's failures are errors; the daemon's own
    // refusals are the answer. `status` exits 3 with a stopped process in the
    // table and has answered perfectly well, so the exit code decides nothing.
    match crate::supervisor::classify(&text) {
        crate::supervisor::Reach::Ok => {}
        crate::supervisor::Reach::Stopped => {
            return Err(Error::new(Code::Conflict, format!("{name} is not running")))
        }
        _ => return Err(Error::new(Code::Conflict, text.trim().to_string())),
    }

    Ok(SupervisorDaemonResult {
        verb,
        ok: !text.lines().any(|l| l.contains("ERROR")),
        output: text.trim().to_string(),
    })
}

/// The container's own output, for the processes that write there.
///
/// `php-fpm` and the web server log to `/dev/stdout`, which supervisord cannot
/// read back — `supervisorctl tail` on it is an error, not a log. Their output
/// is the container's, so the same tab shows that instead: every process's
/// lines mixed, which is honestly what stdout is. Read once, not followed;
/// the sheet asks again while it is open, the way it does for a file.
#[tauri::command]
pub async fn supervisor_stdout(
    state: State<'_, AppState>,
    name: String,
    lines: Option<u32>,
) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let container = crate::supervisor::for_project(&name).container;
    engine::logs_tail(&container, lines.unwrap_or(500).clamp(10, 5000), false).await
}

/// One process, in full.
///
/// Three `docker exec`s at most — the status row, one `cat` of the config,
/// one `cat` over `/proc` — and only when somebody opened the detail, never
/// on the poll: the table is looked at every five seconds and a screenful of
/// numbers nobody asked for is a cost paid on every project for the one row
/// someone is reading.
#[tauri::command]
pub async fn supervisor_process(
    state: State<'_, AppState>,
    name: String,
    process: String,
) -> Result<SupervisorProcessDetail> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let target = crate::supervisor::for_project(&name);

    let row = target
        .call("supervisor.getProcessInfo", &[serde_json::json!(process)])
        .await?;
    let fresh = crate::supervisor::normalize(&row);
    let group = fresh.group.clone();

    let declared = crate::manifest::read_effective(&dir.join("stackvo.json"), &name)
        .ok()
        .and_then(|m| m.processes.into_iter().find(|p| p.id == group));
    let origin = if crate::processes::RESERVED.contains(&group.as_str()) {
        "image"
    } else if declared.is_some() {
        "manifest"
    } else {
        "unknown"
    };

    let conf = target
        .exec(&["cat".to_string(), SUPERVISORD_CONF_IN_CONTAINER.to_string()])
        .await?;
    let config = crate::processes::program_block(&conf.stdout, &group)
        .unwrap_or_default()
        .into_iter()
        .map(|(key, value)| SupervisorConfigEntry { key, value })
        .collect();

    // A stopped process has no pid and nothing to measure; a pid that went
    // away between the two calls gives `cat` an error and this an honest None.
    let resources = if fresh.pid > 0 {
        let pid = fresh.pid;
        target
            .exec(&[
                "cat".to_string(),
                format!("/proc/{pid}/status"),
                format!("/proc/{pid}/stat"),
                "/proc/uptime".to_string(),
            ])
            .await
            .ok()
            .and_then(|out| crate::processes::resources_from_proc(&out.stdout))
    } else {
        None
    };

    Ok(SupervisorProcessDetail {
        process: fresh,
        origin: origin.to_string(),
        declared,
        config,
        config_path: SUPERVISORD_CONF_IN_CONTAINER.to_string(),
        resources,
    })
}

/// Push the manifest's supervisord config into the running container and have
/// the daemon pick it up, without a rebuild.
///
/// The config is **rendered here from the manifest by the same function the
/// generator uses**, never read from the generated directory: the directory
/// is written on rebuild and may be older than the file somebody just saved,
/// and the whole point of this command is that the manifest is the source.
///
/// Three steps in the container, each an argv and none a shell: `tee` writes
/// the file from standard input, `supervisorctl reread` parses it, and
/// `supervisorctl update` starts what is new, restarts what changed and stops
/// what is gone. `update` touches only the groups whose config changed —
/// `php-fpm` and the web server stay up through it, because their blocks are
/// the same bytes they were.
///
/// This is a stopgap by design and says so: the container still carries the
/// old config in its image, and the next *start* from that image runs the
/// old config until the next rebuild bakes the new one in. The pane's
/// `pending` list is what tells that story, and it goes quiet after this.
#[tauri::command]
pub async fn supervisor_apply(
    state: State<'_, AppState>,
    name: String,
) -> Result<ProjectSupervisor> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = crate::manifest::read_effective(&dir.join("stackvo.json"), &name)?;
    let default_server = crate::config::Env::load(&root)?.default_server();

    let Some(conf) = crate::generator::supervisord_conf_for(&manifest, &default_server) else {
        return Err(Error::new(
            Code::Conflict,
            format!("{name} runs its server without supervisord, so there is no config to apply"),
        ));
    };

    let _busy = state.inflight.acquire(format!("supervisor:{name}:apply"))?;
    let target = crate::supervisor::for_project(&name);

    let written = target
        .exec_with(
            &["tee".to_string(), SUPERVISORD_CONF_IN_CONTAINER.to_string()],
            Some(&conf),
        )
        .await?;
    if written.code != 0 {
        let reach = crate::supervisor::classify(&format!("{}{}", written.stdout, written.stderr));
        return Err(match reach {
            crate::supervisor::Reach::Stopped => {
                Error::new(Code::Conflict, format!("{name} is not running"))
            }
            _ => Error::new(
                Code::Conflict,
                format!(
                    "could not write {SUPERVISORD_CONF_IN_CONTAINER}: {}",
                    written.stderr.trim()
                ),
            ),
        });
    }

    for verb in ["reread", "update"] {
        let out = target
            .exec(&["supervisorctl".to_string(), verb.to_string()])
            .await?;
        let said = format!("{}{}", out.stdout, out.stderr);
        // `reread` reports a config it cannot parse as `ERROR: …` and exits
        // 2; `update` reports a group it could not start the same way. Both
        // are the reader's problem to see, so the line is the error.
        if let Some(line) = said.lines().find(|l| l.contains("ERROR")) {
            return Err(Error::new(
                Code::Conflict,
                format!("supervisorctl {verb}: {}", line.trim()),
            ));
        }
        if out.code != 0 {
            return Err(Error::new(
                Code::Conflict,
                format!("supervisorctl {verb} exited {}: {}", out.code, said.trim()),
            ));
        }
    }

    supervisor_project(state, name).await
}

/// Which processes one control verb applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Process,
    Group,
    All,
}

/// Start, stop, restart or signal — at a process, a group, or everything.
///
/// One command for the whole matrix rather than twelve, because supervisord
/// treats them as one: the verb and the scope pick the method name, and every
/// combination takes the same two arguments.
#[tauri::command]
pub async fn supervisor_control(
    state: State<'_, AppState>,
    name: String,
    scope: String,
    verb: String,
    target: Option<String>,
    signal: Option<String>,
) -> Result<serde_json::Value> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let scope = match scope.as_str() {
        "process" => Scope::Process,
        "group" => Scope::Group,
        "all" => Scope::All,
        other => {
            return Err(Error::new(
                Code::InvalidInput,
                format!("{other} is not a scope"),
            ))
        }
    };
    let subject = target.unwrap_or_default();
    if scope != Scope::All && subject.trim().is_empty() {
        return Err(Error::new(
            Code::InvalidInput,
            "this verb needs something to apply to",
        ));
    }

    let _busy = state
        .inflight
        .acquire(format!("supervisor:{name}:{subject}"))?;
    let supervisord = crate::supervisor::for_project(&name);

    let method = |suffix: &str| -> String {
        match scope {
            Scope::Process => format!("supervisor.{suffix}Process"),
            Scope::Group => format!("supervisor.{suffix}ProcessGroup"),
            Scope::All => format!("supervisor.{suffix}AllProcesses"),
        }
    };
    let args = |wait: bool| -> Vec<serde_json::Value> {
        match scope {
            Scope::All => vec![serde_json::json!(wait)],
            _ => vec![serde_json::json!(subject), serde_json::json!(wait)],
        }
    };

    match verb.as_str() {
        "start" => supervisord.call(&method("start"), &args(true)).await,
        "stop" => supervisord.call(&method("stop"), &args(true)).await,
        // Two calls and not a method: supervisord has no `restartProcess`, and
        // a UI offering one would be offering a verb the daemon does not have.
        // Stopping something already stopped is a refusal, and here it is the
        // expected first half of the pair — so it is allowed to fail and the
        // start is what has to work.
        "restart" => {
            let _ = supervisord.call(&method("stop"), &args(true)).await;
            supervisord.call(&method("start"), &args(true)).await
        }
        "signal" => {
            let signal = signal.unwrap_or_else(|| "HUP".to_string());
            let method = match scope {
                Scope::Process => "supervisor.signalProcess",
                Scope::Group => "supervisor.signalProcessGroup",
                Scope::All => "supervisor.signalAllProcesses",
            };
            let args = match scope {
                Scope::All => vec![serde_json::json!(signal)],
                _ => vec![serde_json::json!(subject), serde_json::json!(signal)],
            };
            supervisord.call(method, &args).await
        }
        "clearLog" => {
            let method = match scope {
                Scope::All => "supervisor.clearAllProcessLogs",
                _ => "supervisor.clearProcessLogs",
            };
            let args = match scope {
                Scope::All => vec![],
                _ => vec![serde_json::json!(subject)],
            };
            supervisord.call(method, &args).await
        }
        other => Err(Error::new(
            Code::InvalidInput,
            format!("{other} is not something to do to a process"),
        )),
    }
}

/// The tail of one process's log.
#[tauri::command]
pub async fn supervisor_log(
    state: State<'_, AppState>,
    name: String,
    process: String,
    channel: Option<String>,
    lines: Option<i64>,
) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let supervisord = crate::supervisor::for_project(&name);

    let method = match channel.as_deref() {
        Some("stderr") => "supervisor.tailProcessStderrLog",
        _ => "supervisor.tailProcessStdoutLog",
    };
    let value = supervisord
        .call(
            method,
            &[
                serde_json::json!(process),
                serde_json::json!(0),
                serde_json::json!(lines.unwrap_or(500).clamp(10, 5000)),
            ],
        )
        .await?;

    Ok(value
        .get(0)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string())
}

/// The health checks configured for one project.
#[tauri::command]
pub fn supervisor_checks(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::supervisor::Check>> {
    let root = state.root()?;
    Ok(crate::supervisor::checks_for(&root, &name))
}

/// Add a check, or replace the one already on that process.
#[tauri::command]
pub fn supervisor_check_save(
    state: State<'_, AppState>,
    check: crate::supervisor::Check,
) -> Result<Vec<crate::supervisor::Check>> {
    let root = state.root()?;
    let project = check.project.clone();
    crate::supervisor::upsert_check(&root, check)?;
    Ok(crate::supervisor::checks_for(&root, &project))
}

#[tauri::command(async)]
pub fn supervisor_check_remove(
    state: State<'_, AppState>,
    name: String,
    process: String,
) -> Result<Vec<crate::supervisor::Check>> {
    let root = state.root()?;
    crate::supervisor::remove_check(&root, &name, &process)?;
    Ok(crate::supervisor::checks_for(&root, &name))
}

/// Run one check now, without waiting for the next poll.
///
/// Takes the check rather than a name so a form can try what is on screen
/// before it is saved.
#[tauri::command]
pub async fn supervisor_check_run(
    check: crate::supervisor::Check,
) -> Result<crate::supervisor::CheckResult> {
    check.validate()?;
    Ok(crate::supervisor::probe(&check).await)
}
