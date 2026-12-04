use super::*;

// ------------------------------------------- moving a database

/// Every database instance, which is what a move names.
#[tauri::command]
pub async fn db_instances(state: State<'_, AppState>) -> Result<Vec<crate::db::DbInstance>> {
    let root = state.root()?;
    crate::db::instances(&root).await
}

/// What moving one instance's contents into another would do, and whether it
/// may happen at all.
#[tauri::command]
pub fn db_move_plan(
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<crate::dbmove::Plan> {
    let root = state.root()?;
    crate::dbmove::plan(&root, &from, &to)
}

/// Dump one instance and restore it into another, reporting as an operation.
///
/// Both ends are held busy for the whole thing. A move reads one database and
/// replaces another, and either of them being started, stopped or dumped
/// underneath it is a torn result nobody would be able to explain afterwards.
#[tauri::command]
pub async fn db_move_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<crate::dbmove::Moved> {
    let root = state.root()?;
    let _source = state.inflight.acquire(format!("instance:{from}"))?;
    let _target = state.inflight.acquire(format!("instance:{to}"))?;

    let operation_id = events::next_operation_id("dbmove");
    let sink = app_events::sink(&app);
    let subject = format!("{from} → {to}");

    app_events::emit(
        &app,
        "db:progress",
        serde_json::json!({ "operationId": operation_id, "subject": subject, "line": "planning" }),
    );

    let id = operation_id.clone();
    let who = subject.clone();
    let outcome = crate::dbmove::run(&root, &from, &to, move |line| {
        crate::progress::emit(
            &sink,
            "db:progress",
            crate::events::ProgressEvent {
                operation_id: id.clone(),
                subject: who.clone(),
                line,
            },
        );
    })
    .await;

    app_events::emit(
        &app,
        "db:done",
        serde_json::json!({
            "operationId": operation_id,
            "subject": subject,
            "success": outcome.is_ok(),
            "error": outcome.as_ref().err().map(|e| e.message.clone()),
        }),
    );
    outcome
}

// -------------------------------------------------------------------- mail

/// Which catcher this checkout has, and how full it is.
#[tauri::command]
pub async fn mail_status(state: State<'_, AppState>) -> Result<mail::MailStatus> {
    let root = state.root()?;
    mail::status(&root).await
}

#[tauri::command]
pub async fn mail_messages(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<mail::MailMessage>> {
    let root = state.root()?;
    mail::messages(&root, limit.unwrap_or(50)).await
}

#[tauri::command]
pub async fn mail_message(state: State<'_, AppState>, id: String) -> Result<mail::MailBody> {
    let root = state.root()?;
    mail::message(&root, &id).await
}

/// The relay settings, without the password.
///
/// `hasPassword` rather than the password: there is no command in this app that
/// reads a stored credential back, and this is not going to be the first.
#[tauri::command]
pub fn mail_relay_get(state: State<'_, AppState>) -> Result<serde_json::Value> {
    let root = state.root()?;
    let config = crate::mailrelay::read(&root);
    Ok(serde_json::json!({
        "enabled": config.enabled,
        "host": config.host,
        "port": config.port,
        "username": config.username,
        "security": config.security,
        "from": config.from,
        "allowedRecipients": config.allowed_recipients,
        "hasPassword": crate::secrets::read(crate::mailrelay::SECRET)
            .ok()
            .flatten()
            .is_some(),
        // Whether the keystore is reachable at all, so a machine where it is
        // not says so rather than silently storing nothing.
        "keystore": crate::secrets::available(),
    }))
}

/// Save them. `password` is `null` to leave the stored one alone and an empty
/// string to remove it — three states, because "do not touch it" and "clear
/// it" are different intentions and a single field cannot carry both.
#[tauri::command]
pub async fn mail_relay_set(
    state: State<'_, AppState>,
    config: crate::mailrelay::Config,
    password: Option<String>,
) -> Result<serde_json::Value> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("mail-relay")?;

    match password.as_deref() {
        Some("") => crate::secrets::delete(crate::mailrelay::SECRET)?,
        Some(value) => crate::secrets::write(crate::mailrelay::SECRET, value)?,
        None => {}
    }
    crate::mailrelay::write(&root, &config)?;
    // Rendered now as well as before every compose call, so the settings pane
    // reports a failure to write the overlay while somebody is looking at it.
    crate::mailrelay::sync(&root);
    mail_relay_get(state)
}

/// Send one caught message on to a real address.
#[tauri::command]
pub async fn mail_release(state: State<'_, AppState>, id: String, to: Vec<String>) -> Result<()> {
    let root = state.root()?;
    mail::release(&root, &id, &to).await
}

/// Empty the inbox.
#[tauri::command]
pub async fn mail_clear(state: State<'_, AppState>) -> Result<()> {
    let root = state.root()?;
    mail::clear(&root).await
}

/// Delete one message.
///
/// Separate from `mail_clear` deliberately: emptying the inbox and removing
/// the one message you were looking at are different intentions, and a UI that
/// offers only the first makes people clear everything to get rid of one.
#[tauri::command]
pub async fn mail_delete(state: State<'_, AppState>, id: String) -> Result<()> {
    let root = state.root()?;
    mail::delete(&root, &id).await
}

/// Search the inbox. An empty query is a plain listing rather than an error,
/// so a cleared search box shows the inbox again instead of nothing.
#[tauri::command]
pub async fn mail_search(
    state: State<'_, AppState>,
    query: String,
    limit: Option<u32>,
) -> Result<Vec<mail::MailMessage>> {
    let root = state.root()?;
    let limit = limit.unwrap_or(100);
    if query.trim().is_empty() {
        return mail::messages(&root, limit).await;
    }
    mail::search(&root, &query, limit).await
}

/// What this HTML would do in the clients people actually read mail in.
///
/// `None` when the message has no HTML part — a plain-text mail has nothing to
/// check, which is not the same as passing.
#[tauri::command]
pub async fn mail_html_check(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<mail::HtmlCheck>> {
    let root = state.root()?;
    mail::html_check(&root, &id).await
}

/// Follow the links in a message and report what answers.
///
/// The common failure this catches is a link built from a misconfigured base
/// URL — `http://localhost/verify?token=…` in a mail that a container sent,
/// which works when clicked on the developer's machine and nowhere else.
#[tauri::command]
pub async fn mail_link_check(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<mail::LinkCheck>> {
    let root = state.root()?;
    mail::link_check(&root, &id).await
}

/// Write an attachment to disk, returning how many bytes landed.
#[tauri::command]
pub async fn mail_attachment_save(
    state: State<'_, AppState>,
    id: String,
    part_id: String,
    path: String,
) -> Result<u64> {
    let root = state.root()?;
    mail::save_attachment(&root, &id, &part_id, std::path::Path::new(&path)).await
}

// --------------------------------------------------------------- databases

/// Which database services can be dumped, and whether they are up.
#[tauri::command]
pub async fn db_targets(state: State<'_, AppState>) -> Result<Vec<db::DbTarget>> {
    let root = state.root()?;
    db::targets(&root).await
}

/// The string a client is pasted into, for one service.
///
/// `null` for a service nobody connects to with one — an admin UI is opened at
/// its domain, which the sheet already shows. Two addresses come back rather
/// than one because a service has two and they are not interchangeable: see
/// [`crate::connect`], which exists because the obvious guess (`stackvo-mongo`
/// in Compass, on the host) is the one that cannot work.
///
/// `reveal` is the same act `env_reveal` is: the password is bullets until
/// somebody asks for it, on a click, for one service.
#[tauri::command]
pub async fn service_connection(
    state: State<'_, AppState>,
    service: String,
    reveal: bool,
) -> Result<Option<connect::Connection>> {
    let root = state.root()?;
    connect::of(&root, &service, reveal).await
}

/// Which desktop clients could open this service, on this machine.
///
/// Empty for most rows and that is the answer, not a failure: a service with no
/// connection string has nothing to open, and AMQP or SMTP has a string that no
/// desktop database client takes. The caller shows the button only when this
/// comes back with something in it.
#[tauri::command]
pub async fn service_db_clients(
    state: State<'_, AppState>,
    service: String,
) -> Result<Vec<crate::apps::App>> {
    let root = state.root()?;
    let Some(connection) = connect::of(&root, &service, false).await? else {
        return Ok(Vec::new());
    };
    Ok(crate::apps::db_clients(connect::scheme_of(connection.kind)))
}

/// Hand this service's address to a database client.
///
/// The last of it, and the smaller half by a distance: the correct string has
/// been available since `connect.rs` was written and the sheet has offered to
/// copy it since. What was missing was the step that pastes it, which is what
/// everybody was doing by hand.
///
/// ## Which of the two addresses
///
/// The host one, always. The container address is a name on a Docker network
/// and a client on this desktop has never heard of it — that confusion is the
/// reason `connect` returns two endpoints in the first place, and choosing the
/// wrong one here would reintroduce it at the one call site that cannot be
/// corrected by reading. A running container that publishes nothing has no host
/// address at all, and this says so rather than inventing `127.0.0.1`.
///
/// ## The password is in the string
///
/// It has to be — a URI with bullets in it is a URI that fails to connect, and
/// the point of the button is that nothing is retyped. So this is `reveal` in
/// the sense of `env_reveal` and `service_connection`: an act, on a click, for
/// one service, and it is recorded like one.
///
/// What it costs is that the secret is an argument to `open`, so it is visible
/// in `ps` for as long as that process lives. That is a real exposure and it is
/// written down rather than left for someone to find: the alternative is a
/// temporary file holding the same secret with the same reachability and a
/// lifetime nobody controls, which is worse. On a single-user machine holding
/// development credentials it is the right trade; on a shared one it is a
/// reason to copy the string instead, and the copy button is still there.
#[tauri::command]
pub async fn service_open_in_client(
    state: State<'_, AppState>,
    service: String,
    client: String,
) -> Result<()> {
    let root = state.root()?;

    let Some(connection) = connect::of(&root, &service, true).await? else {
        return Err(Error::new(
            Code::NotFound,
            format!("{service} has no connection string to open"),
        ));
    };
    let Some(endpoint) = connection.from_host else {
        return Err(Error::new(
            Code::NotFound,
            format!("{service} is not publishing a port to this machine"),
        )
        .with_hint(crate::hints::SERVICE_PUBLISHES_NOTHING));
    };

    // A client is offered only when it declares the scheme, so a request naming
    // one that does not is either a stale UI or a caller inventing values. Both
    // are refused here rather than launched and left to fail silently, which is
    // the failure mode that made Redis Insight worth writing a test about.
    let scheme = connect::scheme_of(connection.kind);
    if !client.is_empty()
        && !crate::apps::db_clients(scheme)
            .iter()
            .any(|a| a.id == client && a.available)
    {
        return Err(Error::new(
            Code::NotFound,
            format!("{client} is not installed here, or does not open {scheme} addresses"),
        )
        .with_hint(crate::hints::CHOOSE_A_DB_CLIENT));
    }

    // Deliberately not audited, and the first draft of this had it the other
    // way. `audit.rs` states its bar — acts that change something outside this
    // app and cannot be undone — and says in the same breath that reading
    // anything is not one, nor is starting a process. This is both of those:
    // the same disclosure `env_reveal` makes, followed by a launch. Auditing it
    // while `env_reveal` and `instance_reveal` are not audited would leave a
    // trail where a password shown on screen is invisible and the same password
    // handed to TablePlus is a line, which is a worse record than either choice.
    // If reveals ever become auditable, this belongs with them and not before.

    if let Some(launch) =
        crate::apps::resolve_db_client(&client, crate::prefs::string("dbClientCustom").as_deref())
    {
        if launch.spawn_with(endpoint.uri.as_ref()) {
            return Ok(());
        }
        // Fall through to the system handler rather than leaving the click with
        // nothing to show for it, exactly as `open_in_browser` does.
    }

    let opened = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg(&endpoint.uri)
            .spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(&endpoint.uri)
            .spawn()
    } else {
        std::process::Command::new("xdg-open")
            .arg(&endpoint.uri)
            .spawn()
    };

    opened.map(|_| ()).map_err(|e| {
        Error::new(
            Code::NotFound,
            format!("nothing on this machine opens {scheme} addresses: {e}"),
        )
        .with_hint(crate::hints::CHOOSE_A_DB_CLIENT)
    })
}

// ------------------------------------------------------- query log

/// What the database was asked, and what it was asked repeatedly.
///
/// This was assumed to need a collector inside the container, and
/// for MySQL and MariaDB it does not: their general query log can be pointed at
/// a table and switched on with two statements, at runtime, on a stock image.
/// See [`crate::querylog`] for what that buys and what it costs.
///
/// A kind with no such log answers `supported: false` rather than an error —
/// the screen asks whichever database the project uses and has to be able to
/// say "not this one" without looking broken.
#[tauri::command]
pub async fn query_log(
    state: State<'_, AppState>,
    service: String,
) -> Result<crate::querylog::Session> {
    let root = state.root()?;
    crate::querylog::read(&root, &service).await
}

/// Start or stop recording.
///
/// Deliberately one command with a boolean rather than two: the two are a pair,
/// and the interesting failure — turning it on and forgetting — is one a single
/// switch makes visible. Stopping also truncates the log, because what it holds
/// is statement text and in a development database that is the data.
#[tauri::command]
pub async fn query_log_record(
    state: State<'_, AppState>,
    service: String,
    recording: bool,
) -> Result<crate::querylog::Session> {
    let root = state.root()?;
    if recording {
        crate::querylog::enable(&root, &service).await?;
    } else {
        crate::querylog::disable(&root, &service).await?;
    }
    crate::querylog::read(&root, &service).await
}

/// Throw away what has been collected, without stopping.
///
/// The "start again from here" somebody reaches for before reloading the page
/// they are investigating — without it every read is the whole session and the
/// one request under study is buried in it.
#[tauri::command]
pub async fn query_log_clear(
    state: State<'_, AppState>,
    service: String,
) -> Result<crate::querylog::Session> {
    let root = state.root()?;
    crate::querylog::clear(&root, &service).await?;
    crate::querylog::read(&root, &service).await
}

/// One request, from the code's side and the database's side, on one axis.
///
/// The row said "dump/mail/log three separate screens, no correlation",
/// and the two halves that matter — what the code thought it had, and what it
/// actually asked the database for — were readable only by comparing clocks by
/// eye across two panes.
///
/// `service` is optional: without one this is the dumps alone, which is still
/// the timeline it always could have been. See [`crate::timeline`] for what
/// correlates (dumps, by the request they name) and what only sorts (queries,
/// because nothing in a general log says which request caused a statement).
#[tauri::command]
pub async fn request_timeline(
    state: State<'_, AppState>,
    project: String,
    service: Option<String>,
) -> Result<crate::timeline::Timeline> {
    crate::timeline::build_timeline(&state.root()?, &project, service.as_deref()).await
}

/// Why one recorded request was slow — the three instruments around it.
///
/// SPX says where the code's time went, the query log says what the
/// database was asked, and the axis says what else happened; each was its own
/// pane, and putting them around **one** request meant reading three of them
/// and comparing clocks by eye.
///
/// The recording is the key: `spx::Report` is the only thing in this system
/// that names a request, says when it started and says how long it took, so
/// everything else is placed against the stretch of wall clock it claims. That
/// is a join by time and [`crate::explain`] is explicit about it — including
/// naming any other recording that claims part of the same stretch.
///
/// Three absences are survived rather than raised, and each is reported so the
/// screen can tell them apart:
///
///   * **no trace half** — the metadata still says what the request was and
///     when, and the database half is untouched by it;
///   * **no database named, or one that cannot be reached** — the same rule
///     [`request_timeline`] follows, and for the same reason;
///   * **no mail catcher** — best effort, as everywhere else.
///
/// The one thing that is *not* survived is a report key that names nothing:
/// that is a screen asking about a recording that does not exist, and answering
/// it with an empty explanation would present "we have nothing on this request"
/// as an answer about the request.
#[tauri::command]
pub async fn request_explain(
    state: State<'_, AppState>,
    project: String,
    key: String,
    service: Option<String>,
) -> Result<crate::explain::Explanation> {
    crate::explain::explain_request(&state.root()?, &project, &key, service.as_deref()).await
}

/// Read a database out to a file the user chose.
#[tauri::command]
pub async fn db_dump(
    app: AppHandle,
    state: State<'_, AppState>,
    service: String,
    path: String,
) -> Result<String> {
    db_operation(app, state, service, path, "dump").await
}

/// Put a file back into a database, replacing what is there.
///
/// `snapshot_first` takes a copy of what is about to be replaced. It is the
/// caller's choice rather than this function's, and it is a choice rather than
/// a default here for one case: a database too broken to dump is exactly the
/// one somebody is restoring over, and a net that cannot be lifted would trap
/// them. The UI offers it checked.
#[tauri::command]
pub async fn db_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    service: String,
    path: String,
    snapshot_first: bool,
) -> Result<String> {
    if snapshot_first {
        safety_snapshot(&state, &service).await?;
    }
    db_operation(app, state, service, path, "restore").await
}

// ------------------------------------------------------------------ snapshots

/// Every snapshot in the workspace, newest first.
#[tauri::command]
pub fn db_snapshots(state: State<'_, AppState>) -> Result<Vec<crate::snapshot::Snapshot>> {
    Ok(crate::snapshot::list(&state.root()?))
}

/// Take one, under a name somebody chose.
///
/// The same dump `db_dump` performs, into a path this app owns rather than one
/// picked in a save dialog — which is the whole difference between raw material
/// and a feature you come back to.
#[tauri::command]
pub async fn db_snapshot_take(
    app: AppHandle,
    state: State<'_, AppState>,
    service: String,
    name: String,
) -> Result<String> {
    let root = state.root()?;
    let name = crate::snapshot::safe_name(&name)?;
    let path = crate::snapshot::path_for(&root, &service, &name)?;

    if path.exists() {
        return Err(Error::new(
            Code::AlreadyExists,
            format!("a {service} snapshot called `{name}` already exists"),
        )
        .with_hint(crate::hints::SNAPSHOT_NAME_IN_USE));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;
    }

    db_operation(app, state, service, path.display().to_string(), "dump").await
}

/// Put one back, replacing what is in the database.
///
/// `snapshot_first` is the same net `db_restore` offers and for the same
/// reason: this is the path people actually use, so leaving it off here would
/// have put the safety on the rarer of the two.
#[tauri::command]
pub async fn db_snapshot_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    service: String,
    name: String,
    snapshot_first: bool,
) -> Result<String> {
    let root = state.root()?;
    let path = checked_snapshot(&root, &service, &name)?;

    if !path.is_file() {
        return Err(Error::not_found(format!("snapshot {name}")));
    }
    // After the file is known to exist: taking a copy and then failing because
    // the thing being restored was never there would leave a net for nothing.
    if snapshot_first {
        safety_snapshot(&state, &service).await?;
    }
    db_operation(app, state, service, path.display().to_string(), "restore").await
}

/// Delete one. Deliberately not audited: this removes a copy, and the thing
/// that would have to be accounted for is the restore, which already is.
#[tauri::command]
pub fn db_snapshot_delete(state: State<'_, AppState>, service: String, name: String) -> Result<()> {
    crate::snapshot::remove(&state.root()?, &service, &name)
}

/// The one place a snapshot name becomes a path outside `snapshot.rs`.
fn checked_snapshot(
    root: &std::path::Path,
    service: &str,
    name: &str,
) -> Result<std::path::PathBuf> {
    // The reserved prefixes cannot go through `safe_name` — it refuses them,
    // precisely so nobody can create one. This used to check `auto-` here with
    // its own copy of the character rule, which is how a second reserved prefix
    // arrives and only one of the two places learns about it.
    let checked = match crate::snapshot::reserved_checked(name) {
        Some(checked) => checked?,
        None => crate::snapshot::safe_name(name)?,
    };

    crate::snapshot::path_for(root, service, &checked)
}

/// Both directions differ only in which way the bytes travel.
async fn db_operation(
    app: AppHandle,
    state: State<'_, AppState>,
    service: String,
    path: String,
    action: &str,
) -> Result<String> {
    let root = state.root()?;

    // One at a time per service: a dump racing a restore on the same database
    // produces a backup of a half-restored state, which is the one file you
    // would least want to be wrong.
    let _busy = state.inflight.acquire(format!("db:{service}"))?;

    let operation_id = events::next_operation_id(action);
    app_events::emit(
        &app,
        "db:start",
        serde_json::json!({
            "operationId": operation_id, "service": service,
            "action": action, "path": path,
        }),
    );

    let target = std::path::PathBuf::from(&path);
    let progress = {
        let app = app.clone();
        let id = operation_id.clone();
        move |line: String| {
            app_events::emit(
                &app,
                "db:progress",
                serde_json::json!({ "operationId": id, "line": line }),
            );
        }
    };

    let outcome = if action == "dump" {
        db::dump(&root, &service, &target, progress).await
    } else {
        db::restore(&root, &service, &target, progress).await
    };

    // A restore replaces data that was there; a dump only reads it. Only the
    // first is audited — the bar is "would somebody have to account for this?",
    // and a backup is the answer to that question rather than an instance of it.
    if action == "restore" {
        crate::audit::record_with(
            "db_restore",
            &service,
            crate::audit::Outcome::from(outcome.is_ok()),
            Some(format!("from {path}")),
        );
    }

    match outcome {
        Ok(bytes) => {
            app_events::emit(
                &app,
                "db:done",
                serde_json::json!({
                    "operationId": operation_id, "service": service,
                    "action": action, "path": path, "bytes": bytes,
                }),
            );
            Ok(operation_id)
        }
        Err(e) => {
            app_events::emit(
                &app,
                "db:error",
                serde_json::json!({
                    "operationId": operation_id, "service": service,
                    "error": e.message,
                }),
            );
            Err(e)
        }
    }
}
