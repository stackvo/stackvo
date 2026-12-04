use super::*;

// ---------------------------------------------------------------- projects

#[tauri::command]
pub async fn projects_list(state: State<'_, AppState>) -> Result<Vec<Project>> {
    let root = state.root()?;
    list_projects(&root).await
}

/// Start a project: the container, then its `post-start` hooks — the same
/// sequence `stackvo start` and the MCP server's tool run, from
/// [`crate::ops::project_lifecycle`]. The window adds the one-operation guard.
#[tauri::command]
pub async fn project_start(app: AppHandle, state: State<'_, AppState>, name: String) -> Result<()> {
    let (root, _busy) = state.project_op(&name)?;
    crate::ops::project_lifecycle(&app_events::sink(&app), &root, &name, events::START).await
}

/// Stop a project: its `pre-stop` hooks, then the container.
#[tauri::command]
pub async fn project_stop(app: AppHandle, state: State<'_, AppState>, name: String) -> Result<()> {
    let (root, _busy) = state.project_op(&name)?;
    crate::ops::project_lifecycle(&app_events::sink(&app), &root, &name, events::STOP).await
}

/// Restart a project: both ends of its hooks, around the container restart.
#[tauri::command]
pub async fn project_restart(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<()> {
    let (root, _busy) = state.project_op(&name)?;
    crate::ops::project_lifecycle(&app_events::sink(&app), &root, &name, events::RESTART).await
}

// ---------------------------------------------------------------- build

// ---------------------------------------------------------- lifecycle hooks

/// Run a project's hooks for one lifecycle event.
///
/// Everything about *whether* a step runs is `hooks::plan`'s; this reads the
/// three inputs it needs and reports what happened.
///
/// **A hook failure does not fail the operation it hangs off.** A container
/// that started is started, and reporting the start as failed because a
/// convenience afterwards did not work would leave nobody able to tell which
/// half broke. The failure is emitted on the hook's own events and logged here.
/// The window's way of asking for a project's hooks: build the sink, then hand
/// off to the Tauri-free body in [`crate::hooks::run_for_project`].
///
/// It used to be that body. It moved so the CLI could run the *same* hooks
/// rather than a second copy — `stackvo stop` and the stop button now differ in
/// where the progress goes and in nothing else.
async fn run_hooks(
    app: &AppHandle,
    root: &std::path::Path,
    name: &str,
    event: crate::hooks::Event,
) {
    crate::hooks::run_for_project(&app_events::sink(app), root, name, event).await
}

/// What would run for a project's hooks, and what would not.
#[tauri::command]
pub fn project_hooks_plan(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::hooks::Plan>> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;
    let consent = crate::hooks::consent_path()
        .map(|path| crate::hooks::read_consent(&path))
        .unwrap_or_default();
    let policy = crate::policy::current().hooks();

    Ok(crate::hooks::Event::ALL
        .iter()
        .map(|event| crate::hooks::plan(&name, &manifest.hooks, *event, policy, &consent))
        .collect())
}

/// One container a repository brought with it, with the two names it derives.
///
/// The manifest already reaches the front end and this could have been a field
/// read off it. The derived names are why it is not: `container` is the
/// hostname the application connects to and `volume` is what `docker volume`
/// calls the state, and both come from `sidecar::container_name` /
/// `sidecar::volume_name`. Deriving them in JavaScript would be a second copy
/// of a naming rule whose whole purpose is that two clones of one repository
/// cannot collide.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredSidecar {
    pub id: String,
    pub image: String,
    pub about: String,
    pub command: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub volumes: Vec<SidecarVolume>,
    /// `stackvo-<project>-<id>` — what the application connects to.
    ///
    /// There is no host address to report beside it, and that is by
    /// construction rather than by omission: a sidecar has no host port and no
    /// host path (project.schema.json), so the only way in is from inside the
    /// project's own network.
    pub container: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarVolume {
    /// The handle the manifest gave it.
    pub name: String,
    /// Where it is mounted inside the container.
    pub path: String,
    /// What `docker volume ls` calls it.
    pub volume: String,
}

/// The containers this project's own repository declares.
///
/// A project with no `sidecars` key answers with an empty list rather than an
/// error: declaring none is the ordinary case, and every project in this
/// workspace does it.
#[tauri::command]
pub fn project_sidecars(state: State<'_, AppState>, name: String) -> Result<Vec<DeclaredSidecar>> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    Ok(manifest
        .sidecars
        .iter()
        .map(|(id, sidecar)| DeclaredSidecar {
            container: crate::sidecar::container_name(&name, id),
            volumes: sidecar
                .volumes
                .iter()
                .map(|volume| SidecarVolume {
                    volume: crate::sidecar::volume_name(&name, id, &volume.name),
                    name: volume.name.clone(),
                    path: volume.path.clone(),
                })
                .collect(),
            id: id.clone(),
            image: sidecar.image.clone(),
            about: sidecar.about.clone(),
            command: sidecar.command.clone(),
            env: sidecar.env.clone(),
        })
        .collect())
}

/// One component of this repository, with the two names it is reached by.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredComponent {
    pub id: String,
    pub runtime: String,
    pub path: String,
    /// The hostname a browser reaches it at. Absent for a part that is not
    /// meant to be reached from outside — a queue worker, a scheduler.
    pub domain: Option<String>,
    pub version: String,
    pub install: Option<String>,
    pub build: Option<String>,
    pub start: String,
    pub port: u16,
    /// `stackvo-<project>-<id>`, which is what the project's other containers
    /// connect to. No host address beside it, and by construction rather than
    /// by omission: a component has no host port.
    pub container: String,
}

/// The other runtimes this repository declared.
///
/// A separate command from `project_sidecars` because they are separate
/// declarations answering separate questions — see [`crate::component`] for the
/// table. A project with no `components` key answers with an empty list rather
/// than an error: declaring none is the ordinary case, and it is the case every
/// project that existed before the field is in.
#[tauri::command]
pub fn project_components(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<DeclaredComponent>> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    Ok(manifest
        .components
        .iter()
        .map(|(id, component)| DeclaredComponent {
            container: crate::component::container_name(&name, id),
            id: id.clone(),
            runtime: component.runtime.clone(),
            path: component.path.clone(),
            domain: component.domain.clone(),
            version: component.version.clone(),
            install: component.install.clone(),
            build: component.build.clone(),
            start: component.start.clone(),
            port: component.port,
        })
        .collect())
}

/// Agree to this project's host commands, exactly as they are now.
///
/// The digest is sent back by the caller rather than recomputed here, and that
/// is the point of the round trip: it is a receipt for the list the person
/// actually read. If the manifest changed between the screen being drawn and
/// the button being pressed, the digest no longer matches and the grant is
/// refused — which is the whole property that makes this consent rather than a
/// checkbox.
#[tauri::command]
pub fn project_hooks_approve(
    state: State<'_, AppState>,
    name: String,
    digest: String,
) -> Result<Vec<crate::hooks::Plan>> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    let current = manifest.hooks.host_digest().ok_or_else(|| {
        Error::new(
            Code::InvalidInput,
            format!("{name} has no host commands to approve"),
        )
    })?;
    if current != digest {
        return Err(Error::new(
            Code::Conflict,
            "the commands changed since they were shown; read them again before approving"
                .to_string(),
        ));
    }

    let path = crate::hooks::consent_path().ok_or_else(|| {
        Error::new(
            Code::Unsupported,
            "no application directory on this platform",
        )
    })?;
    let mut consent = crate::hooks::read_consent(&path);
    consent.grant(&name, &current);
    crate::hooks::write_consent(&path, &consent)?;

    project_hooks_plan(state, name)
}

/// Withdraw approval. Takes no digest — you may always revoke.
#[tauri::command]
pub fn project_hooks_revoke(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::hooks::Plan>> {
    let path = crate::hooks::consent_path().ok_or_else(|| {
        Error::new(
            Code::Unsupported,
            "no application directory on this platform",
        )
    })?;
    let mut consent = crate::hooks::read_consent(&path);
    consent.revoke(&name);
    crate::hooks::write_consent(&path, &consent)?;

    project_hooks_plan(state, name)
}

#[tauri::command]
pub async fn project_build(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    no_cache: Option<bool>,
) -> Result<String> {
    let root = state.root()?;
    // Rejected before the build starts rather than after compose fails: the
    // name reaches `docker compose build <name>` as a service selector.
    workspace::project_dir(&root, &name)?;
    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    let operation_id = events::next_operation_id("build");

    app_events::emit(
        &app,
        "build:start",
        serde_json::json!({ "operationId": operation_id, "project": name }),
    );

    let outcome = async {
        // Step 1 — regenerate, so the Dockerfile matches the current manifest.
        generate(&app, &root, &operation_id, "projects").await?;

        // Step 2 — build just this project's service. The web UI ran a bare
        // `docker-compose build`, which rebuilt every project on disk.
        let mut args = runner::compose_base_args(&root);
        args.push("build".into());
        if no_cache.unwrap_or(false) {
            args.push("--no-cache".into());
        }
        args.push(name.clone());

        runner::run_operation(
            &app_events::sink(&app),
            runner::Operation::docker(
                &operation_id,
                &name,
                ("build:progress", "build:built"),
                &args,
                &root,
            ),
        )
        .await?;

        // Step 3 — (re)create the container from the fresh image.
        let mut up = runner::compose_base_args(&root);
        up.extend([
            "up".into(),
            "-d".into(),
            "--no-build".into(),
            "--no-deps".into(),
            name.clone(),
        ]);

        runner::run_operation(
            &app_events::sink(&app),
            runner::Operation::docker(
                &operation_id,
                &name,
                ("build:progress", "build:success"),
                &up,
                &root,
            ),
        )
        .await
    }
    .await;

    // After the container exists, not after the image: `post-build` steps are
    // things like `composer install`, and a step that runs inside a container
    // needs one to be there. Only on success — a build that failed leaves
    // whatever the previous image was, and running the new manifest's hooks
    // against it is a state nobody described.
    if outcome.is_ok() {
        run_hooks(&app, &root, &name, crate::hooks::Event::PostBuild).await;
    }

    if let Err(e) = &outcome {
        app_events::emit(
            &app,
            "build:error",
            serde_json::json!({
                "operationId": operation_id,
                "project": name,
                "error": e.message,
            }),
        );
    }
    outcome.map(|_| operation_id)
}

// ------------------------------------------------ idle projects

/// How long since each running project was last asked for anything.
#[tauri::command]
pub async fn projects_idle(state: State<'_, AppState>) -> Result<Vec<crate::idle::Idle>> {
    let root = state.root()?;
    let threshold = crate::idle::threshold_seconds(&root)?;

    let projects: Vec<(String, bool)> = list_projects(&root)
        .await?
        .into_iter()
        .map(|p| (p.name, p.running))
        .collect();

    let now = crate::crash::now_secs();

    Ok(crate::idle::assess(&root, &projects, threshold, now))
}

/// Stop every project past the threshold, and say which.
///
/// Returns what it stopped rather than a count. "3 projects suspended" is a
/// number somebody then has to go and match against a list; the names are the
/// thing they actually want, and this is a background action whose whole risk
/// is being surprising.
#[tauri::command]
pub async fn projects_suspend_idle(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<String>> {
    let idle = projects_idle(state.clone()).await?;
    let mut stopped = Vec::new();

    for entry in idle.iter().filter(|entry| entry.suspendable) {
        // Skipped rather than queued when something else holds the project: a
        // sweep that waited behind a build would stop a container the moment
        // the build finished, which is the opposite of idle.
        let Ok(_busy) = state.inflight.acquire(format!("project:{}", entry.project)) else {
            continue;
        };
        if crate::ops::lifecycle(
            &app_events::sink(&app),
            "project",
            &entry.project,
            events::STOP,
        )
        .await
        .is_ok()
        {
            stopped.push(entry.project.clone());
        }
    }

    Ok(stopped)
}

// ------------------------------------------------------ per-project settings

/// What this project sets for itself.
#[tauri::command]
pub fn site_settings(state: State<'_, AppState>, name: String) -> Result<serde_json::Value> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let config = crate::site::read(&root, &name);
    let server = crate::manifest::read(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )
    .ok()
    .and_then(|m| m.server.clone())
    .unwrap_or_else(|| {
        crate::config::Env::load(&root).map_or_else(
            |_| crate::config::DEFAULT_SERVER.to_string(),
            |env| env.default_server(),
        )
    });

    Ok(serde_json::json!({
        "env": config.env,
        "directoryListing": config.directory_listing,
        "sshAgent": config.ssh_agent,
        // Whether the two switches can do anything here at all, so the pane
        // says why rather than drawing a control that does nothing: Apache and
        // Swoole have no configuration file to put a directive in, and an agent
        // cannot be forwarded when none is running.
        "listingSupported": crate::site::listing_directives(&server).is_some(),
        "agentAvailable": crate::site::agent_socket().is_some(),
        "server": server,
    }))
}

/// Replace them. Returns the settings as they now stand.
///
/// Whole-document rather than per-key: it is three settings in one small file,
/// and three commands over one document is three chances for the file and the
/// screen to disagree about it — the same reasoning `routes_save` gives.
#[tauri::command]
pub async fn site_save(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    env: std::collections::BTreeMap<String, String>,
    directory_listing: bool,
    ssh_agent: bool,
) -> Result<serde_json::Value> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let _busy = state.inflight.acquire("site")?;

    crate::site::write(
        &root,
        &name,
        &crate::site::Config {
            env,
            directory_listing,
            ssh_agent,
            // Carried over untouched. Mounts are saved — and approved — only by
            // `site_mounts_save`, so saving a variable can never approve a
            // mount that arrived in a clone.
            mounts: crate::site::read(&root, &name).mounts,
        },
    )?;

    // The overlay carries the variables and the agent; the directory listing
    // is in a *generated* server config, so it needs the generator rather than
    // a compose flag. Both are done here so the reply describes a state that is
    // real on disk.
    crate::site::sync(&root);
    let operation_id = events::next_operation_id("site");
    generate(&app, &root, &operation_id, "projects").await?;

    app_events::emit(&app, "site:changed", serde_json::json!({ "project": name }));
    site_settings(state, name)
}

/// The host directories this project asks for, and whether each is applied.
#[tauri::command]
pub fn site_mounts(state: State<'_, AppState>, name: String) -> Result<Vec<crate::site::MountRow>> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    Ok(crate::site::mount_rows(&root, &name))
}

/// Replace them, and approve every one on this machine.
///
/// A separate command from `site_save` on purpose: approving a mount is a
/// decision about this machine's files, and it must not ride along with a
/// variable somebody changed in the same pane.
#[tauri::command]
pub async fn site_mounts_save(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    mounts: Vec<crate::site::Mount>,
) -> Result<Vec<crate::site::MountRow>> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let _busy = state.inflight.acquire("site")?;

    crate::site::save_mounts(&root, &name, mounts)?;
    // A compose overlay only: nothing generated depends on it, and every
    // compose command re-renders the overlay before it runs anyway.
    crate::site::sync(&root);

    app_events::emit(&app, "site:changed", serde_json::json!({ "project": name }));
    Ok(crate::site::mount_rows(&root, &name))
}

// ---------------------------------------------------------------- projects

#[tauri::command]
pub async fn project_get(state: State<'_, AppState>, name: String) -> Result<Project> {
    let root = state.root()?;
    list_projects(&root)
        .await?
        .into_iter()
        .find(|p| p.name == name)
        .ok_or_else(|| Error::not_found(format!("project {name}")))
}

/// The committed manifest, which is what the editor edits.
///
/// `read_committed`, not `read`: this text round-trips straight back through
/// `project_manifest_write`, so handing it the effective manifest would offer
/// somebody this machine's overrides to save into the file the team shares.
/// `manifest::write` refuses that, which means the editor would simply stop
/// being able to save — correct, and a bad way to find out. The overrides have
/// their own pair of commands below.
#[tauri::command]
pub fn project_manifest_read(state: State<'_, AppState>, name: String) -> Result<Manifest> {
    let root = state.root()?;
    manifest::read_committed(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )
}

/// The committed manifest as **text**, which is what the editor edits.
///
/// Its own command rather than a field on the one above, because the two
/// answers have different shapes and only one of them may be posted back:
/// `project_manifest_write` parses the file's spelling, and the reader's view
/// is spelled for this boundary. See [`manifest::read_text`].
#[tauri::command]
pub fn project_manifest_text(state: State<'_, AppState>, name: String) -> Result<String> {
    let root = state.root()?;
    manifest::read_committed_text(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )
}

/// This machine's overrides for a project.
#[tauri::command]
pub fn project_local_read(
    state: State<'_, AppState>,
    name: String,
) -> Result<manifest::LocalOverride> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    manifest::read_local(&dir, &name)
}

/// Write this machine's overrides, or remove them when the text is empty.
///
/// Text rather than a parsed object, unlike `project_manifest_write`. That one
/// takes a `ProjectManifest` because the form builds it field by field; this is
/// a file somebody types, and round-tripping it through a struct would drop the
/// comments — no, JSON has none — but it would also silently reorder and
/// reformat what they wrote, and this is the one file in the project nobody
/// else reads.
#[tauri::command]
pub fn project_local_write(
    state: State<'_, AppState>,
    name: String,
    text: String,
) -> Result<manifest::LocalOverride> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    manifest::write_local(&dir, &name, &text)
}

#[tauri::command]
pub fn project_manifest_write(
    state: State<'_, AppState>,
    name: String,
    manifest: serde_json::Value,
) -> Result<Manifest> {
    let root = state.root()?;
    let spec = manifest::parse_spec(&manifest, &name)?;

    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    let _busy = state.inflight.acquire(format!("project:{name}"))?;

    manifest::write(&dir.join("stackvo.json"), &spec)?;
    Ok(spec)
}

#[tauri::command]
pub fn project_validate(name: String, spec: serde_json::Value) -> Result<serde_json::Value> {
    // The same rule as `parse_spec`: layout is judged on the bytes that would
    // be written, not on a pretty-printed `Value` whose keys `serde_json` has
    // sorted. Otherwise the New Project sheet reports W-01 against every PHP
    // spec that carries extensions — and its Create button stays disabled for
    // a project that `project_create` would have accepted.
    let m = manifest::normalize_spec(&spec, &name);

    // Also pre-flight the extension list, so a bad name is caught here rather
    // than minutes into a Docker build.
    let mut errors = m.errors.clone();
    if let Some(php) = &m.php {
        if let Err(e) = crate::generator::resolve(&php.version, &php.extensions, true) {
            errors.push(manifest::Finding {
                code: "UNSUPPORTED".into(),
                path: "php.extensions".into(),
                message: e.message,
            });
        }
    }

    Ok(serde_json::json!({
        "valid": errors.is_empty(),
        "errors": errors,
        "warnings": m.warnings,
    }))
}

#[tauri::command]
pub async fn project_create(
    app: AppHandle,
    state: State<'_, AppState>,
    spec: serde_json::Value,
) -> Result<String> {
    let root = state.root()?;
    // Canonicalised before anything is created: the directory, the manifest's
    // `name` and the image reference have to be the same string, and only one
    // of the three is allowed capitals. See `workspace::canonical_name`.
    let name = workspace::canonical_name(
        spec.get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| Error::new(Code::InvalidInput, "`name` is required"))?,
    );

    let mut spec = spec;
    spec["name"] = serde_json::json!(name);

    let m = manifest::parse_spec(&spec, &name)?;
    let dir = workspace::project_dir(&root, &name)?;
    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    if dir.exists() {
        return Err(Error::new(
            Code::AlreadyExists,
            format!("project \"{name}\" already exists"),
        ));
    }

    let operation_id = events::next_operation_id("create");
    app_events::emit(&app, "project:creating", SubjectEvent::project(&name));

    let outcome = async {
        std::fs::create_dir_all(&dir)
            .map_err(|e| Error::io("creating the project directory", e))?;
        manifest::write(&dir.join("stackvo.json"), &m)?;

        // A document root with a placeholder page, so the project serves
        // something the moment it is built.
        if m.runtime == "php" {
            let doc_root = dir.join(m.document_root.as_deref().unwrap_or("public"));
            std::fs::create_dir_all(&doc_root)
                .map_err(|e| Error::io("creating the document root", e))?;
            let index = doc_root.join("index.php");
            if !index.exists() {
                std::fs::write(
                    &index,
                    format!("<?php\nphpinfo();\n// {name} — replace this with your application.\n"),
                )
                .map_err(|e| Error::io("writing index.php", e))?;
            }
        }

        generate(&app, &root, &operation_id, "projects").await
    }
    .await;

    match &outcome {
        Ok(()) => app_events::emit(&app, "project:created", SubjectEvent::project(&name)),
        Err(e) => {
            // Roll back the directory we made, so a failed create does not
            // leave a half-project that the list then reports as broken.
            let _ = std::fs::remove_dir_all(&dir);
            app_events::emit(
                &app,
                "project:error",
                SubjectEvent::project(&name).error(e.message.clone()),
            );
        }
    }

    // Resolvable, then trusted. Everything else creation needs is generated
    // in-process; these two were the steps left to the README and to a trip
    // through Settings.
    if outcome.is_ok() {
        sync_project_host(&app, &m).await;
        sync_certificate(&app, &state, &root).await;
    }

    outcome.map(|_| operation_id)
}

// ------------------------------------------------------- adopting a folder

/// Directories under `projects/` that StackVo is not managing yet.
#[tauri::command]
pub fn project_adoptable(state: State<'_, AppState>) -> Result<Vec<detect::Adoptable>> {
    let root = state.root()?;
    Ok(detect::adoptable(&root))
}

/// Bring an existing directory under management.
///
/// The counterpart of `project_create`, which requires the directory to be
/// absent. Nothing here writes application files: the code is already there,
/// and the only thing missing is the manifest that makes StackVo see it.
/// What adoption asks the user for, because detection cannot answer it.
///
/// Each field replaces one value in the detected spec; an absent field leaves
/// detection's answer alone. Not a partial `ProjectSpec`: a spec passed whole
/// *replaces* detection, which is the right thing for an importer and the
/// wrong thing for a form that only means to change the PHP version.
///
/// Why these four. The domain is a choice — detection can say "this is
/// Laravel, its document root is public", never that the user wanted
/// `shop.loc`. The other three are the scaffolding gap: a `composer.json`
/// states the PHP version the framework *needs* (`"php": "^8.3"`), read as an
/// answer it pins a brand-new Laravel to the floor of its own range; nothing
/// in a checkout names a web server; and detection has no opinion at all about
/// extensions, so an adopted project got the generator's seven-entry fallback.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptOverrides {
    pub domain: Option<String>,
    pub php_version: Option<String>,
    pub server: Option<String>,
    pub extensions: Option<Vec<String>>,
}

#[tauri::command]
pub async fn project_adopt(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    spec: Option<serde_json::Value>,
    overrides: Option<AdoptOverrides>,
) -> Result<String> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;

    if !dir.is_dir() {
        return Err(Error::not_found(format!("directory {name}")));
    }

    let manifest_path = dir.join("stackvo.json");
    if manifest_path.exists() {
        // Adopting something already managed would overwrite settings the user
        // chose, which is a different operation with a different confirmation.
        return Err(Error::new(
            Code::AlreadyExists,
            format!("\"{name}\" already has a stackvo.json"),
        )
        .with_hint(crate::hints::EDIT_FROM_MANIFEST_TAB));
    }

    // Detection fills the form; it does not bypass validation. An adopted
    // project has to satisfy exactly the contract a created one does.
    //
    // The PHP floor is kept from detection even when a spec was handed in:
    // it is what the code on disk asks for, and the override below is not
    // allowed under it whichever way the spec arrived.
    let detected = detect::detect(&dir);
    let php_floor = detected.php_version.clone();
    let mut spec = match spec {
        Some(spec) => spec,
        None => detect::detected_spec(
            &name,
            &detected,
            &Env::load(&root)?,
            &crate::certs::suffix(&root),
        ),
    };

    // Overrides on top of detection, not a replacement for it: everything the
    // installed code can answer for itself still comes from the code.
    let overrides = overrides.unwrap_or_default();
    if let Some(domain) = overrides.domain.filter(|d| !d.trim().is_empty()) {
        spec["domain"] = serde_json::json!(domain.trim());
    }
    // Only onto a PHP project. A Node template carrying a stale PHP version
    // from a form the user never saw would be a second runtime block (W-02).
    if spec.get("php").is_some() {
        if let Some(server) = overrides.server.filter(|s| !s.trim().is_empty()) {
            spec["server"] = serde_json::json!(server.trim());
        }
        if let Some(version) = overrides.php_version.filter(|v| !v.trim().is_empty()) {
            // The form chose a version before the installer ran, and what the
            // installer wrote is the newest release of the framework — which
            // says in its `composer.json` the PHP it needs. A choice below
            // that floor is raised to it rather than refused: refusing would
            // throw away a finished install over a field the user could not
            // have known the answer to, and a Laravel on PHP 8.1 that
            // builds and then fatals on first request is worse than either.
            // Above the floor the choice stands.
            let chosen = version.trim();
            let version = match php_floor.as_deref() {
                Some(floor) if detect::version_lt(chosen, floor) => {
                    tracing::info!(
                        project = %name,
                        chosen,
                        floor,
                        "the PHP version chosen is below what the installed code requires; using the floor"
                    );
                    floor
                }
                _ => chosen,
            };
            spec["php"]["version"] = serde_json::json!(version);
        }
        if let Some(extensions) = overrides.extensions {
            spec["php"]["extensions"] = serde_json::json!(extensions);
        }
    }
    let m = manifest::parse_spec(&spec, &name)?;

    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    let operation_id = events::next_operation_id("adopt");
    app_events::emit(&app, "project:creating", SubjectEvent::project(&name));

    let outcome = async {
        manifest::write(&manifest_path, &m)?;
        generate(&app, &root, &operation_id, "projects").await
    }
    .await;

    match &outcome {
        Ok(()) => app_events::emit(&app, "project:created", SubjectEvent::project(&name)),
        Err(e) => {
            // Remove only the manifest we just wrote. Unlike project_create
            // there is no directory of ours to roll back — the code was the
            // user's before this ran and stays theirs if it fails.
            let _ = std::fs::remove_file(&manifest_path);
            app_events::emit(
                &app,
                "project:error",
                SubjectEvent::project(&name).error(e.message.clone()),
            );
        }
    }

    // An adopted project is reached by name exactly like a created one.
    if outcome.is_ok() {
        sync_project_host(&app, &m).await;
        sync_certificate(&app, &state, &root).await;
    }

    outcome.map(|_| operation_id)
}

/// Adopt every folder named, in one pass.
///
/// ## Why this is a command and not a loop in the UI
///
/// The parked folder is already there: `projects_root` **is** the directory
/// Herd calls a park, `detect::adoptable` already lists every child of it and
/// says what each one is. What was missing is the verb — the list offered one
/// button per row, and a machine with eleven unmanaged checkouts needed eleven
/// clicks. A `for` loop over `project_adopt` in JavaScript would have produced
/// the same eleven clicks with one press, and three things wrong with it:
///
/// * **eleven generates.** `generate` rewrites the *whole* `projects` scope
///   under one global lock, so n adoptions cost n full passes over n projects,
///   serialised. Here the manifests are written first and the generator runs
///   once;
/// * **eleven password prompts.** `sync_project_host` raises the system
///   authentication dialog when a name is missing from the hosts file. Its own
///   comment argues that three subdomains must not ask three times; eleven
///   projects asking eleven times is that same argument one level up, which is
///   why the hosts write moved into [`sync_hosts_for`] and happens once;
/// * **no answer at the end.** A loop that stops on the first error leaves the
///   user with "some of them worked". Every folder gets an outcome here,
///   including the ones deliberately passed over.
///
/// ## Skipped is not failed
///
/// Two conditions are ordinary rather than wrong, and a batch has to say so
/// without colouring the result red:
///
/// * a folder that already carries a `stackvo.json`. "Adopt everything here"
///   over a directory where half the projects are already managed is the
///   normal case, and the list the user pressed the button on can be a minute
///   old;
/// * a folder with nothing in it but dotfiles. The single adoption is a folder
///   somebody picked out by name; this one is everything under the park, and
///   an empty directory in it is not a choice anybody made.
///
/// Everything else — an unsafe name, a spec that does not validate, a manifest
/// that cannot be written — fails that folder and only that folder.
///
/// ## All or nothing at the last step
///
/// If the generator fails, every manifest this call wrote is removed and the
/// call returns the error. Not because the manifests are wrong, but because
/// the state it would otherwise leave — n projects listed and none of them
/// generated — is exactly the state `project_register` had to be invented to
/// repair, and a user who pressed one button should not have to know that.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptOutcome {
    pub name: String,
    /// `adopted`, `skipped` or `failed`.
    pub outcome: &'static str,
    /// Which of the closed set of reasons, when there is one: `already_managed`,
    /// `empty`, or `error`.
    ///
    /// Beside `reason` rather than instead of it. The two skips are conditions
    /// this code decides and the UI has to render in the reader's own language,
    /// so they need something stable to switch on; a failure's reason is an
    /// error message from somewhere else and there is nothing to switch on.
    /// Matching the English prose in JavaScript would have made a sentence
    /// somebody could improve into a wire format nobody could see was one.
    pub code: Option<&'static str>,
    /// Why, whenever it is not `adopted`. Absent otherwise.
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptBatch {
    /// The single generate this batch ran, or absent when it had nothing to
    /// generate — an operation id nobody can look anything up by is noise.
    pub operation_id: Option<String>,
    pub adopted: usize,
    pub results: Vec<AdoptOutcome>,
}

impl AdoptOutcome {
    fn adopted(name: String) -> Self {
        Self {
            name,
            outcome: "adopted",
            code: None,
            reason: None,
        }
    }

    fn skipped(name: String, code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            name,
            outcome: "skipped",
            code: Some(code),
            reason: Some(reason.into()),
        }
    }

    fn failed(name: String, reason: impl Into<String>) -> Self {
        Self {
            name,
            outcome: "failed",
            code: Some("error"),
            reason: Some(reason.into()),
        }
    }
}

#[tauri::command]
pub async fn project_adopt_many(
    app: AppHandle,
    state: State<'_, AppState>,
    names: Vec<String>,
) -> Result<AdoptBatch> {
    let root = state.root()?;

    // Deduplicated before anything else. The same name twice would take the
    // same in-flight guard twice and the batch would report itself as busy —
    // a conflict with nobody but itself, which reads as a bug in the app.
    let mut seen = std::collections::BTreeSet::new();
    let names: Vec<String> = names
        .into_iter()
        .filter(|n| seen.insert(n.clone()))
        .collect();

    if names.is_empty() {
        return Err(Error::new(
            Code::InvalidInput,
            "no folders were named to adopt",
        ));
    }

    // Loaded once for the batch rather than once per folder: adopting twenty
    // directories is one operation and the settings cannot change during it.
    let env = Env::load(&root)?;
    let suffix = crate::certs::suffix(&root);

    // Detection walks every folder's tree and the manifests are written to
    // disk, so the per-folder work runs off the async workers.
    let inflight = state.inflight.clone();
    let emitter = app.clone();
    let blocking_root = root.clone();
    // The guards are held for the whole batch, so a single adoption of one of
    // these folders cannot start halfway through and write the manifest twice.
    let (results, written, _guards) = tauri::async_runtime::spawn_blocking(move || {
        let (app, root) = (emitter, blocking_root);
        let mut results: Vec<AdoptOutcome> = Vec::with_capacity(names.len());
        let mut written: Vec<(String, std::path::PathBuf, Manifest)> = Vec::new();
        let mut guards: Vec<crate::inflight::Guard> = Vec::new();

        for name in names {
            let dir = match workspace::project_dir(&root, &name) {
                Ok(dir) => dir,
                Err(e) => {
                    results.push(AdoptOutcome::failed(name, e.message));
                    continue;
                }
            };

            if !dir.is_dir() {
                results.push(AdoptOutcome::failed(name, "not a directory"));
                continue;
            }
            if dir.join("stackvo.json").is_file() {
                results.push(AdoptOutcome::skipped(
                    name,
                    "already_managed",
                    "already managed",
                ));
                continue;
            }
            if !detect::has_files(&dir) {
                results.push(AdoptOutcome::skipped(name, "empty", "nothing in it"));
                continue;
            }

            let guard = match inflight.acquire(format!("project:{name}")) {
                Ok(guard) => guard,
                Err(e) => {
                    results.push(AdoptOutcome::failed(name, e.message));
                    continue;
                }
            };

            let spec = detect::detected_spec(&name, &detect::detect(&dir), &env, &suffix);
            let m = match manifest::parse_spec(&spec, &name) {
                Ok(m) => m,
                Err(e) => {
                    results.push(AdoptOutcome::failed(name, e.message));
                    continue;
                }
            };

            let manifest_path = dir.join("stackvo.json");
            if let Err(e) = manifest::write(&manifest_path, &m) {
                results.push(AdoptOutcome::failed(name, e.message));
                continue;
            }

            guards.push(guard);
            app_events::emit(&app, "project:creating", SubjectEvent::project(&name));
            results.push(AdoptOutcome::adopted(name.clone()));
            written.push((name, manifest_path, m));
        }
        (results, written, guards)
    })
    .await
    .map_err(|e| Error::new(Code::IoError, format!("the adoption did not finish: {e}")))?;

    if written.is_empty() {
        return Ok(AdoptBatch {
            operation_id: None,
            adopted: 0,
            results,
        });
    }

    let operation_id = events::next_operation_id("adopt");
    if let Err(e) = generate(&app, &root, &operation_id, "projects").await {
        // Only the manifests this call wrote. Nothing else here is ours: the
        // code in those directories was the user's before this ran.
        for (name, path, _) in &written {
            let _ = std::fs::remove_file(path);
            app_events::emit(
                &app,
                "project:error",
                SubjectEvent::project(name).error(e.message.clone()),
            );
        }
        return Err(e);
    }

    for (name, _, _) in &written {
        app_events::emit(&app, "project:created", SubjectEvent::project(name));
    }

    // One hosts write and one certificate pass for the whole batch, for the
    // reason each of their own comments gives about doing it per name.
    let wanted: Vec<String> = written
        .iter()
        .flat_map(|(_, _, m)| wanted_hosts(m))
        .collect();
    sync_hosts_for(&app, wanted).await;
    sync_certificate(&app, &state, &root).await;

    Ok(AdoptBatch {
        operation_id: Some(operation_id),
        adopted: written.len(),
        results,
    })
}

/// Bring a project that already carries its own `stackvo.json` online.
///
/// The case `project_adopt` deliberately refuses, and refuses correctly: a
/// directory that already has a manifest must not have one written over it.
/// But refusing is only half an answer, because the *rest* of adoption — the
/// compose files, the hosts entry, the certificate — has not happened either,
/// and nothing else does it. The manifest watcher only reports a change; it
/// regenerates nothing on purpose.
///
/// This is the other half. It is the intended path for a repository that ships
/// its manifest, which is the arrangement the file was designed for — it is
/// commit-friendly precisely so a teammate's clone arrives configured. Before
/// this existed, cloning such a repository ended in "already has a
/// stackvo.json" and a project that was never generated.
///
/// Writes nothing to the manifest. The repository's settings are the team's
/// answer and win over anything the form was pre-filled with; the Manifest tab
/// is where they are changed.
#[tauri::command]
pub async fn project_register(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<String> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;

    let manifest_path = dir.join("stackvo.json");
    if !manifest_path.is_file() {
        return Err(
            Error::new(Code::NotFound, format!("{name} has no stackvo.json"))
                .with_hint(crate::hints::ADOPT_INSTEAD),
        );
    }

    // Read and validate before anything is generated from it. A manifest that
    // came off a remote is not one this app wrote, and the schema check is the
    // same one every other path runs.
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| Error::io(format!("reading {}", manifest_path.display()), e))?;
    let spec: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
        Error::new(
            Code::InvalidManifest,
            format!("{name}/stackvo.json is not valid JSON: {e}"),
        )
        .with_hint(crate::hints::FIX_OR_ADOPT)
    })?;
    // A manifest that came off a remote is far likelier to fail the schema than
    // one this app wrote, and the generic rejection says nothing a user can act
    // on. The findings ride along in `details` either way; this adds where to
    // go — the doctor already lists every unbuildable extension with the button
    // that removes it, and an extension is the common failure by a distance.
    let m = manifest::parse_spec(&spec, &name)
        .map_err(|e| e.with_hint(crate::hints::RUN_DOCTOR_THEN_RETRY))?;

    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    let operation_id = events::next_operation_id("register");
    app_events::emit(&app, "project:creating", SubjectEvent::project(&name));

    let outcome = generate(&app, &root, &operation_id, "projects").await;

    match &outcome {
        Ok(()) => app_events::emit(&app, "project:created", SubjectEvent::project(&name)),
        Err(e) => app_events::emit(
            &app,
            "project:error",
            SubjectEvent::project(&name).error(e.message.clone()),
        ),
    }
    // Nothing to roll back: the manifest was the repository's before this ran
    // and is untouched either way.

    if outcome.is_ok() {
        sync_project_host(&app, &m).await;
        sync_certificate(&app, &state, &root).await;
    }

    outcome.map(|_| operation_id)
}

/// Delete a project, and everything the app made because of it.
///
/// `remove_files` defaults to FALSE and must be opted into explicitly. The web
/// UI's deleteProject() removed the directory outright — a desktop app deleting
/// someone's source code needs a deliberate second step, not a default.
///
/// That flag guards **the user's code and nothing else**. Everything else here
/// exists only because the project did, and a deleted project used to leave all
/// of it behind: a stopped `stackvo-<name>` container, a two-gigabyte
/// `stackvo-<name>` image, its rendered Dockerfile under `generated/projects/`,
/// its log directory, its `/etc/hosts` line and its name on the certificate.
/// None of that is recoverable value — it is the debris of something that no
/// longer exists, and the user has to find it in `docker images` to know it is
/// there.
///
/// Docker-side cleanup is best effort by design: the engine being down is a
/// perfectly good moment to stop managing a project, and refusing to delete
/// until Docker comes back would make a stopped daemon into a lock. What fails
/// is logged and named, never silent.
#[tauri::command]
pub async fn project_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    remove_files: Option<bool>,
) -> Result<String> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    let _busy = state.inflight.acquire(format!("project:{name}"))?;

    // Read before anything is removed: every name this project answers on is in
    // the manifest, and the hosts lines and the certificate are keyed by them.
    // Absent or unreadable, those two steps are simply skipped — a project
    // whose manifest is already gone has no names to clean up after.
    let manifest = manifest::read(&dir.join("stackvo.json"), &name).ok();

    let operation_id = events::next_operation_id("delete");
    app_events::emit(&app, "project:deleting", SubjectEvent::project(&name));

    let outcome = async {
        remove_project_containers(&name).await;

        match engine::remove_project_images(&name).await {
            Ok(removed) if !removed.is_empty() => {
                tracing::info!(project = %name, images = ?removed, "project images removed")
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(project = %name, error = %e.message, "project images not removed")
            }
        }

        // The build cache the image was holding, now that the image is gone.
        //
        // Dangling, not all. Docker offers no per-project handle on the build
        // cache — the filters are `until`, `id`, `parent`, `type` — so the way
        // to reclaim one project's cache is to delete its image and then
        // collect what nothing references any more, which is what this does.
        //
        // The rest is not this project's to take. Every StackVo project image
        // starts from the same PHP base and runs the same extension installs,
        // so most of those layers are one cache shared by every project on the
        // machine; `BuildCache::All` here would charge the projects the user
        // kept for the one they deleted. That level exists, deliberately, in
        // the prune panel where its cost can be stated before it is paid.
        match engine::prune(false, false, engine::BuildCache::Dangling).await {
            Ok(report) if report.space_reclaimed > 0 => tracing::info!(
                project = %name,
                records = report.caches_deleted,
                bytes = report.space_reclaimed,
                "orphaned build cache reclaimed"
            ),
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(project = %name, error = %e.message, "build cache not pruned")
            }
        }

        // Recorded before the tree goes, not after: if `remove_dir_all` dies
        // half way there is no "after", and a partially deleted project is
        // exactly the state somebody comes back asking about.
        crate::audit::record_with(
            "project_delete",
            &name,
            crate::audit::Outcome::Ok,
            Some(if remove_files.unwrap_or(false) {
                "source removed".into()
            } else {
                "manifest only, source kept".to_string()
            }),
        );

        if remove_files.unwrap_or(false) {
            remove_project_dir(&dir)
                .await
                .map_err(|e| Error::io("removing the project directory", e))?;
        } else {
            // Keep the source; drop only the manifest, which is what makes
            // StackVo consider it a project at all.
            let manifest_path = dir.join("stackvo.json");
            if manifest_path.exists() {
                std::fs::remove_file(&manifest_path)
                    .map_err(|e| Error::io("removing stackvo.json", e))?;
            }
        }

        // A worktree reached through the ordinary Delete button.
        //
        // `worktree_remove` is the path that offers the branch and the database
        // as separate decisions; this one is the general Delete, and it must not
        // silently do either. What it does have to do is stop claiming the
        // project is still a worktree — a record left behind keeps offering to
        // drop a database for a directory that is gone, and git keeps a
        // registration that locks the branch to a path nothing is at.
        //
        // The database is deliberately left alone and said so in the log: this
        // command's whole contract is that `remove_files` is the only thing that
        // destroys anything the user made, and a branch's data is exactly that.
        if let Some(record) = crate::worktree::forget(&root, &name) {
            tracing::info!(
                worktree = %name, branch = %record.branch,
                database = ?record.database.as_ref().map(|d| &d.name),
                "a worktree was deleted through the project path; its branch and \
                 any database it was given were left in place"
            );

            // The account this app made for it goes, on the same terms as the
            // generated output below: the database is the user's data and is
            // left alone, and the login is app-owned state that now reaches a
            // project that does not exist. Leaving it would also leave its
            // password in a file for nothing.
            if let Some(login) = crate::worktree::forget_login(&root, &name) {
                if let Err(e) = crate::db::drop_scoped_user(&root, &login.instance, &login.user).await
                {
                    tracing::warn!(
                        user = %login.user, error = %e.message,
                        "the worktree's own account could not be dropped and is still there"
                    );
                }
            }
        }

        // App-owned output, removed either way. `remove_files` is about the
        // user's code; a rendered Dockerfile and a container log directory for
        // a project that no longer exists are neither code nor the user's.
        for output in [
            root.join("generated/projects").join(&name),
            root.join("logs/projects").join(&name),
        ] {
            if output.is_dir() {
                if let Err(e) = remove_project_dir(&output).await {
                    tracing::warn!(path = %output.display(), error = %e, "generated output not removed");
                }
            }
        }

        generate(&app, &root, &operation_id, "projects").await
    }
    .await;

    match &outcome {
        Ok(()) => app_events::emit(&app, "project:deleted", SubjectEvent::project(&name)),
        Err(e) => app_events::emit(
            &app,
            "project:error",
            SubjectEvent::project(&name).error(e.message.clone()),
        ),
    }

    // The two the rest of the machine shares. Both run on success only: a
    // failed delete leaves the project in place, and taking its name out of
    // the hosts file would make the project it did not delete unreachable.
    if outcome.is_ok() {
        if let Some(manifest) = &manifest {
            drop_project_host(&app, manifest).await;
        }
        sync_certificate(&app, &state, &root).await;
    }

    outcome.map(|_| operation_id)
}

// ---------------------------------------------------------------- bulk + compose

#[tauri::command]
pub async fn containers_start_all(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<String>> {
    let _busy = state.inflight.acquire("stack")?;
    bulk(&app, events::START).await
}

#[tauri::command]
pub async fn containers_stop_all(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<String>> {
    let _busy = state.inflight.acquire("stack")?;
    bulk(&app, events::STOP).await
}

/// Rebuild every project's image, one after another.
///
/// ## Why it is not one `docker compose build`
///
/// A bare `docker compose build` is one process, and one broken Dockerfile ends
/// it — leaving the projects behind it in the list unbuilt, with nothing on
/// screen saying which those were. That is the failure `generator::render` had
/// already answered for a broken manifest: **report the one that fell and carry
/// on with the rest**, because nine working projects should not be lost to
/// report the tenth.
///
/// So the builds are sequential, each one a `docker compose build <name>` that
/// can fail on its own, and the answer names every project that did. Compose
/// caches layers between them, so the second run of an unchanged project is a
/// few seconds rather than a build.
///
/// ## One operation, and one generate
///
/// The whole sweep is a single operation in the console rather than one per
/// project: it is one press and one thing to watch. The tree is regenerated
/// **once** at the start rather than per project — `generate` writes every
/// project's Dockerfile in one pass, so doing it per project would be the same
/// work N times.
///
/// ## `noCache` is not the default, and that is the decision
///
/// "Rebuild" and "pull every layer again from scratch" are different jobs, and
/// the second one takes minutes per project. The flag exists for the case
/// somebody actually means it — a base image that moved under a tag — and is
/// off otherwise.
///
/// Takes the `stack` lock, the same subject start-all, stop-all and restart-all
/// hold: rebuilding while the stack is being restarted is two commands writing
/// the same containers.
#[tauri::command]
pub async fn projects_build_all(
    app: AppHandle,
    state: State<'_, AppState>,
    no_cache: Option<bool>,
) -> Result<serde_json::Value> {
    let (root, _busy) = state.stack_op()?;
    let operation_id = events::next_operation_id("build");

    // Read off disk rather than through `list_projects`, which asks the engine.
    // What is being rebuilt is what has a manifest, and a stopped daemon is a
    // reason this button exists rather than a reason it cannot answer.
    let dir = workspace::require_projects_root(&root)?;
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && path.join("stackvo.json").is_file())
        .filter_map(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.starts_with('.'))
                .map(str::to_string)
        })
        .collect();
    names.sort();

    app_events::emit(
        &app,
        "build:start",
        serde_json::json!({ "operationId": operation_id, "project": "*" }),
    );

    let outcome = async {
        // Once, for all of them.
        generate(&app, &root, &operation_id, "projects").await?;

        let mut built = Vec::new();
        let mut failed = Vec::new();

        for name in &names {
            let mut args = runner::compose_base_args(&root);
            args.push("build".into());
            if no_cache.unwrap_or(false) {
                args.push("--no-cache".into());
            }
            args.push(name.clone());

            // The error is kept rather than propagated: propagating would make
            // the first broken project the end of the sweep, which is the
            // behaviour this command exists to avoid.
            match runner::run_operation(
                &app_events::sink(&app),
                runner::Operation::docker(
                    &operation_id,
                    name,
                    ("build:progress", "build:progress"),
                    &args,
                    &root,
                ),
            )
            .await
            {
                Ok(()) => built.push(name.clone()),
                Err(_) => failed.push(name.clone()),
            }
        }

        Ok::<_, Error>(serde_json::json!({
            "operationId": operation_id,
            "built": built,
            // Named, never counted. "Two failed" sends somebody to look at
            // twenty projects; naming them sends them to two.
            "failed": failed,
        }))
    }
    .await;

    app_events::emit(
        &app,
        "build:built",
        serde_json::json!({
            "operationId": operation_id,
            "project": "*",
            "ok": outcome.is_ok(),
        }),
    );

    outcome
}

#[tauri::command]
pub async fn containers_restart_all(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<String>> {
    let _busy = state.inflight.acquire("stack")?;
    bulk(&app, events::RESTART).await
}

// ---------------------------------------------------------------- scaffold

/// Fill a new project directory by running the framework's own installer in
/// a throwaway container, then leave the rest to `project_adopt` — the same
/// detection whether the code arrived by `git clone` or by this command.
///
/// An operation: `composer create-project` downloads a framework, which is
/// minutes on a slow line and belongs in the operation console.
#[tauri::command]
pub async fn project_scaffold(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    template: String,
) -> Result<String> {
    let template = crate::scaffold::Template::parse(&template).ok_or_else(|| {
        Error::new(
            Code::InvalidInput,
            format!("{template} is not a scaffold template"),
        )
    })?;

    // Same canonicalisation as `project_create`, and for the same reason: the
    // adoption that follows scaffolding keys off the directory this makes.
    let name = workspace::canonical_name(&name);

    let (root, _busy) = state.project_op(&name)?;
    let dir = workspace::project_dir(&root, &name)?;

    // The installer refuses a non-empty target anyway, but with a worse
    // message and after a pull.
    if dir.exists()
        && dir
            .read_dir()
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
    {
        return Err(Error::new(
            Code::AlreadyExists,
            format!("projects/{name} already exists and is not empty"),
        )
        .with_hint(crate::hints::ADOPT_EXISTING_CODE));
    }
    std::fs::create_dir_all(&dir).map_err(|e| Error::io("creating the project directory", e))?;

    let user = crate::scaffold::current_user().await;
    let operation_id = events::next_operation_id("scaffold");
    let sink = app_events::sink(&app);

    // A template runs an installer, is written directly, or both in that
    // order. The written ones — Gin, Echo, Flask, FastAPI, Sinatra, Rocket —
    // have no scaffolder in their ecosystem, and pulling an image to write
    // thirty lines would be a download for nothing. Their dependencies are
    // installed by the project's own Dockerfile, for the container's platform
    // — except the two Go ones, whose `go mod tidy` runs here so the newest
    // release of each framework is resolved and pinned into `go.mod` on the
    // host, the way `composer create-project` leaves a `composer.lock`.
    let written = crate::scaffold::write_files(template, &dir);
    if let Ok(files) = &written {
        for file in files {
            crate::progress::emit(
                &sink,
                "scaffold:progress",
                events::ProgressEvent {
                    operation_id: operation_id.clone(),
                    subject: name.clone(),
                    line: format!("wrote {file}"),
                },
            );
        }
    }
    let run = crate::scaffold::run_args(template, &dir.display().to_string(), user.as_deref());
    let outcome = match (written, run) {
        (Ok(_), Some(args)) => {
            runner::run_operation(
                &sink,
                runner::Operation::docker(
                    &operation_id,
                    &name,
                    ("scaffold:progress", "scaffold:done"),
                    &args,
                    &root,
                ),
            )
            .await
        }
        // Nothing to run, or nothing left to run for: the write was the
        // whole operation, or the write failed and the run would only have
        // tidied files that are not there.
        (written, _) => {
            crate::progress::emit(
                &sink,
                "scaffold:done",
                events::FinishedEvent {
                    operation_id: operation_id.clone(),
                    subject: name.clone(),
                    success: written.is_ok(),
                    duration_ms: 0,
                    error: written.as_ref().err().map(|e| e.message.clone()),
                    log_path: None,
                },
            );
            written.map(|_| ())
        }
    };

    if outcome.is_err() {
        // A failed install that wrote nothing should not leave a husk that
        // blocks the retry; a partial write is kept for inspection.
        let _ = std::fs::remove_dir(&dir);
    }
    outcome?;
    Ok(operation_id)
}

/// Is `git` on this machine? The clone option is hidden without it.
///
/// A query rather than something the front end infers, because "is a program
/// installed" is not a question a webview can answer, and because the answer
/// has to survive an app launched from the Dock — see [`crate::git::available`].
#[tauri::command(async)]
pub fn git_available() -> bool {
    crate::git::available()
}

/// Clone a repository into the project tree with the user's own git.
///
/// **This app does not do authentication.** No keys, no agent, no
/// `known_hosts`, no tokens, no host trust — `git` and `ssh` read the config
/// the user already has, and everything that makes their clone work in a
/// terminal is what makes it work here. The two environment variables in
/// [`crate::git::CLONE_ENV`] configure nothing except that the subprocess must
/// fail rather than wait for an answer, because there is no terminal to answer
/// in.
///
/// Ends where `project_scaffold` ends: with code on disk and no manifest. The
/// front end follows with `project_adopt`, so detection, the manifest, the
/// hosts entry and the certificate all come from the one path they already
/// came from — a clone must not become a second way to create a project.
#[tauri::command]
pub async fn project_clone(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    name: Option<String>,
) -> Result<serde_json::Value> {
    if !crate::git::available() {
        return Err(Error::new(Code::NotFound, "git is not installed.")
            .with_hint(crate::hints::INSTALL_GIT_OR_ADOPT));
    }

    let repo = crate::git::parse(&url)?;
    // An explicit name wins; otherwise the one git itself would use. Both go
    // through the same canonicalisation as every other creation path.
    let name = match name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(given) => workspace::canonical_name(given),
        None => repo.name.clone(),
    };

    let (root, _busy) = state.project_op(&name)?;
    // The path-safety gate, as everywhere else: a name is never joined directly.
    let dir = workspace::project_dir(&root, &name)?;

    if dir.exists() {
        return Err(Error::new(
            Code::AlreadyExists,
            format!("projects/{name} already exists"),
        )
        .with_hint(crate::hints::CHOOSE_ANOTHER_NAME));
    }

    // The parent has to exist; the target must not — git creates it, and
    // creating it here would mean git cloning into a directory we made, which
    // it accepts only while empty and which we would then have to clean up.
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io("creating the projects directory", e))?;
    }

    let operation_id = events::next_operation_id("clone");
    let args = crate::git::clone_args(&repo, &dir);

    let outcome = runner::run_operation(
        &app_events::sink(&app),
        runner::Operation {
            operation_id: &operation_id,
            subject: &name,
            // The scaffold events, deliberately: this is the same step of the
            // same flow — put code in a directory — and the console already
            // subscribes to them.
            progress_event: "scaffold:progress",
            finished_event: "scaffold:done",
            program: "git",
            args: &args,
            cwd: &root,
            env: &crate::git::CLONE_ENV,
        },
    )
    .await;

    if outcome.is_err() {
        // Git removes the directory it created when a clone fails, so this is
        // only for the case where it left something behind. `remove_dir` and
        // not `remove_dir_all`: whatever is in there came off a remote nobody
        // has inspected yet, and a recursive delete on a path built from a
        // user-supplied URL is not a line worth writing.
        let _ = std::fs::remove_dir(&dir);
    }
    outcome?;

    // Which of the two follow-ups the caller owes.
    //
    // A repository may or may not carry its own `stackvo.json`, and the two
    // cases need opposite things: without one, adoption detects and writes;
    // with one, the settings are already the team's answer and only need
    // bringing online. Cloning used to end in "already has a stackvo.json" for
    // the second case — the one the file was designed for.
    let has_manifest = workspace::project_dir(&root, &name)
        .map(|d| d.join("stackvo.json").is_file())
        .unwrap_or(false);

    Ok(serde_json::json!({
        "operationId": operation_id,
        "name": name,
        "hasManifest": has_manifest,
    }))
}

/// Does this machine match what the repository says this project needs?
///
/// ## The half of onboarding nobody built
///
/// Every tool in this category does the setting-up half — DDEV has its config
/// and hooks, this app has presets. None of them does the **checking** half,
/// which is the question somebody actually has an hour after cloning: not "how
/// do I set this up" but *"I did set it up; why does it still not work?"*
///
/// Nothing new is measured. Every fact compared here is one `projects_list`
/// and the instance table already produce — see [`crate::verify`], which is a
/// pure function over them for exactly that reason.
#[tauri::command]
pub async fn project_verify(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::verify::Report> {
    let root = state.root()?;
    crate::verify::verify_project(&root, &name).await
}

/// Write down what this project is actually running against.
///
/// ## Why this is a button and not something the app does for you
///
/// [`crate::lock`] carries the reasoning at length; the short form is that a
/// lock the app refreshed on its own would record whatever the machine drifted
/// to, would therefore always agree with the machine, and could never disagree
/// with it. A check that cannot fail is worse than no check.
///
/// So this runs when somebody asks, and `project_verify` above only ever
/// **reports** what it finds against the file. Nothing here installs, switches
/// on, or changes a version.
///
/// Not audited, and that is a judgement rather than an oversight: this writes
/// one file, inside the project directory the caller named, that the caller
/// asked for and can delete. The trail in [`crate::audit`] is for the acts
/// nobody can undo by looking at a directory — the keystore, `/etc/hosts`,
/// certificate trust, git's index.
#[tauri::command]
pub async fn project_lock(state: State<'_, AppState>, name: String) -> Result<serde_json::Value> {
    let root = state.root()?;
    let dir = workspace::require_projects_root(&root)?.join(&name);
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    // Refused on a manifest that did not validate. A lock is a claim about what
    // a declaration resolved to, and a declaration nobody could read has not
    // resolved to anything — writing the file anyway would put a fact in the
    // repository derived from a file the app had already refused.
    if !manifest.valid {
        return Err(Error::new(
            Code::InvalidManifest,
            format!("{name}'s stackvo.json does not validate; fix it before locking"),
        ));
    }

    let (lock, skipped) = crate::lock::resolve(
        &manifest.services,
        &crate::instances::Table::load(&root).unwrap_or_default(),
        crate::snapshot::now_rfc3339(),
    );
    let path = crate::lock::write(&dir, &lock)?;

    Ok(serde_json::json!({
        "path": path.display().to_string(),
        "locked": lock.services,
        // What it could not lock, and why. Reported rather than swallowed: a
        // lock file that quietly covers three of a project's five services is
        // one somebody believes covers five.
        "skipped": skipped,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deleting a project removes a populated tree, and says so honestly when
    /// there is nothing to remove rather than retrying its way to a timeout.
    #[tokio::test]
    async fn removing_a_project_directory_clears_a_populated_tree() {
        let dir = std::env::temp_dir().join(format!(
            "stackvo-remove-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let nested = dir.join("vendor").join("laravel");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("composer.json"), "{}").unwrap();
        // The entry that starts the race in the first place.
        std::fs::write(dir.join(".DS_Store"), "").unwrap();

        remove_project_dir(&dir).await.unwrap();
        assert!(!dir.exists());

        // A directory that is not there is not a race, so it fails at once
        // with the reason rather than after three passes.
        let missing = remove_project_dir(&dir).await.unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    }
}
