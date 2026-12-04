use super::*;

// ---------------------------------------------------------------- services

/// One editable setting of one instance, as its manifest declares it.
///
/// Distinct from [`Credential`], which exists to *display* what a service is
/// reachable with and drops anything empty. An editor needs the opposite —
/// every key the manifest declares, empty ones included, because an empty value
/// is the one most likely to want filling in.
///
/// There is no `.env` key here and that is the whole difference from what this
/// replaced. A setting belongs to an instance, lives in `instances.json` (or the
/// keystore when it is secret), and is read from there. `SERVICE_MYSQL_DATABASE`
/// names a service that two versions of can be running.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceSetting {
    /// As the manifest spells it — `ROOT_PASSWORD`, `DATABASE`.
    pub key: String,
    /// The manifest's `type`. Only `string` and `secret` occur today; carried
    /// through rather than collapsed to a boolean so a manifest that adds one
    /// does not need this struct changed.
    pub kind: String,
    /// Masked when `secret`. Revealing one goes through `instance_reveal`.
    pub value: String,
    pub secret: bool,
    /// True when the value is the manifest's own default, so the sheet can say
    /// so rather than presenting a default as somebody's decision.
    pub is_default: bool,
    /// The manifest's own default, so the form can offer to put it back.
    ///
    /// `None` for a secret, and that is deliberate rather than an omission: the
    /// value would cross the boundary unasked and sit in a field the same sheet
    /// takes care to mask. A secret is put back through `instance_reveal`,
    /// which is a request the user makes.
    pub default_value: Option<String>,
    pub required: bool,
    /// The values worth offering, or empty when there is no sensible list.
    ///
    /// Deliberately a property of the row rather than a second command: the
    /// sheet renders what it is given, in order, without knowing what any of it
    /// means. Non-empty does not mean closed — the sheet offers a combobox, so
    /// a value the manifest did not think of stays typeable.
    pub options: Vec<String>,
    /// Locale → human label, straight from the manifest. Absent for a locale
    /// means the front end falls back to its own vocabulary and then to the key.
    pub label: std::collections::BTreeMap<String, String>,
}

#[tauri::command]
pub async fn services_list(state: State<'_, AppState>) -> Result<Vec<Service>> {
    let root = state.root()?;
    list_services(&root).await
}

// ------------------------------------------------- declared services

/// One service a project's manifest asks for, and what this stack does about it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredService {
    pub id: String,
    /// There is a template for it. False means the manifest names something
    /// this version has never heard of — reported, not silently dropped.
    pub known: bool,
    /// `SERVICE_<NAME>_ENABLE` is true in the workspace `.env`.
    pub enabled: bool,
}

/// What a project declares, what the stack currently gives it, and the diff.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirements {
    pub declared: Vec<DeclaredService>,
    /// Services the project's own `.env` implies but its manifest does not
    /// declare, each with the key that implied it. The input to writing the
    /// declaration in the first place.
    pub suggested: Vec<crate::detect::ServiceHint>,
    /// The reviewed diff, from the same planner a preset import uses. Empty
    /// changes means the stack already satisfies the declaration.
    pub plan: crate::preset::Plan,
    /// The preset this project ships, if it ships one.
    ///
    /// The half `services` cannot carry: a manifest declares *which* services,
    /// and a preset declares which **versions** and the shareable settings
    /// beside them. Reported rather than applied — see `PresetOffer`.
    pub preset: Option<PresetOffer>,
}

/// A preset sitting at the conventional path, and what applying it would do.
///
/// Reported, never applied. `preset.rs` states the rule and it is the same one
/// `hosts_plan`/`hosts_apply` follows: a file that arrived with somebody else's
/// clone must not rewrite your stack because you opened a page. What was
/// missing was not the review — it was that the file had nowhere to *be*, so
/// the flow began with a colleague saying where they had put it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetOffer {
    /// Absolute, because `preset_apply` takes a path and this is the one to
    /// hand it — the front end never has to build it and cannot build it wrong.
    pub path: String,
    pub name: Option<String>,
    pub description: Option<String>,
    /// What applying it would change. Empty means the stack already matches,
    /// which is the state a project sits in after somebody applied it once.
    pub plan: crate::preset::Plan,
}

/// Read the declaration and compare it with the stack. Changes nothing.
///
/// Two sources on purpose. `declared` is what the repository says, which is the
/// statement a teammate cloned; `suggested` is what the project's own `.env`
/// implies, which is how the declaration gets written the first time without
/// anybody typing a list. Keeping them apart matters — merging them would make
/// a guess indistinguishable from a commitment, and only one of the two is
/// something a colleague agreed to.
#[tauri::command]
pub fn project_requirements(state: State<'_, AppState>, name: String) -> Result<Requirements> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    let env = Env::load(&root)?;

    let declared = manifest
        .services
        .iter()
        .map(|id| DeclaredService {
            // The same question the manifest reader asks, answered by the same
            // function: a card saying "no template for this" beside a Market
            // that installs it is the disagreement `is_known_service` exists to
            // end.
            known: crate::market::is_known_service(id),
            enabled: env.service_enabled(id),
            id: id.clone(),
        })
        .collect();

    // Only what is not already written down: repeating a declared service as a
    // suggestion would invite somebody to "add" what is already there.
    let suggested = crate::detect::services_of(&dir)
        .into_iter()
        .filter(|hint| !manifest.services.contains(&hint.service))
        .collect();

    // A preset that will not parse is *not* an error here: the requirements
    // card is about the manifest's declaration, and a broken optional file must
    // not take that answer off the screen. It reads as "no preset", which is
    // the same thing the importer will say when somebody points at it.
    let preset = crate::preset::at_project(&dir).and_then(|path| {
        let preset = crate::preset::load(&path).ok()?;
        let plan = crate::preset::plan_file(&root, &path).ok()?;
        Some(PresetOffer {
            path: path.display().to_string(),
            name: preset.name.clone(),
            description: preset.description.clone(),
            plan,
        })
    });

    Ok(Requirements {
        declared,
        suggested,
        plan: crate::preset::plan_declared(&root, &manifest.services)?,
        preset,
    })
}

/// Enable everything the project declares that is not on yet.
///
/// Writes `.env` and stops there, exactly as `preset_apply` does, and for the
/// same reason: the plan says `needsRegenerate` and regenerating is a visible
/// step with its own progress. Doing it silently here would make one click
/// rewrite every compose file in the workspace.
#[tauri::command]
pub fn project_requirements_apply(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::preset::Plan> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    // `.env` has several writers; the preset import takes the same lock for the
    // same reason — the diff that is applied must be the diff that was planned.
    let _busy = state.inflight.acquire("preset")?;
    crate::preset::apply_declared(&root, &manifest.services)
}

/// Write the declaration into `stackvo.json`.
///
/// A focused command rather than asking the front end to rebuild a manifest and
/// post it through `project_manifest_write`: that path round-trips every other
/// field through the webview, and a field the UI has not learned about yet
/// would come back missing. Here the manifest is read, one list is replaced,
/// and the rest is the bytes that were already there.
#[tauri::command]
pub fn project_requirements_declare(
    state: State<'_, AppState>,
    name: String,
    services: Vec<String>,
) -> Result<Manifest> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    let _busy = state.inflight.acquire(format!("project:{name}"))?;

    let path = dir.join("stackvo.json");
    // Committed: this is read to be written back.
    let mut manifest = manifest::read_committed(&path, &name)?;

    // Normalised here as well as in `read`, because this list comes from the
    // webview rather than from the file: same trim, same lower-case, same
    // de-duplication, so what is written back reads identically to what a
    // person would have typed.
    let mut wanted: Vec<String> = Vec::new();
    for id in services {
        let id = id.trim().to_ascii_lowercase();
        if !id.is_empty() && !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    manifest.services = wanted;

    manifest::write(&path, &manifest)?;
    Ok(manifest)
}

// ---------------------------------------------------------------- remaining queries

#[tauri::command]
pub async fn service_dependencies(name: String) -> Result<serde_json::Value> {
    let schema = env_schema();
    let deps = schema.dependencies_for(&name);
    let containers = engine::stackvo_containers().await.unwrap_or_default();
    let running = |id: &str| containers.get(id).is_some_and(|c| c.running);

    let mut rows = Vec::new();
    for dep in &deps.required {
        rows.push(serde_json::json!({ "name": dep, "type": "required", "running": running(dep) }));
    }
    for dep in &deps.optional {
        rows.push(serde_json::json!({ "name": dep, "type": "optional", "running": running(dep) }));
    }

    Ok(serde_json::json!({
        "service": name,
        "description": deps.note.unwrap_or_default(),
        "dependencies": rows,
        "hasUnmetDependencies": deps.required.iter().any(|d| !running(d)),
        "internal": deps.internal,
    }))
}

/// One `.env` value, unmasked, because the user asked for that one.
///
/// `env_get` and the service list hand over secrets as bullets on purpose: a
/// password that crosses the boundary by default is in every screenshot of the
/// page that shows it. This is the deliberate exception — a single key, on a
/// click, so revealing a database password is an act rather than a default.
pub fn env_reveal(state: State<'_, AppState>, key: String) -> Result<String> {
    let env = Env::load(&state.root()?)?;

    env.get(&key)
        .map(str::to_string)
        .ok_or_else(|| Error::new(Code::NotFound, format!("{key} is not set in .env")))
}

/// The value behind one masked credential on the services list.
///
/// Dispatches the way every other reader of service state does — the table when
/// there is one, `.env` when there is not. The detail sheet used to call
/// `env_reveal` directly, which is right for a workspace that keeps its
/// services in `.env` and wrong for a migrated one: the key it would ask for is
/// `SERVICE_MYSQL_ROOT_PASSWORD`, and after a handover nothing sets that. The
/// eye reported "not set in .env" over a password that exists.
///
/// `key` is the *setting* key for an instance (`ROOT_PASSWORD`) and the `.env`
/// key for the legacy path (`SERVICE_MYSQL_ROOT_PASSWORD`), which is what the
/// row already carries in each case.
#[tauri::command]
pub fn service_reveal(state: State<'_, AppState>, service: String, key: String) -> Result<String> {
    let root = state.root()?;
    if crate::instances::path(&root).exists() {
        return instance_reveal(state, service, key);
    }
    env_reveal(state, key)
}

// ---------------------------------------------------------------- handover

#[tauri::command]
pub fn handover_preview(state: State<'_, AppState>) -> Result<crate::handover::HandoverPreview> {
    crate::handover::preview(&state.root()?)
}

/// Write the table, after backing `.env` up.
///
/// Recomputes the plan rather than taking one from the front end. A plan is a
/// decision about ports and volumes made against the machine as it was when it
/// was computed, and the machine moves — accepting one over IPC would let a
/// stale preview claim a port something else has since taken.
#[tauri::command]
pub async fn handover_apply(
    state: State<'_, AppState>,
) -> Result<crate::handover::HandoverPreview> {
    let root = state.root()?;

    if crate::instances::path(&root).exists() {
        return Err(Error::new(
            Code::Conflict,
            "this workspace has already been handed over. A second run would adopt the same \
             volumes into a table that already claims them",
        ));
    }

    let env = crate::config::Env::load(&root)?;
    let tree = crate::market::catalogue(&root)?;
    let now = crate::snapshot::now_rfc3339();
    let plan = crate::handover::plan(&root, &env, &tree, &crate::ports::is_free, &now);

    let count = plan.instances.len();
    crate::handover::apply(&root, &plan)?;
    crate::audit::record(
        "handover_apply",
        format!("{count} instance(s) carried over from .env"),
        crate::audit::Outcome::Ok,
    );

    crate::handover::preview(&root)
}

// ---------------------------------------------------------------- instances

#[tauri::command]
pub fn instance_list(state: State<'_, AppState>) -> Result<Vec<InstanceRow>> {
    let root = state.root()?;
    let table = crate::instances::Table::load(&root)?;
    let tree = crate::market::catalogue(&root)?;

    Ok(table
        .instances
        .iter()
        .map(|instance| InstanceRow {
            id: instance.id.clone(),
            service: instance.service.clone(),
            version: instance.version.clone(),
            enabled: instance.enabled,
            primary: instance.primary,
            container: instance.container(),
            aliases: instance.aliases(),
            ports: instance.ports.clone(),
            package_present: tree.dir(&instance.service, &instance.version).is_some(),
        })
        .collect())
}

/// What creating an instance of this package would produce, before it does.
///
/// The form that reads this is the answer to the worst trap in the app. An
/// image reads `MYSQL_ROOT_PASSWORD` only while its data directory is empty, so
/// the one moment a password can be set is *before* the first boot — and until
/// this existed the only route was create-with-defaults and then edit, which
/// rebuilds the container, reports success, and leaves the database on `root`.
///
/// Nothing is written and nothing is reserved. The ports here are what the
/// allocator would choose right now; by the time the user presses Create,
/// something else may hold one, and `instance_create` allocates again for real.
/// Showing a number that might move is still worth it — it is the number in
/// nearly every case, and a form that showed no ports would be one where the
/// first sight of them is in a table afterwards.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstancePlan {
    /// The id this would take — `mysql-8-0`.
    pub id: String,
    /// True when the service already has an instance and forbids a second.
    /// Reported rather than refused: the dialog can say why the button is off,
    /// which a thrown error on open cannot.
    pub refused: Option<String>,
    pub settings: Vec<InstanceSetting>,
    pub ports: Vec<DeclaredPort>,
}

#[tauri::command]
pub fn instance_plan(
    state: State<'_, AppState>,
    service: String,
    version: String,
) -> Result<InstancePlan> {
    let root = state.root()?;
    let tree = crate::market::catalogue(&root)?;
    let manifest = tree.load(&service, &version)?;
    let table = crate::instances::Table::load(&root)?;

    let refused = (table.of_service(&service).count() > 0 && !manifest.instancing.multiple)
        .then(|| format!("{service} declares that only one version may run at a time"));

    let reserved = table.reserved_ports();
    let mut claims = crate::ports::Claims::default();
    let ports = manifest
        .ports
        .iter()
        .map(|port| {
            Ok(DeclaredPort {
                name: port.name.clone(),
                container: port.container,
                // `ok()` rather than `?`: a machine with nothing free near the
                // preferred number should open a form saying so per port, not
                // fail to open at all.
                host: crate::ports::allocate(
                    port.preferred,
                    &reserved,
                    &mut claims,
                    &crate::ports::is_free,
                )
                .ok(),
                protocol: port.protocol.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(InstancePlan {
        id: crate::instances::slug(&service, &version)?,
        refused,
        ports,
        settings: manifest
            .settings
            .iter()
            .map(|setting| InstanceSetting {
                key: setting.key.clone(),
                kind: setting.kind.clone(),
                // Not masked, unlike every other reading of a secret in this
                // app, and the difference is what the value *is*. There is no
                // instance yet and no keystore entry: this is the manifest's
                // published first-boot default, sitting in a JSON file on
                // disk that anybody with the package can read. Masking it
                // would be theatre — and this form exists precisely so that
                // `root` is changed before it ever becomes a real credential.
                value: setting.default_text().unwrap_or_default(),
                secret: setting.is_secret(),
                is_default: true,
                default_value: setting.default_text(),
                required: setting.required,
                options: if setting.kind == "instanceRef" {
                    instances_providing(&table, &tree, setting.capability.as_deref())
                } else {
                    setting.options.clone()
                },
                label: setting.label.clone(),
            })
            .collect(),
    })
}

/// Create an instance of an installed package.
///
/// Ports are allocated here and written down, not recomputed per render: a
/// connection string that changes because an unrelated service was installed is
/// a string somebody had already pasted somewhere.
///
/// `settings` and `ports` are what the create form collected, and both are
/// optional — creating with the package's own defaults is still one call with
/// two nulls. A supplied secret goes into the keystore *before* the container
/// has ever run, which is the only moment an image will read it.
#[tauri::command]
pub async fn instance_create(
    state: State<'_, AppState>,
    service: String,
    version: String,
    settings: Option<BTreeMap<String, String>>,
    ports: Option<BTreeMap<String, u16>>,
) -> Result<String> {
    let root = state.root()?;
    let tree = crate::market::catalogue(&root)?;
    let manifest = tree.load(&service, &version)?;

    let mut table = crate::instances::Table::load(&root)?;
    let existing = table.of_service(&service).count();
    if existing > 0 && !manifest.instancing.multiple {
        return Err(Error::new(
            Code::Conflict,
            format!("{service} declares that only one version may run at a time"),
        )
        .with_hint(crate::hints::SERVICE_IS_SINGLE_INSTANCE));
    }

    let id = crate::instances::slug(&service, &version)?;
    let chosen = settings.unwrap_or_default();
    check_instance_patch(&id, &manifest.settings, &chosen)?;

    let requested = ports.unwrap_or_default();
    for handle in requested.keys() {
        if !manifest.ports.iter().any(|p| &p.name == handle) {
            return Err(Error::new(
                Code::InvalidInput,
                format!("\"{handle}\" is not a port of {service}@{version}"),
            ));
        }
    }

    let reserved = table.reserved_ports();
    let mut claims = crate::ports::Claims::default();
    let mut ports = BTreeMap::new();
    for port in &manifest.ports {
        let chosen_port = match requested.get(&port.name) {
            // A number the user typed is used or refused, never moved. The
            // allocator's job is to find *a* free port; asking for 3307 and
            // being handed 3407 without a word is a different thing, and the
            // person who typed it has a reason.
            Some(&wanted) => {
                if wanted == 0 {
                    return Err(Error::new(
                        Code::InvalidInput,
                        "port 0 asks the kernel to choose, which cannot be written down",
                    ));
                }
                if reserved.contains(&wanted) || claims.pending.contains(&wanted) {
                    return Err(Error::new(
                        Code::Conflict,
                        format!("port {wanted} is already held by another instance"),
                    )
                    .with_hint(crate::hints::PORT_HELD_BY_INSTANCE));
                }
                if !crate::ports::is_free(wanted) {
                    return Err(Error::new(
                        Code::Conflict,
                        format!("port {wanted} is in use on this machine"),
                    )
                    .with_hint(crate::hints::PORT_IN_USE));
                }
                claims.pending.insert(wanted);
                wanted
            }
            None => crate::ports::allocate(
                port.preferred,
                &reserved,
                &mut claims,
                &crate::ports::is_free,
            )?,
        };
        ports.insert(port.name.clone(), chosen_port);
    }

    let mut settings = BTreeMap::new();
    let mut secret_refs = BTreeMap::new();
    for setting in &manifest.settings {
        if setting.is_secret() {
            // `secrets::reference_for`, not a formatted string: it appends a
            // digest of the workspace path so two checkouts on one machine do
            // not share a keychain entry.
            let reference = crate::secrets::reference_for(&format!("{id}/{}", setting.key), &root);

            // A password chosen on the form goes into the store now, before the
            // container has ever run. That is the whole point of the form: an
            // image reads its root password while the data directory is empty
            // and never again, so this is the one moment it can be set.
            if let Some(value) = chosen.get(&setting.key) {
                if let Some(entry) = crate::secrets::entry_of(&reference) {
                    crate::secrets::write(entry, value)?;
                }
            }
            secret_refs.insert(setting.key.clone(), reference);
        } else if let Some(value) = chosen
            .get(&setting.key)
            .cloned()
            .or_else(|| setting.default_text())
        {
            settings.insert(setting.key.clone(), value);
        }
    }

    table.insert(crate::instances::Instance {
        id: id.clone(),
        service,
        version,
        package: crate::instances::PackageRef {
            source: "local".into(),
            sha256: crate::pkg::sha256_hex(
                serde_json::to_string(&manifest)
                    .unwrap_or_default()
                    .as_bytes(),
            ),
            installed_at: crate::snapshot::now_rfc3339(),
        },
        // Off until somebody asks for it: creating an instance is not the same
        // decision as starting one, and the second belongs to a command that
        // can also bring the container up.
        enabled: false,
        // The first instance of a service takes the pre-package name, because
        // in a workspace with one version that name has to reach something.
        primary: existing == 0,
        ports,
        volumes: BTreeMap::new(),
        settings,
        secret_refs,
    })?;
    table.save(&root)?;
    Ok(id)
}

/// Forget an instance. Its volumes are not touched.
#[tauri::command]
pub async fn instance_remove(state: State<'_, AppState>, id: String) -> Result<()> {
    let root = state.root()?;
    let mut table = crate::instances::Table::load(&root)?;
    let removed = table.remove(&id)?;

    // A service left with instances and no primary is one whose pre-package
    // name resolves to nothing, and every project pointing at it breaks. The
    // oldest survivor takes it, which is the one most likely to be the adopted
    // one.
    if removed.primary {
        let next = table
            .of_service(&removed.service)
            .map(|i| i.id.clone())
            .next();
        if let Some(next) = next {
            table.promote(&next)?;
        }
    }
    table.save(&root)
}

/// Look an instance up, or say which one is missing.
/// The installed instances, with their required dependencies resolved to
/// service ids — the shape [`crate::focus::plan`] does arithmetic on.
///
/// Only **required** dependencies are followed. An optional one that happens to
/// be running is exactly what a focus is for: kafka works without a schema
/// registry, so keeping the registry because kafka mentions it would be the
/// feature declining to do the thing it was asked to do.
async fn focus_candidates(root: &std::path::Path) -> Result<Vec<crate::focus::Candidate>> {
    let table = crate::instances::Table::load(root)?;
    let tree = crate::market::catalogue(root)?;
    // A dead engine must not turn this into an error: the plan is still worth
    // reading, and every instance simply reports as not running — which makes
    // the `stop` list empty rather than wrong.
    let containers = engine::stackvo_containers().await.unwrap_or_default();

    Ok(table
        .instances
        .iter()
        .map(|instance| {
            let manifest = tree.load(&instance.service, &instance.version).ok();
            let depends_on = manifest
                .as_ref()
                .map(|m| {
                    m.depends_on
                        .iter()
                        .filter(|d| d.required)
                        // Resolved through the same function the dependency
                        // panel uses, then read back as a service id: a
                        // capability names what is needed, and only the table
                        // knows which installed thing provides it.
                        .filter_map(|d| crate::inventory::provider_instance(&table, &tree, d))
                        .filter_map(|id| {
                            table
                                .instances
                                .iter()
                                .find(|other| other.id == id)
                                .map(|other| other.service.clone())
                        })
                        .collect()
                })
                .unwrap_or_default();

            crate::focus::Candidate {
                running: containers
                    .get(&instance.id)
                    .is_some_and(|container| container.running),
                id: instance.id.clone(),
                service: instance.service.clone(),
                depends_on,
            }
        })
        .collect())
}

/// What focusing on this project would stop, before anything is stopped.
///
/// A query, and the half a screen shows. The list is short by design and the
/// reasons are on it: "your project asks for this" and "something your project
/// asks for needs this" are different sentences, and the second is the one
/// people are surprised by.
#[tauri::command]
pub async fn focus_plan(state: State<'_, AppState>, project: String) -> Result<crate::focus::Plan> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &project)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &project)?;
    Ok(crate::focus::plan(
        &manifest.services,
        &focus_candidates(&root).await?,
    ))
}

/// Stop everything this project does not need.
///
/// The plan is **made again here** rather than taken from the caller, which is
/// the rule `provider` states for the same shape: the screen that offered the
/// button may be minutes old, and a service somebody started in between must
/// not be stopped by an approval given before it existed.
///
/// A project that declares nothing is refused rather than obeyed. `services`
/// documents its empty state as "nothing declared, not nothing needed", so
/// acting on it would stop the whole workspace on the strength of a field
/// nobody filled in — and the person who pressed the button would have no way
/// to know that is what they asked for.
#[tauri::command]
pub async fn focus_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    project: String,
) -> Result<crate::focus::Plan> {
    let (root, _busy) = state.stack_op()?;
    let dir = workspace::project_dir(&root, &project)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &project)?;

    let plan = crate::focus::plan(&manifest.services, &focus_candidates(&root).await?);

    if plan.declares_nothing {
        return Err(Error::new(
            Code::InvalidInput,
            format!("\"{project}\" does not declare any services, so there is nothing to focus on"),
        )
        .with_hint(crate::hints::FOCUS_NEEDS_SERVICES));
    }

    let sink = app_events::sink(&app);
    for verdict in &plan.stop {
        // One failure does not abandon the rest. Stopping four of five
        // containers and reporting the fifth is a better outcome than stopping
        // none, and the plan that comes back says what was attempted.
        let _ = crate::ops::lifecycle(&sink, "instance", &verdict.id, events::STOP).await;
    }

    Ok(plan)
}

/// The manifest an instance was created from, or a refusal naming the package.
///
/// An instance can outlive its package files — `instance_list` reports that as
/// `packagePresent: false` rather than hiding the row. Every settings call goes
/// through here so that state produces one sentence about the package instead
/// of an empty form that looks like a service with nothing to configure.
fn instance_manifest(
    root: &std::path::Path,
    instance: &crate::instances::Instance,
) -> Result<crate::pkg::Manifest> {
    crate::market::catalogue(root)?.load(&instance.service, &instance.version)
}

/// The value in force for one setting: what was stored, then the default.
///
/// The same order `render::context` resolves in, and it has to stay the same
/// order. A form that showed one value while the compose file rendered another
/// would be a form about nothing.
fn setting_value(
    instance: &crate::instances::Instance,
    setting: &crate::pkg::Setting,
) -> Option<String> {
    if setting.is_secret() {
        return instance
            .secret_refs
            .get(&setting.key)
            .and_then(|reference| crate::secrets::entry_of(reference))
            .and_then(|entry| crate::secrets::read(entry).ok().flatten());
    }
    instance.settings.get(&setting.key).cloned()
}

/// Every setting one instance's manifest declares, with the value in force.
///
/// Order is the manifest's, not sorted: a package author who put the database
/// name above the password meant that, and an alphabetical form would put
/// `DATABASE` under `BASEURL` for no reason a reader could see.
#[tauri::command]
pub fn instance_settings(state: State<'_, AppState>, id: String) -> Result<Vec<InstanceSetting>> {
    let root = state.root()?;
    let instance = crate::ops::instance_of(&root, &id)?;
    let manifest = instance_manifest(&root, &instance)?;
    let table = crate::instances::Table::load(&root)?;
    let tree = crate::market::catalogue(&root)?;

    Ok(manifest
        .settings
        .iter()
        .map(|setting| {
            let stored = setting_value(&instance, setting);
            let default = setting.default_text();
            InstanceSetting {
                key: setting.key.clone(),
                kind: setting.kind.clone(),
                // Masked without consulting the keystore: the mask is the same
                // eight bullets whether the entry holds a password or has never
                // been written, and a form that showed a shorter mask for an
                // unset secret would be leaking its length.
                value: if setting.is_secret() {
                    crate::config::MASK.to_string()
                } else {
                    stored
                        .clone()
                        .or_else(|| default.clone())
                        .unwrap_or_default()
                },
                secret: setting.is_secret(),
                // Nothing stored means the default is what runs. Stored *equal*
                // to the default counts too — the value in force is the same
                // thing, and the chip is about the value, not about whether
                // somebody once typed it.
                is_default: stored.is_none() || stored == default,
                default_value: if setting.is_secret() {
                    None
                } else {
                    default.clone()
                },
                required: setting.required,
                // The manifest's list, except for an `instanceRef`, whose list
                // is a question about this machine rather than about the
                // package: which installed instance can answer the capability
                // it names. Filled here so the form needs to know nothing about
                // it — a row that carries options already renders a combobox,
                // and this is that, with the candidates in it.
                //
                // A combobox and not a select, on the same terms as everything
                // else on the form: an instance the app has not heard of is
                // still a name somebody may need to type.
                options: if setting.kind == "instanceRef" {
                    instances_providing(&table, &tree, setting.capability.as_deref())
                } else {
                    setting.options.clone()
                },
                label: setting.label.clone(),
            }
        })
        .collect())
}

/// Which installed instances can answer a capability, for an `instanceRef`.
///
/// Every instance when the setting names no capability: the manifest is saying
/// "point me at another instance" and nothing narrower, so narrowing it here
/// would be this side inventing a constraint the package did not state.
fn instances_providing(
    table: &crate::instances::Table,
    tree: &crate::pkg::Tree,
    capability: Option<&str>,
) -> Vec<String> {
    table
        .instances
        .iter()
        .filter(|instance| match capability {
            // `primary` is the documented special value: it means whichever
            // instance currently holds the legacy alias, so it is offered as
            // itself rather than resolved to a name that moves when somebody
            // presses the star button on another page.
            None | Some("primary") => true,
            Some(wanted) => tree
                .load(&instance.service, &instance.version)
                .map(|m| m.capabilities.iter().any(|c| c == wanted))
                .unwrap_or(false),
        })
        .map(|instance| instance.id.clone())
        .collect()
}

/// The real value behind a masked secret.
///
/// The keystore when it holds one, the manifest's default otherwise — because
/// that is what the container is running with, and a reveal that showed an
/// empty box for a service reachable with `root` would be a lie of omission.
#[tauri::command]
pub fn instance_reveal(state: State<'_, AppState>, id: String, key: String) -> Result<String> {
    let root = state.root()?;
    let instance = crate::ops::instance_of(&root, &id)?;
    let manifest = instance_manifest(&root, &instance)?;

    let setting = manifest
        .settings
        .iter()
        .find(|s| s.key == key)
        .ok_or_else(|| Error::not_found(format!("setting {key} of instance {id}")))?;

    if !setting.is_secret() {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{key} is not a secret — its value is already on the form"),
        ));
    }

    Ok(setting_value(&instance, setting)
        .or_else(|| setting.default_text())
        .unwrap_or_default())
}

/// Is every key in `patch` one this instance's manifest declares, and is every
/// value one that can safely be written?
///
/// Two separate refusals, both of them things a UI can do by accident.
///
/// The first keeps this from being a general writer into `instances.json` that
/// happens to restart a container. It is reached from a sheet whose whole
/// framing is "these are this instance's settings", and it should mean that.
/// `enabled`, `primary`, `ports` and `version` are not settings and are not
/// reachable here — each has its own command, and two controls for one field is
/// how they come to disagree.
///
/// The second is the sharper one. A read returns the bullet string for a
/// secret, so a form that round-trips what it was given would save the mask as
/// the password and lock the service out of its own database.
///
/// The third is `required`. A manifest that marks a setting required means the
/// service cannot start without it, and emptying such a field used to be
/// written, committed and applied — the container was recreated and failed to
/// boot, and the form that caused it reported success. Checked here rather than
/// only in the sheet because the sheet is one caller of a command that writes to
/// disk and restarts a container.
fn check_instance_patch(
    id: &str,
    settings: &[crate::pkg::Setting],
    patch: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    for (key, value) in patch {
        let Some(setting) = settings.iter().find(|s| &s.key == key) else {
            return Err(Error::new(
                Code::InvalidInput,
                format!("\"{key}\" is not a setting of instance \"{id}\""),
            ));
        };
        if value == crate::config::MASK {
            return Err(Error::new(
                Code::InvalidInput,
                format!("\"{key}\" would be saved as its own mask"),
            )
            .with_hint(crate::hints::REVEAL_VALUE_FIRST));
        }
        // Trimmed, because a required field holding one space satisfies every
        // check that asks whether it is empty and none of the ones the service
        // makes of it.
        if setting.required && value.trim().is_empty() {
            return Err(Error::new(
                Code::InvalidInput,
                format!("\"{key}\" is required by {id} and cannot be emptied"),
            )
            .with_hint(crate::hints::SETTING_IS_REQUIRED));
        }
    }
    Ok(())
}

/// What the ports would be after applying `patch`, if they can be.
///
/// Until this existed there was no way to change an allocated port at all.
/// `instance_create` picks one, moves on when the preferred number is taken,
/// and nothing afterwards could move it — so somebody whose 3306 had been given
/// to something else had to edit `instances.json` by hand. That is a real
/// regression on the `.env` model, where `HOST_PORT_MYSQL` was a line in a file
/// the app already edited.
///
/// Three refusals, and they are not interchangeable:
///
/// - a handle the manifest does not declare, for the same reason
///   `check_instance_patch` refuses an undeclared key: this writes to
///   `instances.json` and restarts a container, and it should only be able to
///   write the things it is named after.
/// - a number another instance holds. The table is the record of that, and two
///   instances claiming one port is a compose file that fails to come up with a
///   message about neither of them.
/// - a number the machine is already using. `probe` is a parameter for the same
///   reason `ports::allocate` takes one: a test that binds real sockets fails on
///   whichever CI machine happens to be running something.
///
/// Ports this instance already holds are exempt from the last check, and have
/// to be: its own container is bound to them, so probing would report the
/// service's own port as taken and refuse a patch that does not touch it.
fn planned_ports(
    id: &str,
    manifest: &crate::pkg::Manifest,
    instance: &crate::instances::Instance,
    table: &crate::instances::Table,
    patch: &std::collections::BTreeMap<String, u16>,
    probe: &dyn Fn(u16) -> bool,
) -> Result<std::collections::BTreeMap<String, u16>> {
    let mine: std::collections::BTreeSet<u16> = instance.ports.values().copied().collect();
    let others: std::collections::BTreeSet<u16> = table
        .instances
        .iter()
        .filter(|other| other.id != id)
        .flat_map(|other| other.ports.values().copied())
        .collect();

    let mut planned = instance.ports.clone();
    for (handle, port) in patch {
        if !manifest.ports.iter().any(|p| &p.name == handle) {
            return Err(Error::new(
                Code::InvalidInput,
                format!("\"{handle}\" is not a port of instance \"{id}\""),
            ));
        }
        if *port == 0 {
            return Err(Error::new(
                Code::InvalidInput,
                "port 0 asks the kernel to choose, which cannot be written down",
            ));
        }
        if others.contains(port) {
            return Err(Error::new(
                Code::Conflict,
                format!("port {port} is already held by another instance"),
            )
            .with_hint(crate::hints::PORT_HELD_BY_INSTANCE));
        }
        // Unchanged is not a move, so it is not probed: this instance's own
        // container is bound to it, and asking the kernel would say "taken".
        if !mine.contains(port) && !probe(*port) {
            return Err(Error::new(
                Code::Conflict,
                format!("port {port} is in use on this machine"),
            )
            .with_hint(crate::hints::PORT_IN_USE));
        }
        planned.insert(handle.clone(), *port);
    }

    // Two handles on one number. Reachable by patching `console` to whatever
    // `main` already holds, which passes every check above — `main` is this
    // instance's own port, so it is neither another instance's nor probed.
    let mut seen = std::collections::BTreeSet::new();
    for (handle, port) in &planned {
        if !seen.insert(*port) {
            return Err(Error::new(
                Code::Conflict,
                format!("port {port} would be published twice, once as \"{handle}\""),
            ));
        }
    }

    Ok(planned)
}

/// Write an instance's settings and rebuild its container with them.
///
/// The rebuild is the point. `instance_restart` restarts the container that is
/// already there, which keeps the environment it was created with — so a
/// setting saved and then "restarted" appears to have been applied and has not.
/// This regenerates the compose file and forces a recreate, which is the only
/// sequence where the new value actually reaches the process.
///
/// Ports come through here rather than through a command of their own, and that
/// is a deliberate exception to the rule stated on `check_instance_patch`. The
/// rule is about two *controls* for one field; this is one control, on one
/// sheet, behind one confirmation. Split into two commands, a user who changed
/// a password and a port would have their container stopped and recreated
/// twice, and the second failure would land on a container the first had
/// already rebuilt.
#[tauri::command]
pub async fn instance_apply_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    patch: std::collections::BTreeMap<String, String>,
    ports: Option<std::collections::BTreeMap<String, u16>>,
) -> Result<String> {
    let (root, _busy) = state.instance_op(&id)?;
    let instance = crate::ops::instance_of(&root, &id)?;
    let manifest = instance_manifest(&root, &instance)?;
    check_instance_patch(&id, &manifest.settings, &patch)?;

    // Planned before anything is written, so a refused port does not leave the
    // settings half applied.
    let ports = match ports.filter(|p| !p.is_empty()) {
        Some(patch) => Some(planned_ports(
            &id,
            &manifest,
            &instance,
            &crate::instances::Table::load(&root)?,
            &patch,
            &crate::ports::is_free,
        )?),
        None => None,
    };

    let operation_id = events::next_operation_id("instance-settings");
    app_events::emit(&app, "instance:enabling", SubjectEvent::service(&id));

    let outcome = async {
        let mut table = crate::instances::Table::load(&root)?;
        let row = table
            .instances
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| Error::not_found(format!("instance {id}")))?;

        for (key, value) in &patch {
            let setting = manifest
                .settings
                .iter()
                .find(|s| &s.key == key)
                .expect("check_instance_patch accepted this key");

            if !setting.is_secret() {
                row.settings.insert(key.clone(), value.clone());
                continue;
            }

            // An adopted instance can reach here with no reference: the
            // handover carries a service over without inventing keystore
            // entries for settings nobody has changed yet.
            let reference = row
                .secret_refs
                .entry(key.clone())
                .or_insert_with(|| crate::secrets::reference_for(&format!("{id}/{key}"), &root))
                .clone();
            let entry = crate::secrets::entry_of(&reference).ok_or_else(|| {
                Error::new(
                    Code::InvalidInput,
                    format!("{key} has a keystore reference that names no entry: {reference}"),
                )
            })?;

            // The value into the keystore before the table records where it
            // went — the same order `secret_move` writes in, for the same
            // reason. The other way round points the table at an entry that
            // failed to take the password, and the fallback quietly serves the
            // manifest default in its place.
            crate::secrets::write(entry, value)?;
        }

        if let Some(planned) = &ports {
            row.ports = planned.clone();
        }
        table.save(&root)?;

        // Recreate, not just up. Without it compose recreates only when it
        // sees the compose file change. A setting that lands in a rendered
        // config file the container mounts leaves the compose file identical,
        // and the old container would be left running with the old value.
        crate::ops::instance_up(
            &app_events::sink(&app),
            &root,
            &id,
            &operation_id,
            "instance:enabled",
            true,
        )
        .await
    }
    .await;

    if let Err(e) = &outcome {
        app_events::emit(
            &app,
            "instance:error",
            SubjectEvent::service(&id).error(e.message.clone()),
        );
    }
    outcome.map(|_| operation_id)
}

/// Start an instance — creating its container when an enable never finished.
/// The decision is [`crate::ops::instance_lifecycle`]'s, shared with the MCP
/// server's `stackvo_service_start`.
#[tauri::command]
pub async fn instance_start(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<()> {
    let (root, _busy) = state.instance_op(&id)?;
    crate::ops::instance_lifecycle(&app_events::sink(&app), &root, &id, events::START).await
}

#[tauri::command]
pub async fn instance_stop(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<()> {
    let (root, _busy) = state.instance_op(&id)?;
    crate::ops::instance_lifecycle(&app_events::sink(&app), &root, &id, events::STOP).await
}

#[tauri::command]
pub async fn instance_restart(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<()> {
    let (root, _busy) = state.instance_op(&id)?;
    crate::ops::instance_lifecycle(&app_events::sink(&app), &root, &id, events::RESTART).await
}

/// Switch an instance on: write it down, regenerate, bring its profile up.
///
/// The order is the same one `service_enable` uses and for the same reason —
/// the compose file has to describe the container before compose is asked to
/// start it.
#[tauri::command]
pub async fn instance_enable(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<String> {
    let (root, _busy) = state.instance_op(&id)?;
    let instance = crate::ops::instance_of(&root, &id)?;
    let operation_id = events::next_operation_id("enable");

    app_events::emit(&app, "instance:enabling", SubjectEvent::service(&id));

    let outcome = async {
        let mut table = crate::instances::Table::load(&root)?;
        if let Some(row) = table.instances.iter_mut().find(|i| i.id == id) {
            row.enabled = true;
        }
        table.save(&root)?;

        crate::ops::instance_up(
            &app_events::sink(&app),
            &root,
            &id,
            &operation_id,
            "instance:enabled",
            false,
        )
        .await
    }
    .await;

    if let Err(e) = &outcome {
        app_events::emit(
            &app,
            "instance:error",
            SubjectEvent::service(&id).error(e.message.clone()),
        );
        // The flag was written before the work, because the generator reads
        // it; the work failed, so the flag is undone. Without this a pull that
        // timed out left the table saying "on" with no container behind it,
        // and the row then offered a Start that could only fail. Only when
        // this call is what switched it on: an enable of an instance that was
        // already on has nothing to undo.
        //
        // Compose may have got as far as creating the container before the
        // start failed (a port in use, say). It goes, the same way `disable`
        // takes it: once the flag is off the next regenerate writes it out of
        // the compose file, and a container nothing describes is nobody's.
        // The named volume stays, as it does on disable.
        if !instance.enabled {
            let _ = engine::stop_container(&id).await;
            let _ = engine::remove_container(&id).await;
            let undone = async {
                let mut table = crate::instances::Table::load(&root)?;
                if let Some(row) = table.instances.iter_mut().find(|i| i.id == id) {
                    row.enabled = false;
                }
                table.save(&root)?;
                generate(&app, &root, &operation_id, "projects_and_services").await
            }
            .await;
            if let Err(e) = undone {
                tracing::warn!(instance = %id, error = %e.message, "enable not rolled back");
            }
        }
    }
    // The name has to resolve while the service is on and stop resolving when
    // it is not. Keyed on the SERVICE rather than the instance because a
    // service with a domain declares `instancing.multiple: false` — there is
    // exactly one instance of it, and per-instance subdomains are a separate,
    // smaller job.
    if outcome.is_ok() {
        if let Err(e) = hosts::sync_service_host(&root, &instance.service, true).await {
            tracing::warn!(instance = %id, error = %e.message, "hosts entry not updated");
        }
    }

    outcome.map(|_| operation_id)
}

/// Switch an instance off. **Nothing is deleted**.
///
/// `service_disable` removes the container, the image and the named volumes,
/// and in a single-version world that was right: "off" should be a state rather
/// than a label. It stops being right per version. Somebody switching MySQL 8.0
/// off to try 9.4 wants 8.0's rows when they switch back, and a disable that
/// took the datadir with it would be the most expensive way to learn that.
///
/// Deleting now lives behind `instance_remove` and `market_uninstall`, where
/// the word on the button matches what happens.
#[tauri::command]
pub async fn instance_disable(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<String> {
    let (root, _busy) = state.instance_op(&id)?;
    let instance = crate::ops::instance_of(&root, &id)?;
    let operation_id = events::next_operation_id("disable");

    app_events::emit(&app, "instance:disabling", SubjectEvent::service(&id));

    let outcome = async {
        // The hosts entry first, and it is allowed to fail the whole thing: it
        // needs a password, and a cancelled prompt must leave everything intact
        // rather than half-undone.
        hosts::sync_service_host(&root, &instance.service, false).await?;

        // Stop and remove the container — but only the container. The next
        // regenerate writes it out of the compose file, so leaving it running
        // would make it nobody's responsibility while it still held its name.
        let _ = engine::stop_container(&id).await;
        let _ = engine::remove_container(&id).await;

        let mut table = crate::instances::Table::load(&root)?;
        if let Some(row) = table.instances.iter_mut().find(|i| i.id == id) {
            row.enabled = false;
        }
        table.save(&root)?;

        generate(&app, &root, &operation_id, "projects_and_services").await
    }
    .await;

    match &outcome {
        Ok(()) => app_events::emit(
            &app,
            "instance:disabled",
            SubjectEvent::service(&id).running(false),
        ),
        Err(e) => app_events::emit(
            &app,
            "instance:error",
            SubjectEvent::service(&id).error(e.message.clone()),
        ),
    }

    outcome.map(|_| operation_id)
}

/// Move the pre-package name to another instance of the same service.
#[tauri::command]
pub async fn instance_promote(state: State<'_, AppState>, id: String) -> Result<()> {
    let root = state.root()?;
    let mut table = crate::instances::Table::load(&root)?;
    table.promote(&id)?;
    table.save(&root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instance_patch_cannot_reach_past_its_own_manifest() {
        let setting = |key: &str, kind: &str| crate::pkg::Setting {
            key: key.into(),
            kind: kind.into(),
            default: None,
            required: false,
            options: Vec::new(),
            capability: None,
            label: std::collections::BTreeMap::new(),
        };
        let declared = [
            setting("DATABASE", "string"),
            setting("ROOT_PASSWORD", "secret"),
        ];
        let patch = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };

        assert!(
            check_instance_patch("mysql-8-0", &declared, &patch(&[("DATABASE", "shop")])).is_ok()
        );

        // The fields that are not settings. Each has its own command, and a
        // sheet that could write them here would be a second control for a
        // state something else owns — `primary` above all, which decides which
        // instance answers to the bare service name.
        for key in [
            "enabled",
            "primary",
            "version",
            "ports",
            "SERVICE_MYSQL_DATABASE",
        ] {
            assert!(
                check_instance_patch("mysql-8-0", &declared, &patch(&[(key, "x")])).is_err(),
                "{key} should be refused"
            );
        }

        // The read masks secrets, so a form that returns what it was handed
        // would save the mask as the password and lock MySQL out of its own
        // database.
        assert!(check_instance_patch(
            "mysql-8-0",
            &declared,
            &patch(&[("ROOT_PASSWORD", crate::config::MASK)])
        )
        .is_err());

        // A setting the package says the service cannot start without. No
        // package in the catalogue marks one today, which is precisely why
        // this is pinned here: emptying it used to be written, committed and
        // applied, and the container came back up refusing to boot while the
        // form that did it reported success.
        let mut needed = setting("MASTER_KEY", "string");
        needed.required = true;
        let with_required = [needed];

        assert!(check_instance_patch(
            "meilisearch-1-0",
            &with_required,
            &patch(&[("MASTER_KEY", "")])
        )
        .is_err());
        // Trimmed: one space satisfies every check that asks whether a string
        // is empty and none of the ones the service makes of it.
        assert!(check_instance_patch(
            "meilisearch-1-0",
            &with_required,
            &patch(&[("MASTER_KEY", "   ")])
        )
        .is_err());
        assert!(check_instance_patch(
            "meilisearch-1-0",
            &with_required,
            &patch(&[("MASTER_KEY", "a-real-key")])
        )
        .is_ok());

        // And an optional one is still allowed to be emptied — the refusal is
        // about what the manifest declared, not about empty strings.
        assert!(check_instance_patch("mysql-8-0", &declared, &patch(&[("DATABASE", "")])).is_ok());
    }

    /// Changing a port, which until now could not be done from the app at all:
    /// `instance_create` allocated one and nothing afterwards could move it, so
    /// a taken 3306 meant editing `instances.json` by hand.
    #[test]
    fn a_port_may_move_but_not_onto_one_that_is_taken() {
        // Built through serde rather than by naming every field: these are the
        // shapes the boundary actually parses, and a literal would have to be
        // updated by hand every time one of them grows a field.
        let instance = |id: &str, ports: serde_json::Value| -> crate::instances::Instance {
            serde_json::from_value(serde_json::json!({
                "id": id,
                "service": id.split('-').next().unwrap(),
                "version": "1",
                "package": { "source": "official", "sha256": "", "installedAt": "" },
                "enabled": true,
                "primary": true,
                "ports": ports,
            }))
            .unwrap()
        };

        let manifest: crate::pkg::Manifest = serde_json::from_value(serde_json::json!({
            "apiVersion": "stackvo.dev/package/v1",
            "service": "minio",
            "version": "1",
            "image": { "repository": "minio/minio", "tag": "1" },
            "instancing": { "multiple": true },
            "ports": [
                { "name": "main", "container": 9000, "preferred": 9000, "primary": true },
                { "name": "console", "container": 9001, "preferred": 9001 },
            ],
            "compose": { "file": "compose.yml.tpl", "sha256": "0".repeat(64) },
            "support": { "status": "supported" },
        }))
        .unwrap();

        let mine = instance(
            "minio-1",
            serde_json::json!({ "main": 9000, "console": 9001 }),
        );
        let table = crate::instances::Table {
            instances: vec![
                mine.clone(),
                instance("mysql-8-0", serde_json::json!({ "main": 3306 })),
            ],
            ..Default::default()
        };
        let patch = |pairs: &[(&str, u16)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect::<BTreeMap<_, _>>()
        };
        let free = |_: u16| true;
        let taken = |_: u16| false;
        let plan = |patch: &BTreeMap<String, u16>, probe: &dyn Fn(u16) -> bool| {
            planned_ports("minio-1", &manifest, &mine, &table, patch, probe)
        };

        // The ordinary move: a free number, and the untouched handle keeps what
        // it had rather than being dropped from the map.
        let moved = plan(&patch(&[("main", 9500)]), &free).unwrap();
        assert_eq!(moved.get("main"), Some(&9500));
        assert_eq!(moved.get("console"), Some(&9001));

        // A handle this package does not declare. Same rule as an undeclared
        // setting key: this writes to instances.json and restarts a container.
        assert!(plan(&patch(&[("grpc", 9500)]), &free).is_err());
        assert!(plan(&patch(&[("main", 0)]), &free).is_err());

        // Another instance's port. The table is the record of that, and two
        // instances on one number is a compose file that fails to come up with
        // a message about neither of them.
        assert!(plan(&patch(&[("main", 3306)]), &free).is_err());

        // Taken on the machine by something that is not StackVo at all.
        assert!(plan(&patch(&[("main", 9500)]), &taken).is_err());

        // Its own port, unchanged, is never probed — the instance's container
        // is bound to it, so asking the kernel would refuse a patch that does
        // not touch it. This one moves `console` while `main` stays put, with
        // every probe answering "taken".
        assert!(plan(&patch(&[("console", 9001)]), &taken).is_ok());

        // Both handles onto one number. It passes every check above — 9000 is
        // this instance's own port, so it is neither another instance's nor
        // probed — and would publish the same port twice.
        assert!(plan(&patch(&[("console", 9000)]), &free).is_err());
    }
}
