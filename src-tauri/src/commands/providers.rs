use super::*;

// ------------------------------------------------ importing from a rival

/// What XAMPP and Laragon have on this machine.
///
/// Reads only, and never the tool's own configuration for anything but the
/// hostname it serves a site at. Works with no workspace selected, because the
/// answer is about the machine — but reports which names are taken when there
/// is one, so the list can say so before somebody clicks.
#[tauri::command]
pub fn imports_scan(state: State<'_, AppState>) -> Result<Vec<crate::imports::Install>> {
    let projects = state
        .root()
        .ok()
        .and_then(|root| workspace::projects_root(&root));
    Ok(crate::imports::scan(projects.as_deref()))
}

/// The same, for an installation somewhere this app did not think to look.
#[tauri::command]
pub fn imports_scan_at(
    state: State<'_, AppState>,
    source: String,
    path: String,
) -> Result<Option<crate::imports::Install>> {
    // Every source this module knows, not the two that were written first.
    // MAMP and Valet were scanned at their well-known paths and **refused
    // here**, so somebody whose MAMP is not in /Applications had no way to
    // point at it — the exact case this command exists for.
    let Some(source) = crate::imports::Source::from_id(&source) else {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{source} is not a tool this app can read"),
        ));
    };

    let projects = state
        .root()
        .ok()
        .and_then(|root| workspace::projects_root(&root));
    Ok(crate::imports::scan_at(
        source,
        std::path::Path::new(&path),
        projects.as_deref(),
    ))
}

/// Bring one site into the workspace. Copies by default; moves when asked.
///
/// This is the file half only. The manifest is written by `project_adopt`
/// afterwards, from the front end, with the detected domain filled in — the
/// same path an ordinary adoption takes, so an imported project is validated by
/// the same rules and is not a second class of project.
///
/// Nothing is written into the other installation in either mode. `move` copies
/// first and removes the original only once the copy is complete: the reverse
/// order turns a full disk into a site that exists in neither place.
#[tauri::command]
pub async fn imports_take(
    state: State<'_, AppState>,
    path: String,
    name: String,
    r#move: bool,
) -> Result<String> {
    let root = state.root()?;
    let name = workspace::canonical_name(&name);
    let target = workspace::project_dir(&root, &name)?;

    let source = std::path::PathBuf::from(&path);
    if !source.is_dir() {
        return Err(Error::not_found(path));
    }
    if target.exists() {
        return Err(Error::new(
            Code::AlreadyExists,
            format!("a project directory called `{name}` already exists"),
        )
        .with_hint(crate::hints::CHOOSE_ANOTHER_NAME));
    }
    // The one thing a copy must not do: write a tree into itself. It happens
    // when somebody points the projects directory at their own htdocs, which is
    // a perfectly reasonable thing to have tried.
    if target.starts_with(&source) {
        return Err(Error::new(
            Code::InvalidInput,
            "the projects directory is inside the site being imported".to_string(),
        ));
    }

    let _busy = state.inflight.acquire(format!("project:{name}"))?;

    let from = source.clone();
    let to = target.clone();
    let copied =
        tauri::async_runtime::spawn_blocking(move || crate::imports::copy_tree(&from, &to))
            .await
            .map_err(|e| Error::new(Code::IoError, format!("the copy did not finish: {e}")))?;

    if let Err(e) = copied {
        // A half-copied tree is worse than none: adoption would find it, write
        // a manifest, and produce a project missing files nobody can name.
        let _ = std::fs::remove_dir_all(&target);
        return Err(Error::io(format!("copying {} ", source.display()), e));
    }

    if r#move {
        // Only now. And a failure here is reported rather than rolled back —
        // the copy is complete and correct, and deleting it to honour "move"
        // would destroy the successful half of the operation.
        if let Err(e) = std::fs::remove_dir_all(&source) {
            tracing::warn!(
                path = %source.display(),
                error = %e,
                "the site was copied but the original could not be removed"
            );
        }
    }

    crate::audit::record_with(
        "project_import",
        &name,
        crate::audit::Outcome::Ok,
        Some(format!(
            "{} from {}",
            if r#move { "moved" } else { "copied" },
            source.display()
        )),
    );

    Ok(target.display().to_string())
}

// ------------------------------------------------- fetching and sending data

/// What this project can fetch its data from, and what each would do.
///
/// Both directions of every recipe, planned. A direction a provider does not
/// offer is returned **named** rather than omitted: a card that silently lists
/// one button for one provider and two for another is a card whose reader has
/// to guess whether the recipe is short or the app is broken.
#[tauri::command(async)]
pub fn project_providers(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::provider::Providers> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let raw: serde_json::Value = std::fs::read_to_string(dir.join("stackvo.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(serde_json::Value::Null);

    let (recipes, problems) = crate::provider::parse(&raw);
    let policy = crate::policy::current();
    let consent = crate::provider::consent_path()
        .map(|path| crate::provider::read_consent(&path))
        .unwrap_or_default();

    // The keystore, asked once per name rather than once per plan.
    let have = |secret: &str| {
        recipes.iter().any(|recipe| {
            recipe.secrets.iter().any(|s| s == secret)
                && crate::secrets::read(&crate::provider::secret_entry(&name, &recipe.name, secret))
                    .ok()
                    .flatten()
                    .is_some()
        })
    };

    let mut plans = Vec::new();
    for recipe in &recipes {
        for direction in [
            crate::provider::Direction::Pull,
            crate::provider::Direction::Push,
        ] {
            let allowed = policy.providers().enabled
                && (direction == crate::provider::Direction::Pull || policy.providers().allow_push);
            plans.push(crate::provider::plan(
                &name, recipe, direction, allowed, &consent, &have,
            ));
        }
    }

    Ok(crate::provider::Providers {
        recipes,
        plans,
        problems,
    })
}

/// One shipped starter recipe, as the pane shows it before adding it.
///
/// The image and the words are in here for the same reason
/// [`crate::provider::Plan`] carries them: the decision is the command, and a
/// list that named recipes without showing what they run would be a list of
/// buttons whose consequences are one click further away than the click that
/// commits to them.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeCard {
    pub name: &'static str,
    pub about: &'static str,
    /// What has to be edited before it will work. Never empty — every shipped
    /// recipe carries a placeholder host or project id.
    ///
    /// `{ key, english }` per entry rather than a sentence: the window is
    /// bilingual and this is the instruction, so the key is what it looks up
    /// and the English is the fallback the CLI and the log keep getting.
    pub edit: &'static [crate::provider::Edit],
    pub image: String,
    pub pull: Vec<String>,
    pub push: Vec<String>,
    /// Names only. A shipped recipe has no values in it to leak.
    pub secrets: Vec<String>,
}

/// The starter recipes this build ships.
///
/// Answers the same for every project and takes no workspace, so it is a plain
/// function: the catalogue is in the binary, and asking about it must work in a
/// window that has not opened a workspace yet.
#[tauri::command]
pub fn provider_recipes() -> Result<Vec<RecipeCard>> {
    Ok(crate::provider::RECIPES
        .iter()
        .filter_map(|shipped| {
            // A shipped recipe the parser refuses is a build failure in
            // `provider`'s own tests, so this cannot drop one in practice.
            // Skipping rather than erroring is still the right shape: one bad
            // entry must not take a whole catalogue off the screen.
            let provider = crate::provider::as_provider(shipped)?;
            Some(RecipeCard {
                name: shipped.name,
                about: shipped.about,
                edit: shipped.edit,
                image: provider.image,
                pull: provider.pull,
                push: provider.push,
                secrets: provider.secrets,
            })
        })
        .collect())
}

/// Write one shipped recipe into this project's `stackvo.json`.
///
/// ## Nothing is approved by being added
///
/// The recipe lands in the manifest as text the user owns, and then goes
/// through the same consent digest as one somebody typed. That is not a
/// formality: every shipped recipe carries a placeholder host and a placeholder
/// database, so the version that gets approved is by definition not the version
/// that was added — and the digest covering the edit is what makes those two
/// different acts.
///
/// ## Written through the manifest serialiser, not by patching JSON
///
/// `manifest::write` is what the form save uses, so a recipe added here comes
/// back through exactly the reader and writer that everything else does. The
/// alternative — splicing an object into the file — would have been the second
/// writer for one file, and the first divergence between them would show up as
/// a project that opens with a `Problem` nobody wrote.
#[tauri::command]
pub fn provider_recipe_add(
    state: State<'_, AppState>,
    name: String,
    recipe: String,
) -> Result<Manifest> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }

    let shipped = crate::provider::recipe(&recipe)
        .ok_or_else(|| Error::not_found(format!("recipe {recipe}")))?;
    let provider = crate::provider::as_provider(shipped).ok_or_else(|| {
        Error::new(
            Code::InvalidManifest,
            format!("the shipped recipe {recipe} does not parse"),
        )
    })?;

    let _busy = state.inflight.acquire(format!("project:{name}"))?;

    let path = dir.join("stackvo.json");
    let mut manifest = manifest::read(&path, &name)?;
    // Refused rather than replaced. The recipe on disk has been edited by
    // definition — it is the only version that can ever have worked — and
    // overwriting it would discard a host name somebody looked up, silently,
    // in response to a button labelled "add".
    if manifest.providers.iter().any(|p| p.name == provider.name) {
        return Err(Error::new(
            Code::AlreadyExists,
            format!(
                "this project already declares a provider called {}",
                provider.name
            ),
        ));
    }
    manifest.providers.push(provider);
    manifest::write(&path, &manifest)?;
    Ok(manifest)
}

/// Agree to one recipe, in one direction, on this machine.
///
/// The digest is re-derived here rather than taken from the caller. A digest
/// that travelled to JavaScript and back is a digest the front end could have
/// sent for a different command than the one on screen, and this is the exact
/// approval that stands between a cloned repository and somebody's production
/// credentials.
#[tauri::command(async)]
pub fn provider_consent(
    state: State<'_, AppState>,
    name: String,
    provider: String,
    direction: crate::provider::Direction,
    granted: bool,
) -> Result<()> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let raw: serde_json::Value = std::fs::read_to_string(dir.join("stackvo.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(serde_json::Value::Null);

    let (recipes, _) = crate::provider::parse(&raw);
    let recipe = recipes
        .iter()
        .find(|r| r.name == provider)
        .ok_or_else(|| Error::not_found(format!("provider {provider}")))?;

    let path = crate::provider::consent_path()
        .ok_or_else(|| Error::new(Code::IoError, "no config directory"))?;
    let mut consent = crate::provider::read_consent(&path);
    if granted {
        consent.grant(
            &name,
            &provider,
            direction,
            &crate::provider::digest(recipe, direction),
        );
    } else {
        consent.revoke(&name, &provider, direction);
    }
    crate::provider::write_consent(&path, &consent)?;

    crate::audit::record_with(
        "provider_consent",
        format!("{name}/{provider}/{}", direction.as_str()),
        crate::audit::Outcome::Ok,
        Some(if granted { "granted" } else { "revoked" }.into()),
    );
    Ok(())
}

/// Put one of a recipe's secrets in the OS keystore.
///
/// Never into the manifest, and never into `.env`: this is a credential for
/// somewhere that is not this machine, and the file the recipe lives in is
/// committed. The keystore rule, applied to the one feature that would most
/// like to break it.
#[tauri::command]
pub fn provider_secret_set(
    state: State<'_, AppState>,
    name: String,
    provider: String,
    key: String,
    value: String,
) -> Result<()> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;
    let entry = crate::provider::secret_entry(&name, &provider, &key);
    if value.is_empty() {
        crate::secrets::delete(&entry)?;
    } else {
        crate::secrets::write(&entry, &value)?;
    }
    crate::audit::record_with(
        "provider_secret_set",
        format!("{name}/{provider}/{key}"),
        crate::audit::Outcome::Ok,
        // The name. Never the value, and there is nowhere here to put one.
        Some(if value.is_empty() { "cleared" } else { "set" }.into()),
    );
    Ok(())
}

/// Fetch this project's data from somewhere else, or send it there.
///
/// ## What this does not do itself
///
/// A pull does not import anything. It produces a file and hands it to
/// `db_restore`, which takes a copy of what it is about to replace — so pulling
/// staging over the wrong database is recoverable for the same reason restoring
/// the wrong file is. Reusing that path rather than writing a second importer
/// is what makes that true rather than claimed.
///
/// A push does not dump anything itself either: `db::dump` writes the file the
/// recipe then sends.
///
/// ## The plan is made again here
///
/// Not taken from the caller. Everything that decides whether this may run —
/// the policy, the consent, the secrets — is re-read at the moment of running,
/// because the screen that offered the button may be minutes old and an
/// approval that was revoked in between must not still be spendable.
#[tauri::command]
pub async fn provider_run(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    provider: String,
    direction: crate::provider::Direction,
    service: String,
    snapshot_first: bool,
) -> Result<String> {
    use crate::provider::Direction;

    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let raw: serde_json::Value = std::fs::read_to_string(dir.join("stackvo.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(serde_json::Value::Null);

    let (recipes, _) = crate::provider::parse(&raw);
    let recipe = recipes
        .iter()
        .find(|r| r.name == provider)
        .ok_or_else(|| Error::not_found(format!("provider {provider}")))?;

    let policy = crate::policy::current();
    let allowed = policy.providers().enabled
        && (direction == Direction::Pull || policy.providers().allow_push);
    let consent = crate::provider::consent_path()
        .map(|path| crate::provider::read_consent(&path))
        .unwrap_or_default();

    let secret_of = |key: &str| {
        crate::secrets::read(&crate::provider::secret_entry(&name, &provider, key))
            .ok()
            .flatten()
    };
    let plan = crate::provider::plan(&name, recipe, direction, allowed, &consent, &|key| {
        secret_of(key).is_some()
    });

    if let Some(blocked) = &plan.blocked {
        return Err(refusal(blocked));
    }

    // Read out of the keystore once, here, so the half that spawns the
    // container never touches it. It is also what makes that half's future
    // `Send`: a `&dyn Fn` held across an await is not, and the fix and the
    // better shape were the same change.
    let values: std::collections::BTreeMap<String, String> = recipe
        .secrets
        .iter()
        .filter_map(|key| secret_of(key).map(|value| (key.clone(), value)))
        .collect();

    let _busy = state
        .inflight
        .acquire(format!("provider:{name}:{provider}"))?;
    let operation_id = events::next_operation_id(direction.as_str());

    // This application's own directory, not the project's. The container writes
    // into it, and what it writes must not land in somebody's git status.
    let scratch = root
        .join("generated")
        .join("providers")
        .join(format!("{name}-{provider}-{operation_id}"));
    std::fs::create_dir_all(&scratch)
        .map_err(|e| Error::io(format!("creating {}", scratch.display()), e))?;

    let outcome = provider_transfer(
        &app,
        &state,
        &root,
        recipe,
        direction,
        &service,
        &scratch,
        &operation_id,
        snapshot_first,
        &values,
    )
    .await;

    // Whatever happened. The file is a copy of a database and there is no
    // reason for it to outlive the operation that made it.
    let _ = std::fs::remove_dir_all(&scratch);

    // Only the direction that writes somewhere else. A pull changes this
    // machine and the application is full of things that do; a push changes
    // somewhere that is not this machine, which is the act worth a trail.
    if direction == Direction::Push {
        crate::audit::record_with(
            "provider_push",
            format!("{name}/{provider}"),
            match &outcome {
                Ok(_) => crate::audit::Outcome::Ok,
                Err(_) => crate::audit::Outcome::Failed,
            },
            Some(format!("from {service}")),
        );
    }

    outcome.map(|()| operation_id)
}

/// Why a run was refused, in the reader's terms.
fn refusal(blocked: &crate::provider::Blocked) -> Error {
    use crate::provider::Blocked;
    match blocked {
        Blocked::PolicyOff => Error::new(
            Code::Forbidden,
            "an administrator has switched this off on this machine",
        ),
        Blocked::NotOffered => Error::new(
            Code::InvalidInput,
            "this provider does not offer that direction",
        ),
        Blocked::NeedsConsent => Error::new(
            Code::PermissionDenied,
            "this command has not been approved on this machine",
        )
        .with_hint(crate::hints::PROVIDER_NEEDS_CONSENT),
        Blocked::MissingSecrets { names } => Error::new(
            Code::PermissionDenied,
            format!("no value for {}", names.join(", ")),
        )
        .with_hint(crate::hints::PROVIDER_SECRET_MISSING)
        .with_details(serde_json::json!({ "keys": names })),
    }
}

/// The half that moves the file, once everything has said yes.
#[allow(clippy::too_many_arguments)]
async fn provider_transfer(
    app: &AppHandle,
    state: &State<'_, AppState>,
    root: &std::path::Path,
    recipe: &crate::provider::Provider,
    direction: crate::provider::Direction,
    service: &str,
    scratch: &std::path::Path,
    operation_id: &str,
    snapshot_first: bool,
    secrets: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    use crate::provider::Direction;

    // Cloned per use rather than shared: `db::dump` and `db::restore` each take
    // the sink by value, and this function may call both.
    let progress = || {
        let app = app.clone();
        let id = operation_id.to_string();
        move |line: String| {
            app_events::emit(
                &app,
                "db:progress",
                serde_json::json!({ "operationId": id, "line": line }),
            );
        }
    };
    app_events::emit(
        app,
        "db:start",
        serde_json::json!({
            "operationId": operation_id,
            "service": service,
            "action": direction.as_str(),
            "path": recipe.name,
        }),
    );

    let dump = scratch.join(crate::provider::DUMP);

    // A push sends what this machine has, so the file has to exist before the
    // recipe runs.
    if direction == Direction::Push {
        crate::db::dump(root, service, &dump, progress()).await?;
    }

    let args = crate::provider::run_args(recipe, direction, scratch);
    let mut command = crate::engine::docker_command();
    command.args(&args);
    // The values, into the child's environment and nowhere else. `run_args`
    // wrote `-e NAME` with no value, so Docker copies each one from here.
    for (key, value) in secrets {
        command.env(key, value);
    }

    let out = command
        .output()
        .await
        .map_err(|e| Error::io("running docker", e))?;
    let say = progress();
    for line in String::from_utf8_lossy(&out.stdout)
        .lines()
        .chain(String::from_utf8_lossy(&out.stderr).lines())
    {
        say(line.to_string());
    }
    if !out.status.success() {
        let error = Error::new(
            Code::IoError,
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        );
        app_events::emit(
            app,
            "db:error",
            serde_json::json!({ "operationId": operation_id, "error": error.message }),
        );
        return Err(error);
    }

    if direction == Direction::Pull {
        // Checked before it is believed: a container that can write into a
        // mounted directory can write a symlink there.
        let file = crate::provider::produced(scratch)?;
        if snapshot_first {
            safety_snapshot(state, service).await?;
        }
        crate::db::restore(root, service, &file, progress()).await?;
    }

    app_events::emit(
        app,
        "db:done",
        serde_json::json!({ "operationId": operation_id, "service": service }),
    );
    Ok(())
}

// --------------------------------------------- exporting as a devcontainer

/// What a devcontainer export would write into this project.
///
/// A plan and not a write, because the destination is somebody's repository:
/// `.devcontainer/` is meant to be committed, which is exactly why it should be
/// read before it is there.
#[tauri::command]
pub fn project_devcontainer_plan(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::devcontainer::Plan> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let m = manifest::read(&dir.join("stackvo.json"), &name)?;

    let table = crate::generator::service_source(&root)?;
    let tree = crate::market::catalogue(&root)?;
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

    crate::devcontainer::plan(&m, &table, &tree, &opts, &env.default_server())
}

/// Write it.
///
/// Re-planned here rather than taking the plan back from the caller. A plan
/// that travelled to JavaScript and back is a plan the front end could have
/// edited, and what it names is a path inside a directory this app writes to.
#[tauri::command]
pub fn project_devcontainer_write(state: State<'_, AppState>, name: String) -> Result<Vec<String>> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let plan = project_devcontainer_plan(state, name)?;
    let written = crate::devcontainer::write(&dir, &plan)?;

    crate::audit::record_with(
        "project_devcontainer_write",
        &plan.project,
        crate::audit::Outcome::Ok,
        Some(format!("{} files", written.len())),
    );
    Ok(written)
}

// ------------------------------------------------------------------ stripe

/// Every Stripe listener, and what its log says about it.
#[tauri::command]
pub async fn stripe_status() -> Result<Vec<crate::stripe::StripeStatus>> {
    crate::stripe::status_all().await
}

/// Put this project's Stripe key in the OS keystore, or take it out.
///
/// One command for both, because "clear it" is `null` rather than a second
/// verb — and a screen that could only add a credential is a screen people are
/// right not to give one to.
#[tauri::command]
pub fn stripe_key_set(name: String, key: Option<String>) -> Result<bool> {
    let entry = crate::stripe::secret_name(&name);
    match key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(key) => {
            // Refused here rather than by the CLI three seconds later inside a
            // container: a publishable key is the one somebody has in a browser
            // tab, and `pk_` in this field fails with an authentication error
            // that says nothing about which key was pasted.
            if key.starts_with("pk_") {
                return Err(Error::new(
                    Code::InvalidInput,
                    "that is a publishable key; the listener needs a secret or restricted key",
                ));
            }
            crate::secrets::write(&entry, key)?;
            Ok(true)
        }
        None => {
            crate::secrets::delete(&entry)?;
            Ok(false)
        }
    }
}

/// Start the listener for one project.
///
/// An operation, like the tunnel: the first start pulls the Stripe image.
#[tauri::command]
pub async fn stripe_start(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    path: String,
    events: Vec<String>,
) -> Result<String> {
    let _busy = state.inflight.acquire(format!("stripe:{name}"))?;
    let root = state.root()?;

    let manifest = manifest::read(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )?;
    crate::stripe::ensure_project_running(&name).await?;

    let key = crate::secrets::read(&crate::stripe::secret_name(&name))?.ok_or_else(|| {
        Error::new(
            Code::InvalidInput,
            "no Stripe key is stored for this project",
        )
    })?;

    let network = Env::load(&root)
        .ok()
        .and_then(|env| env.get("DOCKER_DEFAULT_NETWORK").map(str::to_string))
        .unwrap_or_else(|| crate::config::DEFAULT_NETWORK.to_string());

    let args = crate::stripe::run_args(
        &name,
        crate::tunnel::internal_port(&manifest),
        &crate::stripe::checked_path(&path)?,
        &events,
        &network,
    );

    // Whatever is left of a previous listener, gone before this one starts:
    // the container is deliberately not `--rm`, so a crashed one is still
    // holding the name — and its log, which is why it was kept.
    let _ = engine::remove_container(&crate::stripe::container_id(&name)).await;

    let operation_id = events::next_operation_id("stripe");
    runner::run_operation(
        &app_events::sink(&app),
        runner::Operation {
            operation_id: &operation_id,
            subject: &name,
            progress_event: "stripe:progress",
            finished_event: "stripe:done",
            program: "docker",
            args: &args,
            cwd: &root,
            // The one place the key exists in this process, handed to the
            // child rather than written into the command it streams.
            env: &[("STRIPE_API_KEY", key.as_str())],
        },
    )
    .await?;
    Ok(operation_id)
}

/// Stop it, and remove it — see the note on `run_args`.
#[tauri::command]
pub async fn stripe_stop(state: State<'_, AppState>, name: String) -> Result<()> {
    let _busy = state.inflight.acquire(format!("stripe:{name}"))?;
    // Removed rather than stopped: the signing secret is in that container's
    // log, and it is dead the moment the listener is, so leaving it behind
    // would leave a stale secret on screen for the next person to paste.
    engine::remove_container(&crate::stripe::container_id(&name)).await
}

// ------------------------------------------------------------------- oauth

/// The redirect URI to register with an identity provider.
///
/// Both addresses, because there are two and the choice between them is a fact
/// about the provider: a redirect URI is a browser redirect rather than a
/// fetch, so `https://shop.loc/auth/callback` works for the flow — what varies
/// is whether the provider will accept the string at registration time.
///
/// The tunnel is read live rather than taken from the caller: a quick tunnel's
/// URL changes on every start, and a callback URL registered from a stale one
/// fails at the last step of a flow with an error that names neither side.
#[tauri::command]
pub async fn oauth_callbacks(
    state: State<'_, AppState>,
    name: String,
    path: String,
) -> Result<crate::oauth::Callbacks> {
    let root = state.root()?;
    let checked = crate::oauth::checked_path(&path)?;

    let manifest = manifest::read(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )?;

    let public = crate::tunnel::status_all()
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|t| t.project == name)
        .and_then(|t| t.url)
        .map(|url| crate::oauth::join(&url, &checked));

    Ok(crate::oauth::Callbacks {
        local: manifest
            .domain
            .as_ref()
            .map(|domain| crate::oauth::join(&format!("https://{domain}"), &checked)),
        public,
        path: checked,
        providers: crate::oauth::PROVIDERS,
    })
}
