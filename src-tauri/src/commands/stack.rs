use super::*;

// ---------------------------------------------------------------- engine

#[tauri::command]
pub async fn engine_status() -> Result<EngineStatus> {
    // Deliberately infallible: "Docker is down" is a displayable state, not an
    // error. Returning Err here would leave the UI unable to say why.
    Ok(engine::status().await)
}

#[tauri::command(async)]
pub fn engine_start() -> Result<()> {
    engine::start()
}

// ---------------------------------------------------------------- catalog

#[tauri::command]
pub fn catalog_get(state: State<'_, AppState>) -> Result<Catalog> {
    let root = state.root()?;
    build_catalog(&root)
}

/// A server's extra directives, as the user last saved them.
///
/// The raw file, comments and all — the stripping that keeps an untouched
/// workspace byte-identical happens at render time, not here. An editor that
/// showed the stripped version would delete the instructions the first time it
/// was saved.
///
/// A workspace with no file falls back to the copy in the binary, which is
/// eighteen lines of explanation and not one directive — so it renders to
/// nothing either way, and the editor opens on the instructions rather than on
/// an empty box. That mattered from the moment `install` stopped writing the
/// file: an empty editor does not tell anybody that nginx directives are a
/// thing they can add, and this pane is the only place that says so.
#[tauri::command(async)]
pub fn server_config_get(state: State<'_, AppState>, server: String) -> Result<String> {
    let root = state.root()?;
    let path = checked_server_config(&root, &server)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(crate::skeleton::read_template(
            &root,
            &format!("core/servers/{server}.conf"),
        )
        .unwrap_or_default()),
        Err(e) => Err(Error::io(format!("reading {}", path.display()), e)),
    }
}

/// One shipped file, and whether this workspace has taken it over.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateFile {
    /// Relative to the workspace root, and the id every other call takes.
    pub path: String,
    /// There is a copy on disk, so the workspace's version is what renders.
    pub overridden: bool,
}

/// Every template the app ships, and which ones this workspace has changed.
///
/// This list could not be produced at all until installing stopped copying
/// everything to disk: with all thirty files present in every workspace, "has
/// a copy" meant "was installed" rather than "was changed".
#[tauri::command]
pub fn templates_list(state: State<'_, AppState>) -> Result<Vec<TemplateFile>> {
    let root = state.root()?;
    Ok(crate::skeleton::overridable()
        .into_iter()
        .map(|path| TemplateFile {
            overridden: root.join(&path).is_file(),
            path,
        })
        .collect())
}

/// Copy the shipped file into the workspace and return where it landed.
///
/// The absolute path is the useful return: the caller's next move is to open
/// the file in the user's own editor, which is a better place to edit compose
/// YAML than a box in a settings pane.
#[tauri::command]
pub fn template_override(state: State<'_, AppState>, path: String) -> Result<String> {
    let root = state.root()?;
    crate::skeleton::materialize(&root, &path)?;
    Ok(root.join(&path).display().to_string())
}

/// Drop the workspace's copy and go back to the version in the binary.
///
/// Destructive by definition — the file being deleted is the user's edit — so
/// the front end asks first. Nothing here is undoable.
#[tauri::command]
pub fn template_revert(state: State<'_, AppState>, path: String) -> Result<()> {
    let root = state.root()?;
    crate::skeleton::revert(&root, &path)
}

#[tauri::command(async)]
pub fn server_config_set(
    state: State<'_, AppState>,
    server: String,
    content: String,
) -> Result<()> {
    let root = state.root()?;
    let path = checked_server_config(&root, &server)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;
    }
    crate::atomic::write(&path, &content)
}

/// Only the servers whose config is generated as a file.
///
/// Apache is configured by `sed` inside its own Dockerfile and Swoole by an
/// inline script, so there is nothing for a snippet to be added to. Accepting
/// the name anyway would write a file that is never read — the exact shape of
/// `core/templates/servers/`, which is what this replaced.
fn checked_server_config(root: &std::path::Path, server: &str) -> Result<std::path::PathBuf> {
    if !matches!(server, "nginx" | "caddy" | "frankenphp") {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{server} is not configured through a file"),
        )
        .with_hint(crate::hints::SERVER_DIRECTIVES_UNSUPPORTED));
    }
    Ok(crate::generator::server_config_path(root, server))
}

// ---------------------------------------------------------------- env

#[tauri::command]
pub fn env_get(state: State<'_, AppState>) -> Result<std::collections::BTreeMap<String, String>> {
    let root = state.root()?;
    // Secret-suffixed values never cross the boundary; see env.schema.json.
    Ok(Env::load(&root)?.redacted())
}

/// The defaults the binary carries, so the UI can tell a decision from a
/// default.
///
/// `env_get` returns the merged view, which is what most callers want and
/// exactly the wrong thing for a settings form: every value looks equally
/// chosen, including the ones nobody chose. With this the form can say "this
/// is the default" and offer to go back to it, which is the difference between
/// a settings screen and a wall of populated text fields.
#[tauri::command]
pub fn env_defaults() -> std::collections::BTreeMap<String, String> {
    crate::config::EMBEDDED
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

// ---------------------------------------------------------------- .env writes

#[tauri::command]
pub fn env_set(
    state: State<'_, AppState>,
    patch: std::collections::BTreeMap<String, String>,
) -> Result<()> {
    let root = state.root()?;
    let outcome = env_writer::apply(&root, &patch);

    // The suffix is the one key in this file the responder is built around, and
    // a responder still serving the old TLD answers for names nothing renders
    // any more and refuses the ones it does.
    if outcome.is_ok() && patch.contains_key("DEFAULT_TLD_SUFFIX") {
        crate::state::restart_dns_if_running(&state);
    }

    // The keys, never the values. `.env` is where the passwords are, and a
    // trail that carries them is one nobody can hand to anybody — the same rule
    // `logging.rs` states about payloads.
    crate::audit::record(
        "env_set",
        patch.keys().cloned().collect::<Vec<_>>().join(", "),
        crate::audit::Outcome::from(outcome.is_ok()),
    );
    outcome
}

// ---------------------------------------------------------------- generate

#[tauri::command]
pub async fn generate_run(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: Option<String>,
) -> Result<String> {
    let (root, _busy) = state.stack_op()?;
    let scope = scope.unwrap_or_else(|| "all".into());
    let operation_id = events::next_operation_id("generate");
    crate::ops::generate_run(&app_events::sink(&app), &root, &operation_id, &scope).await?;
    Ok(operation_id)
}

// ---------------------------------------------------------------- compose

#[tauri::command]
pub async fn compose_up(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: Option<String>,
    profiles: Option<Vec<String>>,
) -> Result<String> {
    let (root, _busy) = state.stack_op()?;
    let mode = mode.unwrap_or_else(|| "minimal".into());
    let operation_id = events::next_operation_id("up");
    crate::ops::stack_up(
        &app_events::sink(&app),
        &root,
        &operation_id,
        &mode,
        &profiles.unwrap_or_default(),
    )
    .await?;
    Ok(operation_id)
}

/// Bring the whole stack down.
///
/// The web UI could not offer this at all: stopping the stack would have
/// stopped the container serving the dashboard, so the button could not exist.
#[tauri::command]
pub async fn compose_down(app: AppHandle, state: State<'_, AppState>) -> Result<String> {
    let (root, _busy) = state.stack_op()?;
    let operation_id = events::next_operation_id("down");
    crate::ops::stack_down(&app_events::sink(&app), &root, &operation_id).await?;
    Ok(operation_id)
}

// ------------------------------------------------- migrating a compose file

/// What reading a project's `docker-compose.yml` would produce.
///
/// Everything the review needs, in one round trip: what was read, the manifest
/// it implies, and the `.env` diff enabling its services would make.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPlan {
    pub migration: crate::migrate::Migration,
    /// The proposed `stackvo.json`, already validated against the schema —
    /// reviewing a spec that would then be refused is a review of nothing.
    pub spec: serde_json::Value,
    /// Services to enable, as the same reviewed diff a preset import shows.
    pub env: crate::preset::Plan,
    /// True when the directory already has a manifest, so this is a comparison
    /// rather than an adoption.
    pub already_managed: bool,
}

/// Read a project's compose file and say what importing it would do.
#[tauri::command]
pub async fn migrate_scan(state: State<'_, AppState>, name: String) -> Result<MigrationPlan> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("directory {name}")));
    }

    let Some(compose) = detect::compose_file(&dir) else {
        return Err(Error::not_found(format!("a compose file in {name}"))
            .with_hint(crate::hints::COMPOSE_FILE_NOT_FOUND));
    };

    let migration = crate::migrate::read(&compose).await?;
    let detected = detect::detect(&dir);
    let spec = crate::migrate::migrated_spec(
        &name,
        &detected,
        &migration,
        &Env::load(&root)?,
        &crate::certs::suffix(&root),
    );

    // Validated here rather than at adopt time: a review of a spec that would
    // then be refused is a review of nothing.
    manifest::parse_spec(&spec, &name)?;

    let env = Env::load(&root)
        .map(|env| {
            crate::preset::plan(
                &env,
                &crate::contracts::env_schema().service_catalog(),
                &crate::migrate::to_preset(&migration, Some(name.clone())),
            )
        })
        .unwrap_or_else(|_| {
            crate::preset::plan(
                &Env::parse(""),
                &crate::contracts::env_schema().service_catalog(),
                &crate::migrate::to_preset(&migration, Some(name.clone())),
            )
        });

    Ok(MigrationPlan {
        migration,
        spec,
        env,
        already_managed: dir.join("stackvo.json").is_file(),
    })
}

/// Import it: adopt the project, then enable the services it named.
///
/// The two halves in that order. Adoption is the one that can fail on a schema
/// violation, and enabling services for a project that then did not get created
/// leaves the stack carrying a database nothing uses.
#[tauri::command]
pub async fn migrate_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    spec: Option<serde_json::Value>,
    services: Option<bool>,
) -> Result<MigrationPlan> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("migrate")?;

    let plan = migrate_scan(state.clone(), name.clone()).await?;

    if !plan.already_managed {
        // The reviewed spec, or the one just computed. Passing it back is what
        // lets the user correct a document root before it is written.
        let spec = spec.unwrap_or_else(|| plan.spec.clone());
        // The compose importer builds a full spec, domain included.
        project_adopt(app.clone(), state.clone(), name.clone(), Some(spec), None).await?;
    }

    if services.unwrap_or(true) && !plan.env.changes.is_empty() {
        crate::env_writer::apply(&root, &crate::preset::patch(&plan.env))?;
        app_events::emit(
            &app,
            "preset:applied",
            serde_json::json!({ "changed": plan.env.changes.len() }),
        );
    }

    // Re-read, so what comes back describes the state that now exists rather
    // than the one that did before the write.
    migrate_scan(state, name).await
}

// ------------------------------------------------------------ stack presets

/// This stack as a preset, for preview and for copying.
#[tauri::command]
pub fn preset_export(
    state: State<'_, AppState>,
    name: Option<String>,
) -> Result<crate::preset::Preset> {
    crate::preset::export_current(&state.root()?, name)
}

/// Write it to a file the user picked.
#[tauri::command]
pub fn preset_save(
    state: State<'_, AppState>,
    path: String,
    name: Option<String>,
) -> Result<String> {
    let root = state.root()?;
    let target = std::path::PathBuf::from(&path);
    crate::preset::save(&root, &target, name)?;
    Ok(path)
}

/// What importing this file would change, without changing anything.
#[tauri::command]
pub fn preset_plan(state: State<'_, AppState>, path: String) -> Result<crate::preset::Plan> {
    crate::preset::plan_file(&state.root()?, std::path::Path::new(&path))
}

/// Import it. Re-planned inside `apply`, so a `.env` that moved between the
/// review and the click is not overwritten with a stale diff.
#[tauri::command]
pub fn preset_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<crate::preset::Plan> {
    let root = state.root()?;

    // `.env` has several writers — env_set, service_enable/disable — and this
    // one rewrites many keys at once. The lock inside env_writer serialises the
    // read-modify-write; this serialises the plan against it too, so the diff
    // that is applied is the diff that was planned.
    let _busy = state.inflight.acquire("preset")?;

    let plan = crate::preset::apply_file(&root, std::path::Path::new(&path))?;
    if !plan.changes.is_empty() {
        app_events::emit(
            &app,
            "preset:applied",
            serde_json::json!({ "changed": plan.changes.len() }),
        );
    }
    Ok(plan)
}

async fn compose_profile_up(
    app: &AppHandle,
    root: &std::path::Path,
    subject: &str,
    profile: &str,
) -> Result<String> {
    let operation_id = events::next_operation_id("up");
    let mut args = runner::compose_base_args(root);
    args.extend(runner::profile_args("custom", &[profile.to_string()])?);
    args.extend([
        "up".into(),
        "-d".into(),
        "--build".into(),
        "--pull=missing".into(),
    ]);

    runner::run_operation(
        &app_events::sink(app),
        runner::Operation::docker(
            &operation_id,
            subject,
            ("compose:progress", "compose:done"),
            &args,
            root,
        ),
    )
    .await?;
    Ok(operation_id)
}

#[tauri::command]
pub async fn compose_up_project(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    // Project profiles are prefixed; service profiles are not.
    let profile = format!("project-{name}");
    compose_profile_up(&app, &root, &name, &profile).await
}

#[tauri::command]
pub async fn compose_restart(app: AppHandle, state: State<'_, AppState>) -> Result<String> {
    let (root, _busy) = state.stack_op()?;
    let operation_id = events::next_operation_id("restart");

    let mut args = runner::compose_base_args(&root);
    args.extend([
        "--profile".into(),
        "core".into(),
        "--profile".into(),
        "services".into(),
        "--profile".into(),
        "projects".into(),
        "restart".into(),
    ]);

    runner::run_operation(
        &app_events::sink(&app),
        runner::Operation::docker(
            &operation_id,
            "stack",
            ("compose:progress", "compose:done"),
            &args,
            &root,
        ),
    )
    .await?;
    Ok(operation_id)
}

/// Reclaim space from dangling images and — only when explicitly asked —
/// unused volumes and the build cache.
///
/// `build_cache` defaults to `Keep`. `Dangling` is what a project deletion
/// already does for itself; `All` is the one that reclaims the shared layers
/// every project image is built on, and costs each of them a full rebuild.
/// A level rather than a flag because those are two different bargains.
///
/// Volumes are opt-in per call rather than a default, because the engine's
/// "unused" means "not currently mounted": the database of a project that
/// happens to be stopped qualifies. The UI states this before offering it.
#[tauri::command]
pub async fn docker_prune(
    state: State<'_, AppState>,
    images: bool,
    volumes: bool,
    build_cache: Option<engine::BuildCache>,
) -> Result<engine::PruneReport> {
    // One prune at a time: two concurrent passes double-report the same bytes.
    let _busy = state.inflight.acquire("prune")?;
    engine::prune(images, volumes, build_cache.unwrap_or_default()).await
}

/// Take `.env` out of git, the standard way, and say what is left to do.
///
/// ## Why the app does this rather than telling somebody to
///
/// A finding people cannot act on is a finding they turn off, and this
/// particular repair is easy to get half right: the common half-fix is deleting
/// the file in a later commit, which takes it out of the working tree and
/// leaves every value in the history.
///
/// The three mechanical steps are done — untrack, ignore, write the example —
/// and the fourth is reported rather than attempted, because it is not this
/// app's to take: **rotate what was in it.** See [`crate::leaks::untrack_env`]
/// for what each step is and why it is that step.
///
/// Audited, because it writes to files in somebody's repository — the same
/// reason writing an IDE's debug configuration is.
#[tauri::command]
pub async fn env_untrack(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::leaks::Untracked> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;

    if !crate::worktree::is_repository(&dir) {
        return Err(Error::new(
            Code::Unsupported,
            format!("{name} is not a git repository, so there is nothing tracking its .env"),
        ));
    }

    let outcome = crate::leaks::untrack_env(&dir).await;

    crate::audit::record_with(
        "env_untrack",
        &name,
        crate::audit::Outcome::from(outcome.is_ok()),
        outcome.as_ref().ok().map(|done| {
            // The detail worth having later is not that a button was pressed;
            // it is whether the values were ever pushed, which is the question
            // somebody asks when they find out.
            format!(
                "untracked {}, ignored {}, example {}, still in history {}",
                done.untracked, done.ignored, done.example_keys, done.still_in_history
            )
        }),
    );

    outcome
}

// ---------------------------------------------------------------- generator preview

/// Render a project's Dockerfile, without writing it.
///
/// What the build would use, answered from the manifest rather than from
/// whatever is currently on disk — so an edit can be looked at before anything
/// is regenerated.
///
/// Strict mode is the second reason it exists. The generator that writes the
/// real file drops an extension it cannot build and carries on; strict refuses
/// and says which one. Both answers are worth having, which is why the caller
/// picks.
#[tauri::command(async)]
pub fn project_dockerfile_preview(
    state: State<'_, AppState>,
    name: String,
    strict: Option<bool>,
) -> Result<serde_json::Value> {
    let root = state.root()?;
    let m = manifest::read(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )?;
    let env = Env::load(&root)?;

    let opts = crate::generator::ToolchainOptions {
        tools: env.list("PHP_DEFAULT_TOOLS"),
        apt_packages: env.list("PHP_DEFAULT_APT_PACKAGES"),
        composer_version: env
            .get("PHP_TOOL_COMPOSER_VERSION")
            .unwrap_or("latest")
            .to_string(),
        nodejs_version: env
            .get("PHP_TOOL_NODEJS_VERSION")
            .unwrap_or("20")
            .to_string(),
    };

    let strict = strict.unwrap_or(true);
    let rendered =
        crate::generator::render_from_manifest(&m, &opts, strict, &env.default_server())?;

    // What a non-strict render drops without telling anyone — which is what
    // the file on disk was written by.
    let skipped = m
        .php
        .as_ref()
        .and_then(|php| crate::generator::resolve(&php.version, &php.extensions, false).ok())
        .map(|plan| plan.skipped)
        .unwrap_or_default();

    // The file this project would actually be built from, so the render above
    // can be diffed against it. Note what the diff means: both sides come from
    // the same generator, so a difference is the file on disk being stale —
    // the manifest changed and nothing has regenerated since — and never a
    // disagreement between two implementations. It was one, once: this
    // compared against what a Bash generator had written, and reported it in
    // those terms long after that generator stopped existing.
    let generated_path = if m.runtime != "php" {
        workspace::project_dir(&root, &name)?.join("Dockerfile")
    } else {
        root.join("generated/projects")
            .join(&name)
            .join("Dockerfile")
    };

    Ok(serde_json::json!({
        "project": name,
        "runtime": m.runtime,
        "server": m.server,
        "dockerfile": rendered,
        "skipped": skipped.into_iter().map(|(ext, reason)| {
            serde_json::json!({ "extension": ext, "reason": reason })
        }).collect::<Vec<_>>(),
        "generatedPath": generated_path.display().to_string(),
        // Only meaningful for the non-strict render, which is the mode the file
        // on disk was written in. A strict render differs from it by design, so
        // the caller does not ask this question in strict mode.
        "matchesGenerated": std::fs::read_to_string(&generated_path)
            .map(|existing| existing == rendered)
            .unwrap_or(false),
    }))
}

// ---------------------------------------------------------------- generator verification

/// Render every generated file and compare it against what is on disk.
///
/// A drift check. A workspace goes out of step in two ordinary ways — somebody
/// edits a generated file by hand, or a manifest changes and nothing
/// regenerates — and neither leaves a mark anywhere else: the stack keeps
/// running from files that no longer describe what the app thinks it is
/// running.
///
/// It was a migration gate first, comparing a Rust port against the Bash
/// generator it was written to replace, and that is where the shape came from.
/// The Bash generator is gone; the comparison outlived it because "does disk
/// match what we would write" is worth asking on its own.
///
/// Reads only. It never writes a generated file.
#[tauri::command]
pub fn generator_verify(state: State<'_, AppState>) -> Result<serde_json::Value> {
    crate::generator::verify_generator(&state.root()?)
}

// ---------------------------------------------------------------- staged takeover

/// Which generator produces the files.
///
/// The port cannot simply replace the Bash generator: its output is the input
/// to every container the user runs, so "probably identical" is not a standard
/// worth shipping. These modes make the handover reversible and self-checking.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GeneratorEngine {
    /// Retired. Kept in the enum so an old caller gets a sentence about what
    /// happened instead of a deserialisation error.
    Bash,
    /// Render without writing and report drift against what is on disk.
    Verify,
    /// Rust writes. The default and, since the takeover, the only writer.
    #[default]
    /// This is a takeover that cannot silently change anyone's images.
    Rust,
}

#[tauri::command]
pub async fn generate_with(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: Option<String>,
    engine_mode: Option<GeneratorEngine>,
) -> Result<serde_json::Value> {
    // Writes the same files as generate_run, so it shares the same key.
    let (root, _busy) = state.stack_op()?;
    let scope = scope.unwrap_or_else(|| "all".into());
    let mode = engine_mode.unwrap_or_default();
    let operation_id = events::next_operation_id("generate");

    app_events::emit(
        &app,
        "generate:start",
        serde_json::json!({ "operationId": operation_id, "scope": scope, "engine": format!("{mode:?}") }),
    );

    // The staged takeover is over: the Rust generator took over once the
    // parity check reached 28/28 on real data, and the Bash engine was
    // retired with it. The mode survives as two behaviours, not three.
    match mode {
        GeneratorEngine::Bash => Err(Error::new(
            Code::Unsupported,
            "The Bash engine was retired after the Rust port reached byte parity on every file.",
        )
        .with_hint(crate::hints::USE_GENERATE_RUN)),

        // Verify without writing: now a *drift* check — does what is on disk
        // still match what this generator would write? Catches hand-edited
        // generated files, which byte parity used to catch by accident.
        GeneratorEngine::Verify => Ok(serde_json::json!({
            "operationId": operation_id,
            "engine": "verify",
            "report": crate::generator::verify_generator(&root)?,
        })),

        GeneratorEngine::Rust => {
            generate(&app, &root, &operation_id, &scope).await?;
            Ok(serde_json::json!({
                "operationId": operation_id,
                "engine": "rust",
                "report": crate::generator::verify_generator(&root)?,
            }))
        }
    }
}
