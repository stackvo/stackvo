use super::*;

// -------------------------------------------------------------- worktrees (N)
//
// The commands are thin, as everything in this file is: the derivations, the
// git calls and the record live in `crate::worktree`, the database work in
// `crate::db`, and what is left here is argument checking, the order the steps
// run in, and the rollback when one of them fails.

/// What a project can say about worktrees before anybody opens a dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSupport {
    pub git_available: bool,
    /// Is this project's directory a git repository at all?
    pub repository: bool,
    /// Is it itself a linked worktree, as git sees it?
    pub linked: bool,
    /// This app's own record, when the project is a worktree it created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<crate::worktree::Record>,
    /// Whether this worktree reaches its database with a login of its own.
    ///
    /// The one fact that decides whether "this branch has its own database"
    /// also means "this branch cannot reach the parent's". `false` is a real
    /// answer and not a missing one — on PostgreSQL and MongoDB it is the only
    /// answer there is — so it is reported rather than implied. `false` for a
    /// project that is not a worktree at all.
    pub isolated: bool,
    /// The flags that would give an assistant this worktree and nothing else.
    ///
    /// Rendered from a [`crate::grant::Grant`] rather than assembled on screen,
    /// so what a person copies is the sentence the server enforces — the same
    /// rule `agents_install` follows. Empty for a project that is not a
    /// worktree. Carries `--for` only while there is time left on the sandbox:
    /// a registration handed out after the expiry would be one that grants
    /// nothing and says nothing about why.
    pub grant_args: Vec<String>,
    /// What this worktree's container is actually given, when it is one.
    ///
    /// Beside the record rather than derived in the pane, because half of it is
    /// not in the record at all: the database credentials are computed from the
    /// instance on every render. This is the only place the connection a branch
    /// is running on can be seen, and the password in it is masked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_env: Option<std::collections::BTreeMap<String, String>>,
    /// The domain a new worktree's hostname would be built under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_branch: Option<String>,
    pub branches: Vec<WorktreeBranch>,
    /// The database instances a worktree could be given a database on.
    pub instances: Vec<crate::db::DbInstance>,
    /// Why worktrees are unavailable here, when they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The worktrees of this project that this app knows about.
    pub worktrees: Vec<WorktreeRow>,
    /// What a branch's own hostname breaks, when this project is a worktree.
    ///
    /// Sanctum ties a session to a list of hostnames and Passport keeps its
    /// signing key in a gitignored file — so a branch environment signs people
    /// out with a 419 and answers token requests with a stack trace, and
    /// nothing on screen says why. `None` for a project that is not a worktree.
    /// See [`crate::worktree::Auth`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<crate::worktree::Auth>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeBranch {
    pub name: String,
    /// Already checked out somewhere — git allows a branch in one working tree
    /// at a time, so this is the difference between an option and a refusal.
    pub checked_out: bool,
    pub current: bool,
}

/// A recorded worktree, with what is true of it right now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRow {
    #[serde(flatten)]
    pub record: crate::worktree::Record,
    /// Is the directory still there?
    pub exists: bool,
    /// Uncommitted work that a removal would discard. `None` when git could not
    /// say — the third answer `crate::git::is_ignored` also gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// The project is registered here but git no longer has a worktree at that
    /// path — usually because somebody deleted the folder by hand.
    pub orphaned: bool,
    /// Whether this branch reaches its database with a login of its own.
    ///
    /// Derived from whether a login is held for it rather than stored on the
    /// record, so there is one source of truth: the file that holds the
    /// password is the file that decides the answer. `false` means the branch
    /// uses the instance's shared account and can therefore reach the parent's
    /// data — which is a true thing the screen has to be able to say, because
    /// on PostgreSQL and MongoDB it is the only answer there is.
    pub isolated: bool,
    /// Whether its time has passed. `false` for a worktree with no expiry,
    /// which is every worktree somebody made for themselves.
    pub expired: bool,
    /// Whole minutes left, for one with an expiry. `Some(0)` is "over", `None`
    /// is "no expiry" — two answers, not one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_minutes: Option<u32>,
}

/// The rows for a set of records, with what git says about each.
fn worktree_rows(root: &std::path::Path, records: &[crate::worktree::Record]) -> Vec<WorktreeRow> {
    // Read once for the whole list rather than once a row: it is one small
    // file, and a per-row read would open it as many times as there are
    // branches to answer the same question. The clock is read once for the same
    // reason, and for a second one that matters more: a list whose rows were
    // each judged against their own `now` could report two of them on either
    // side of the same second.
    let logins = crate::worktree::logins(root);
    let now = crate::audit::now_rfc3339();

    records
        .iter()
        .map(|record| {
            let dir = std::path::PathBuf::from(&record.path);
            let exists = dir.is_dir();
            WorktreeRow {
                isolated: logins.contains_key(&record.name),
                expired: crate::worktree::expired_at(record, &now),
                remaining_minutes: crate::worktree::remaining_minutes_at(record, &now),
                record: record.clone(),
                exists,
                dirty: exists.then(|| crate::worktree::is_dirty(&dir)).flatten(),
                // git's registration outlives the directory, so "the folder is
                // gone" and "git has forgotten it" are different states and the
                // repair for each is different. `||` short-circuits, which is
                // load-bearing: asking git about a directory that is not there
                // is a subprocess for a question already answered.
                orphaned: !exists || !crate::worktree::is_repository(&dir),
            }
        })
        .collect()
}

/// Can this project have worktrees, and what does git already have?
#[tauri::command]
pub async fn worktree_support(state: State<'_, AppState>, name: String) -> Result<WorktreeSupport> {
    let root = state.root()?;
    let (dir, manifest) = crate::workspace::project_with_manifest(&root, &name)?;

    let table = crate::worktree::Table::load(&root)?;
    let record = table.get(&name).cloned();
    let children: Vec<crate::worktree::Record> = table.of_parent(&name).cloned().collect();

    let git_available = crate::git::available();
    let repository = git_available && crate::worktree::is_repository(&dir);
    let linked = repository && crate::worktree::is_linked_worktree(&dir);

    // The branches that are already checked out somewhere, by name. git will
    // refuse a second checkout of one, and a dialog that offered it anyway
    // would fail at the last step of a flow the user had already committed to.
    let taken: std::collections::BTreeSet<String> = if repository {
        crate::worktree::checkouts(&dir)
            .into_iter()
            .filter_map(|c| c.branch)
            .collect()
    } else {
        std::collections::BTreeSet::new()
    };
    let current = repository
        .then(|| crate::worktree::current_branch(&dir))
        .flatten();

    let branches = if repository {
        crate::worktree::branches(&dir)
            .into_iter()
            .map(|branch| WorktreeBranch {
                checked_out: taken.contains(&branch),
                current: Some(&branch) == current.as_ref(),
                name: branch,
            })
            .collect()
    } else {
        Vec::new()
    };

    // Stopped instances included, and marked. "Why is the list empty" is a
    // worse question than "why is that one greyed out", and the second has an
    // answer on the row itself.
    let instances = crate::db::instances(&root).await.unwrap_or_default();

    let reason = if !git_available {
        Some("git is not installed on this machine.".to_string())
    } else if !repository {
        Some(format!(
            "{name} is not a git repository, so there are no branches to give an environment to."
        ))
    } else if linked {
        Some(format!(
            "{name} is itself a worktree. Create the next one from the project it came from."
        ))
    } else if manifest.domain.is_none() {
        Some(format!(
            "{name} has no `domain` in its manifest, and a worktree's hostname is built under it."
        ))
    } else {
        None
    };

    let effective_env = record
        .as_ref()
        .map(|record| masked_worktree_env(crate::worktree::env_for(&root, record)));

    // What a hostname of its own breaks for Sanctum and Passport. Beside the
    // environment rather than inside it, because half of it is not a variable
    // at all: a missing signing key is a file, and the repair is a command.
    let auth = record
        .as_ref()
        .map(|record| crate::worktree::auth_for(&root, record));

    Ok(WorktreeSupport {
        git_available,
        repository,
        linked,
        isolated: record
            .as_ref()
            .is_some_and(|r| crate::worktree::login_of(&root, &r.name).is_some()),
        // Nothing for a sandbox whose time has passed. `remaining_minutes` is
        // `Some(0)` there, which would render *no* `--for` at all and so hand
        // out an unlimited grant — the exact opposite of what the expiry says.
        grant_args: record
            .as_ref()
            .filter(|r| !crate::worktree::expired(r))
            .map(|r| crate::worktree::grant_for(r, crate::worktree::remaining_minutes(r)).to_args())
            .unwrap_or_default(),
        record,
        effective_env,
        domain: manifest.domain.clone(),
        current_branch: current,
        branches,
        instances,
        reason,
        auth,
        worktrees: worktree_rows(&root, &children),
    })
}

/// Every worktree in the workspace.
///
/// A separate command from `worktree_support` even though the support payload
/// carries one project's children, because the two answer different questions:
/// this one is what the projects list needs to say "branch of shop" on a row,
/// and asking it per project would be one command per row.
#[tauri::command]
pub fn worktree_list(state: State<'_, AppState>) -> Result<Vec<WorktreeRow>> {
    let root = state.root()?;
    Ok(worktree_rows(
        &root,
        &crate::worktree::Table::load(&root)?.worktrees,
    ))
}

/// What creating this worktree would do. No side effects.
#[tauri::command]
pub async fn worktree_plan(
    state: State<'_, AppState>,
    name: String,
    branch: String,
    options: Option<serde_json::Value>,
) -> Result<crate::worktree::WorktreePlan> {
    let root = state.root()?;
    crate::worktree::plan_worktree(
        &root,
        &name,
        &crate::worktree::WorktreeRequest::read(branch, options),
    )
    .await
}

/// Give a branch an environment of its own.
///
/// The order of the steps is the design. git first, because it is the only one
/// that can fail for a reason nobody can predict from the plan; the manifest
/// second, so the directory is a project before anything looks for it; the
/// database third, because it is the slowest and the one whose failure should
/// not cost the checkout; the record last, so a half-built worktree is never
/// recorded as a built one.
///
/// Every step that fails rolls back the ones before it, which for this feature
/// means removing the checkout git made. A worktree half created is worse than
/// none: it is a directory that looks like a project, holds a branch git will
/// not check out anywhere else, and has nothing to remove it with.
#[tauri::command]
pub async fn worktree_create(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    branch: String,
    options: Option<serde_json::Value>,
) -> Result<String> {
    let root = state.root()?;
    let request = crate::worktree::WorktreeRequest::read(branch, options);
    let plan = crate::worktree::plan_worktree(&root, &name, &request).await?;

    // The plan's own sentence, with no hint attached. Each of these already
    // names the branch, the hostname or the directory that caused it and says
    // what to do about it — "tick create the branch to make one" is the whole
    // guidance, and a catalogued hint underneath would either repeat it or
    // contradict it, because one hint cannot be right for eleven refusals.
    if let Some(why) = plan.refused {
        return Err(Error::new(Code::Conflict, why));
    }

    let parent_dir = workspace::project_dir(&root, &name)?;
    let worktree = std::path::PathBuf::from(&plan.path);
    // Held on the *new* project, not the parent: the parent stays startable,
    // buildable and editable while a branch of it is being checked out, and the
    // one thing that must not happen twice is two creations of one name.
    let _busy = state.inflight.acquire(format!("project:{}", plan.name))?;

    let operation_id = events::next_operation_id("worktree");
    app_events::emit(&app, "project:creating", SubjectEvent::project(&plan.name));

    // Owned rather than borrowing, and `Clone`, because `copy_database` takes
    // the callback by value and drives it across await points on another task —
    // the same shape `db_operation` builds for the same reason.
    let progress = {
        let app = app.clone();
        let id = operation_id.clone();
        let subject = plan.name.clone();
        move |line: String| {
            app_events::emit(
                &app,
                "scaffold:progress",
                serde_json::json!({
                    "operationId": id, "subject": subject, "line": line,
                }),
            );
        }
    };

    let mut created_database: Option<(String, String)> = None;
    let mut created_login: Option<(String, String)> = None;

    let outcome = async {
        // ---- 1. the checkout ---------------------------------------------
        runner::run_operation(
            &app_events::sink(&app),
            runner::Operation {
                operation_id: &operation_id,
                subject: &plan.name,
                // The scaffold events, as `project_clone` uses: this is the
                // same step of the same flow — put code in a directory — and
                // the console already subscribes to them.
                progress_event: "scaffold:progress",
                finished_event: "scaffold:done",
                program: "git",
                args: &crate::worktree::add_args(&worktree, &plan.branch, plan.new_branch),
                cwd: &parent_dir,
                env: &crate::git::CLONE_ENV,
            },
        )
        .await?;

        // ---- 2. the manifest ---------------------------------------------
        //
        // Two cases, and the difference is whether the branch carries a
        // manifest of its own. With one, the file is the branch's and must not
        // be touched, so identity goes into the machine-local overlay beside
        // it. Without one, there is nothing to conflict with and a full
        // manifest derived from the parent's is written — which is what makes
        // this work on a repository that has not adopted StackVo on that
        // branch yet.
        if worktree.join(manifest::FILE).is_file() {
            manifest::write_local(
                &worktree,
                &plan.name,
                &crate::worktree::local_overlay(&plan.name, &plan.domain),
            )?;
            if crate::worktree::exclude_local_file(&worktree) {
                progress(format!(
                    "{} added to the repository's local exclude list",
                    manifest::LOCAL_FILE
                ));
            }
        } else {
            let mut derived =
                manifest::read_committed(&parent_dir.join(manifest::FILE), &plan.name)?;
            derived.name = plan.name.clone();
            derived.domain = Some(plan.domain.clone());
            // The parent's extra hostnames are the parent's. A worktree that
            // inherited them would claim the same names and take the routes.
            derived.aliases.clear();
            derived.lan_share = false;
            manifest::write(&worktree.join(manifest::FILE), &derived)?;
            progress(format!(
                "{} has no {}, so one was written from {name}'s",
                plan.branch,
                manifest::FILE
            ));
        }

        // ---- 3. the database ---------------------------------------------
        if let Some(database) = &plan.database {
            let fresh = crate::db::create_database(
                &root,
                &database.instance,
                &database.name,
                database.source.as_deref(),
            )
            .await?;
            if fresh {
                created_database = Some((database.instance.clone(), database.name.clone()));
                progress(format!(
                    "created {} on {}",
                    database.name, database.instance
                ));
            }

            if let Some(source) = &database.source {
                crate::db::copy_database(
                    &root,
                    &database.instance,
                    source,
                    &database.name,
                    progress.clone(),
                )
                .await?;
            }

            // ---- 3b. a login that reaches only it -------------------------
            //
            // After the copy, not before: on MySQL the grant covers tables that
            // do not exist yet, so the order is not load-bearing there — but it
            // is the order the next engine will need, and doing it here means
            // the account is made against a database that is already whole.
            //
            // A failure is reported and not fatal, which is the one judgement
            // call in this step. Refusing to create the worktree because the
            // server would not make an account would take a feature that works
            // today away from anybody whose database user cannot GRANT. What
            // must not happen is the app implying an isolation it did not get,
            // and that is handled by saying which login the branch has rather
            // than by assuming.
            match crate::db::create_scoped_user(&root, &database.instance, &database.name).await {
                Ok(Some(scoped)) => {
                    created_login = Some((database.instance.clone(), scoped.user.clone()));
                    crate::worktree::remember_login(
                        &root,
                        &plan.name,
                        crate::worktree::Login {
                            instance: database.instance.clone(),
                            user: scoped.user.clone(),
                            password: scoped.password,
                        },
                    )?;
                    progress(format!(
                        "{} reaches {} with its own login and cannot read another database on {}",
                        plan.name, database.name, database.instance
                    ));
                }
                Ok(None) => progress(format!(
                    "{} shares {}'s login, so it can reach every database on it — \
                     a login of its own is arranged on MySQL and MariaDB only",
                    plan.name, database.instance
                )),
                Err(e) => {
                    tracing::warn!(
                        worktree = %plan.name, error = %e.message,
                        "no login of its own could be created; the shared one is used"
                    );
                    progress(format!(
                        "{} could not be given a login of its own ({}), so it shares {}'s",
                        plan.name, e.message, database.instance
                    ));
                }
            }
        }

        // ---- 4. the record ------------------------------------------------
        let mut table = crate::worktree::Table::load(&root)?;
        table.insert(crate::worktree::Record {
            name: plan.name.clone(),
            parent: name.clone(),
            branch: plan.branch.clone(),
            domain: plan.domain.clone(),
            path: worktree.display().to_string(),
            database: plan.database.as_ref().map(|d| crate::worktree::Database {
                instance: d.instance.clone(),
                name: d.name.clone(),
                seeded_from: d.source.clone(),
            }),
            env: std::collections::BTreeMap::new(),
            created_at: crate::snapshot::now_rfc3339(),
            // Recomputed here rather than taken from the plan: the plan may
            // have been made minutes ago on a screen somebody was reading, and
            // an environment wanted for two hours should get two hours from
            // when it was built.
            expires_at: request.minutes().map(crate::worktree::expiry_in),
        })?;
        table.save(&root)?;

        // ---- 5. the stack -------------------------------------------------
        //
        // The generate first, then the overlay, and that order is not
        // interchangeable: `site::entries` only emits a block for a project
        // that has a *compose service*, and the worktree gains one in the file
        // this generate writes. Rendering the overlay first would produce one
        // with the branch's database credentials missing from it.
        //
        // `runner` re-renders the overlay before every compose command anyway,
        // so the wrong order would not have broken anything a user could see —
        // it would have written a stale file that the next `up` silently
        // corrected, which is the kind of thing that stays wrong for years.
        generate(&app, &root, &operation_id, "projects").await?;
        crate::site::sync(&root);
        Ok::<(), Error>(())
    }
    .await;

    match &outcome {
        Ok(()) => {
            crate::audit::record_with(
                "worktree_create",
                &plan.name,
                crate::audit::Outcome::Ok,
                Some(format!("branch {} of {name}", plan.branch)),
            );
            app_events::emit(&app, "project:created", SubjectEvent::project(&plan.name));
        }
        Err(e) => {
            rollback_worktree(
                &root,
                &parent_dir,
                &worktree,
                &plan.name,
                &created_database,
                &created_login,
            )
            .await;
            app_events::emit(
                &app,
                "project:error",
                SubjectEvent::project(&plan.name).error(e.message.clone()),
            );
        }
    }

    // The two the rest of the machine shares, on success only — the same pair
    // and the same reasoning as `project_create`.
    if outcome.is_ok() {
        if let Ok(m) = manifest::read(&worktree.join(manifest::FILE), &plan.name) {
            sync_project_host(&app, &m).await;
        }
        sync_certificate(&app, &state, &root).await;
    }

    outcome.map(|_| operation_id)
}

/// Undo as much of a failed creation as can be undone, and say what could not.
///
/// Best effort, and loud about it. Every step here is one whose failure is
/// survivable — a directory left behind, a database left empty — and none is
/// worth turning a failed create into an error about the cleanup instead of
/// about the cause.
async fn rollback_worktree(
    root: &std::path::Path,
    parent_dir: &std::path::Path,
    worktree: &std::path::Path,
    name: &str,
    database: &Option<(String, String)>,
    login: &Option<(String, String)>,
) {
    // The record first: a record pointing at a directory being removed is the
    // one piece of state another command could read mid-rollback.
    let mut table = crate::worktree::Table::load(root).unwrap_or_default();
    if table.remove(name).is_some() {
        let _ = table.save(root);
    }

    // Only an account this creation made, for the same reason only a database
    // this creation made is dropped. The stored password goes with it — a
    // credential kept for an account that no longer exists is a secret in a
    // file for nothing.
    crate::worktree::forget_login(root, name);
    if let Some((instance, user)) = login {
        if let Err(e) = crate::db::drop_scoped_user(root, instance, user).await {
            tracing::warn!(
                %user, error = %e.message,
                "the worktree's own database account could not be dropped and is still there"
            );
        }
    }

    // Only a database this creation made. One that was already there belongs to
    // whatever put it there, and dropping it would be this app deleting data on
    // the way out of a failure.
    if let Some((instance, database)) = database {
        match crate::db::drop_database(root, instance, database).await {
            Ok(true) => tracing::info!(%database, "the worktree's new database was dropped"),
            Ok(false) => {}
            Err(e) => tracing::warn!(
                %database, error = %e.message,
                "the worktree's new database could not be dropped and is still there"
            ),
        }
    }

    if worktree.is_dir() {
        // `--force`, because the checkout git just made is untouched work by
        // definition: nobody has had the chance to edit it between the failure
        // and here, and without the flag git refuses over the very files it
        // wrote itself.
        if let Err(e) = crate::worktree::remove(parent_dir, worktree, true) {
            tracing::warn!(
                path = %worktree.display(), error = %e.message,
                "the worktree directory could not be removed and is still there"
            );
        }
    }
    crate::worktree::prune(parent_dir);
}

/// Take a worktree away, and everything it was given.
///
/// Four things can go, and each is a separate decision the screen asks before
/// this runs: the checkout (always — a worktree without its directory is not a
/// thing), its uncommitted changes (`force`), its database (`dropDatabase`) and
/// its branch (`deleteBranch`).
///
/// The order is the reverse of creation, with one exception: the containers go
/// first. Docker holds the directory open through its bind mount, and on macOS
/// and Windows a `git worktree remove` while a container has the tree mounted
/// fails on files the container is writing.
#[tauri::command]
pub async fn worktree_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    options: Option<serde_json::Value>,
) -> Result<String> {
    let root = state.root()?;
    let options = options.unwrap_or(serde_json::Value::Null);
    let flag = |key: &str| options.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
    let (force, drop_database, delete_branch) =
        (flag("force"), flag("dropDatabase"), flag("deleteBranch"));

    let table = crate::worktree::Table::load(&root)?;
    let record = table
        .get(&name)
        .cloned()
        .ok_or_else(|| Error::not_found(format!("worktree {name}")))?;

    let _busy = state.inflight.acquire(format!("project:{name}"))?;
    let worktree = std::path::PathBuf::from(&record.path);
    let parent_dir = workspace::project_dir(&root, &record.parent)?;

    let manifest = manifest::read(&worktree.join(manifest::FILE), &name).ok();
    let operation_id = events::next_operation_id("worktree");
    app_events::emit(&app, "project:deleting", SubjectEvent::project(&name));

    let outcome = async {
        // ---- 1. what Docker holds -----------------------------------------
        remove_project_containers(&name).await;
        match engine::remove_project_images(&name).await {
            Ok(removed) if !removed.is_empty() => {
                tracing::info!(worktree = %name, images = ?removed, "worktree images removed")
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(worktree = %name, error = %e.message, "worktree images not removed")
            }
        }

        // ---- 2. the database ----------------------------------------------
        //
        // Before the checkout, because it is the step with a reason to refuse:
        // a database that will not drop should leave the worktree in place to
        // try again from, rather than leaving a database nothing points at.
        if drop_database {
            if let Some(database) = &record.database {
                match crate::db::drop_database(&root, &database.instance, &database.name).await {
                    Ok(true) => tracing::info!(database = %database.name, "worktree database dropped"),
                    Ok(false) => tracing::info!(database = %database.name, "there was no such database"),
                    Err(e) => return Err(e),
                }
            }
        }

        // ---- 2b. the login --------------------------------------------------
        //
        // Whatever was decided about the data. The account is this app's, not
        // the user's: keeping `drop_database` off means "leave my data alone",
        // not "leave an account behind that can reach it". And unlike the
        // database this cannot refuse in a way worth stopping for — an account
        // with nothing left to reach grants nothing — so a failure is logged
        // and the removal continues.
        if let Some(login) = crate::worktree::forget_login(&root, &record.name) {
            match crate::db::drop_scoped_user(&root, &login.instance, &login.user).await {
                Ok(true) => tracing::info!(user = %login.user, "the worktree's own account was dropped"),
                Ok(false) => {}
                Err(e) => tracing::warn!(
                    user = %login.user, error = %e.message,
                    "the worktree's own account could not be dropped and is still there"
                ),
            }
        }

        // ---- 3. the checkout -----------------------------------------------
        //
        // Through git while there is a repository to ask. There may not be: a
        // parent deleted before its worktrees leaves records whose branch and
        // registration have nowhere left to live, and refusing to clean those
        // up would make a deleted project into a permanent stuck row. So the
        // fallback removes the directory outright and says which of the two
        // happened, rather than reporting "git refused" for a repository that
        // is not there.
        let repository = crate::worktree::is_repository(&parent_dir);
        if repository {
            if worktree.is_dir() {
                crate::worktree::remove(&parent_dir, &worktree, force)?;
            }
            // Whether or not the directory was there: git's registration
            // outlives it, and a worktree somebody deleted by hand leaves one
            // behind that keeps its branch locked to a path that is gone.
            crate::worktree::prune(&parent_dir);

            if delete_branch && !crate::worktree::delete_branch(&parent_dir, &record.branch) {
                tracing::warn!(branch = %record.branch, "the branch was not deleted");
            }
        } else {
            tracing::warn!(
                parent = %record.parent,
                "the parent repository is gone; the worktree directory was removed \
                 directly and git has nothing left to prune"
            );
            if worktree.is_dir() {
                remove_project_dir(&worktree)
                    .await
                    .map_err(|e| Error::io("removing the worktree directory", e))?;
            }
        }

        // ---- 4. the record and what this app generated ---------------------
        let mut table = crate::worktree::Table::load(&root)?;
        table.remove(&name);
        table.save(&root)?;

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

        // The same order as creation, and for the mirror of the same reason:
        // the overlay is built from the services the generated compose file
        // lists, so it has to be rendered after the file that no longer lists
        // this one.
        generate(&app, &root, &operation_id, "projects").await?;
        crate::site::sync(&root);
        Ok(())
    }
    .await;

    match &outcome {
        Ok(()) => {
            crate::audit::record_with(
                "worktree_remove",
                &name,
                crate::audit::Outcome::Ok,
                Some(format!(
                    "branch {}{}{}",
                    record.branch,
                    if drop_database {
                        ", database dropped"
                    } else {
                        ""
                    },
                    if delete_branch {
                        ", branch deleted"
                    } else {
                        ""
                    }
                )),
            );
            app_events::emit(&app, "project:deleted", SubjectEvent::project(&name));
        }
        Err(e) => app_events::emit(
            &app,
            "project:error",
            SubjectEvent::project(&name).error(e.message.clone()),
        ),
    }

    if outcome.is_ok() {
        if let Some(manifest) = &manifest {
            drop_project_host(&app, manifest).await;
        }
        sync_certificate(&app, &state, &root).await;
    }

    outcome.map(|_| operation_id)
}

/// Give this worktree its own Passport signing keys.
///
/// ## Why this is a command and not a copy
///
/// Passport signs tokens with `storage/oauth-private.key`, and that file is in
/// `.gitignore` — so a fresh worktree does not have one and every token request
/// comes back as a stack trace about a missing file.
///
/// The obvious repair is to copy the parent's key across, and it is refused.
/// Copying a signing key into a second environment is the exact opposite of
/// what a worktree's database isolation exists for: the branch would be able to
/// mint tokens the place it branched from accepts. So this **generates a new
/// pair**, which is what a separate environment means.
///
/// ## And why it will not run twice
///
/// A key that is already there is left alone, and that is a refusal rather than
/// a no-op: `passport:keys` overwrites, and overwriting a key invalidates every
/// token issued under it. Somebody who really wants a new pair can say so in
/// the terminal, where the consequence is theirs.
#[tauri::command]
pub async fn worktree_passport_keys(state: State<'_, AppState>, name: String) -> Result<String> {
    let root = state.root()?;
    workspace::project_dir(&root, &name)?;

    let record = crate::worktree::Table::load(&root)?
        .worktrees
        .into_iter()
        .find(|r| r.name == name)
        .ok_or_else(|| {
            Error::new(
                Code::NotFound,
                format!("{name} is not a worktree this app created"),
            )
        })?;

    let auth = crate::worktree::auth_for(&root, &record);
    if auth.passport.is_none() {
        return Err(Error::new(
            Code::Conflict,
            format!("{name} does not have laravel/passport in its composer.lock"),
        ));
    }
    if !auth.passport_keys_missing {
        return Err(Error::new(
            Code::Conflict,
            format!(
                "{name} already has {} — regenerating it would invalidate every token issued under it",
                crate::worktree::PASSPORT_PRIVATE_KEY
            ),
        ));
    }

    // `docker exec` needs something to exec into, and Docker's own "No such
    // container" reads as a broken button rather than as a project that is not
    // running — the sentence `quick_command_run` already refuses with.
    let container = engine::container_name(&name);
    if !engine::inspect(&name)
        .await
        .map(|d| d.running)
        .unwrap_or(false)
    {
        return Err(Error::new(Code::Conflict, format!("{name} is not running"))
            .with_hint(crate::hints::START_PROJECT_FOR_COMMANDS));
    }

    let args: Vec<String> = [
        "exec",
        "-i",
        &container,
        "php",
        "artisan",
        "passport:keys",
        "--no-interaction",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let mut lines = Vec::new();
    let output = runner::stream("docker", &args, &root, |line| {
        lines.push(line.to_string());
    })
    .await?;

    crate::audit::record_with(
        "worktree_passport_keys",
        &name,
        crate::audit::Outcome::from(output.success),
        None,
    );

    if !output.success {
        return Err(Error::new(
            Code::Conflict,
            format!("passport:keys failed: {}", lines.join("\n")),
        ));
    }
    Ok(lines.join("\n"))
}

/// Set the environment variables one worktree's container is given.
///
/// A worktree's own file rather than the project's `.stackvo/site.json`, and
/// that is the whole reason this command exists: `site.json` is inside the
/// checkout, and on a worktree the checkout is a branch somebody else is
/// working on. Writing there would show up in their `git status`.
///
/// The database credentials are not settable here and are not in the answer as
/// something to edit — they are derived from the instance on every render, so a
/// copy stored here would be one that goes stale the day the password changes.
/// A variable of the same name typed here still wins, which is what makes it an
/// override rather than a locked field.
#[tauri::command]
pub async fn worktree_env_set(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    env: std::collections::BTreeMap<String, String>,
) -> Result<serde_json::Value> {
    let (root, _busy) = state.project_op(&name)?;

    for (key, value) in &env {
        crate::site::checked_key(key)?;
        crate::site::checked_value(value)?;
    }

    let mut table = crate::worktree::Table::load(&root)?;
    let record = table
        .worktrees
        .iter_mut()
        .find(|w| w.name == name)
        .ok_or_else(|| Error::not_found(format!("worktree {name}")))?;
    record.env = env;
    let record = record.clone();
    table.save(&root)?;

    let operation_id = events::next_operation_id("worktree");
    generate(&app, &root, &operation_id, "projects").await?;
    crate::site::sync(&root);
    app_events::emit(&app, "site:changed", serde_json::json!({ "project": name }));

    // What the container will actually be given, derived rather than echoed
    // back: the pane shows the database variables it did not type beside the
    // ones it did, which is the only place the credentials a branch is running
    // on are visible at all — with the password masked, as every other surface
    // in this app shows one. `env_reveal` is the command that exists for the
    // times somebody genuinely needs the value.
    Ok(serde_json::json!({
        "env": record.env,
        "effective": masked_worktree_env(crate::worktree::env_for(&root, &record)),
    }))
}

/// The derived environment with its one secret replaced.
///
/// Both places it appears: the variable itself and the copy inside
/// `DATABASE_URL`, which is the one that gets forgotten — the first version of
/// this masked `DB_PASSWORD` and shipped the same password one line below it.
///
/// The URL keeps its shape rather than being dropped, for the reason
/// `connect.rs` gives about its own mask: the string on screen has to still be
/// the string being described, or nobody can tell which host it names.
fn masked_worktree_env(
    env: std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    let password = env.get("DB_PASSWORD").cloned();
    env.into_iter()
        .map(|(key, value)| {
            let value = match (key.as_str(), &password) {
                ("DB_PASSWORD", _) => crate::config::MASK.to_string(),
                ("DATABASE_URL", Some(password)) if !password.is_empty() => {
                    // The URL carries it percent-encoded, so that is the form
                    // to look for.
                    value.replace(&crate::worktree::url_encoded(password), crate::config::MASK)
                }
                _ => value,
            };
            (key, value)
        })
        .collect()
}
