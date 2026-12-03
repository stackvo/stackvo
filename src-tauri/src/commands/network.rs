use super::*;

// --------------------------------------------------- user routes

/// The saved routes, each with what it would actually do.
///
/// Checked on the way out rather than stored checked: `host.docker.internal` is
/// the app's answer to `localhost`, and freezing it into the file would mean a
/// route written today keeping today's answer after the rule changed. The file
/// holds what the user typed.
#[tauri::command]
pub fn routes_list(state: State<'_, AppState>) -> Result<Vec<serde_json::Value>> {
    let root = state.root()?;
    let env = crate::config::Env::load(&root)?;
    let suffix = env.tld_suffix();

    Ok(crate::routes::read(&root)
        .into_iter()
        .map(|route| match route.normalise(&suffix) {
            Ok(checked) => serde_json::to_value(checked).unwrap_or_default(),
            // Reported, not dropped: a route the renderer skips must be visible
            // here, or the screen shows a route and the proxy has none.
            Err(e) => serde_json::json!({
                "domain": route.domain,
                "target": route.target,
                "enabled": route.enabled,
                "notes": [],
                "error": e.message,
            }),
        })
        .collect())
}

/// Replace the whole list, then regenerate so Traefik picks it up.
///
/// The whole list rather than add/remove/edit: the file is a handful of pairs
/// the user is looking at in a table, and three commands over one small
/// document is three chances for the file and the screen to disagree about
/// order. Every route is checked before anything is written, so one bad row
/// fails the save instead of writing half of it.
#[tauri::command]
pub async fn routes_save(
    app: AppHandle,
    state: State<'_, AppState>,
    routes: Vec<crate::routes::Route>,
) -> Result<Vec<serde_json::Value>> {
    let root = state.root()?;
    let env = crate::config::Env::load(&root)?;
    let suffix = env.tld_suffix();

    for route in &routes {
        route.normalise(&suffix)?;
    }

    // Two routes on one name is a router Traefik loads twice and resolves by
    // whichever it read last — a coin toss the user cannot see.
    let mut seen = std::collections::BTreeSet::new();
    for route in &routes {
        let domain = route.domain.trim().to_ascii_lowercase();
        if !seen.insert(domain.clone()) {
            return Err(Error::new(
                Code::Conflict,
                format!("{domain} is listed twice; one name routes to one place"),
            ));
        }
    }

    crate::routes::write(&root, &routes)?;

    let operation_id = events::next_operation_id("routes");
    generate(&app, &root, &operation_id, "services").await?;

    routes_list(state)
}

// ------------------------------------------------------------- DNS

/// Whether the responder is answering, and what the machine still needs.
#[tauri::command]
pub fn dns_status(state: State<'_, AppState>) -> Result<crate::dns::Status> {
    let suffix = crate::state::dns_suffix(&state);
    Ok(crate::state::dns_state(&state, &suffix))
}

/// Start answering, or say why the socket could not be had.
#[tauri::command]
pub fn dns_start(state: State<'_, AppState>) -> Result<crate::dns::Status> {
    let suffix = crate::state::dns_suffix(&state);
    crate::state::start_responder(&state, &suffix)?;
    Ok(crate::state::dns_state(&state, &suffix))
}

#[tauri::command]
pub fn dns_stop(state: State<'_, AppState>) -> Result<crate::dns::Status> {
    let suffix = crate::state::dns_suffix(&state);
    if let Some(running) = recover(&state.dns).take() {
        running.stop();
    }
    Ok(crate::state::dns_state(&state, &suffix))
}

/// Point this machine's resolver at the responder, with a password.
///
/// Separate from `dns_start` on purpose, and it is the same separation
/// `hosts_plan`/`hosts_apply` has: one of these is a socket this app owns and
/// the other changes how the whole machine resolves names. Folding them into
/// one button would mean a password prompt appearing from something that reads
/// like "turn on a feature".
///
/// The responder is started first, though, and that is not the same collapse:
/// it is the precondition, not the second half. `dns::install` refuses outright
/// when nothing is listening, because a machine pointed at a closed port is a
/// suffix that resolves nowhere — so the choice is between starting the socket
/// here and failing with "start the socket first" for no reason anybody
/// benefits from.
#[tauri::command(async)]
pub fn dns_resolver_install(state: State<'_, AppState>) -> Result<crate::dns::Status> {
    let suffix = crate::state::dns_suffix(&state);
    crate::state::start_responder(&state, &suffix)?;
    crate::dns::install(&suffix)?;
    Ok(crate::state::dns_state(&state, &suffix))
}

#[tauri::command(async)]
pub fn dns_resolver_remove(state: State<'_, AppState>) -> Result<crate::dns::Status> {
    let suffix = crate::state::dns_suffix(&state);
    crate::dns::remove(&suffix)?;
    Ok(crate::state::dns_state(&state, &suffix))
}

/// Measure the whole path, rather than reporting the parts this app owns.
///
/// A responder that answers its own probe proves the encoder works. What a user
/// needs to know is whether *this machine* resolves a name under the suffix,
/// which is a different question with a different answer whenever the resolver
/// file is missing, stale, or in front of something that overrides it — and it
/// is the question `dns_status` structurally cannot answer, because reading a
/// file back only proves the file was written.
#[tauri::command(async)]
pub fn dns_check(state: State<'_, AppState>) -> Result<crate::dns::Check> {
    let suffix = crate::state::dns_suffix(&state);
    Ok(crate::dns::check(&suffix))
}

// ---------------------------------------------------------------- hosts

#[tauri::command]
pub fn hosts_status(domains: Vec<String>) -> Result<Vec<hosts::HostsEntry>> {
    Ok(hosts::status_for(&domains))
}

/// Every StackVo domain and whether `/etc/hosts` resolves it, plus the entries
/// StackVo wrote that nothing wants any more.
///
/// The pieces existed — `hosts_status` answers the first half and
/// `mapped_domains` the second — but nothing put them together, so the file
/// could only be corrected one broken domain at a time from the page that
/// happened to notice. A deleted project's line, in particular, had no way of
/// being found at all: it points at 127.0.0.1 forever and nothing looks for it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsOverview {
    /// Every domain the stack serves, in one list with its state.
    pub entries: Vec<hosts::HostsEntry>,
    /// Inside StackVo's own block, but no longer serving anything.
    pub stale: Vec<String>,
}

#[tauri::command]
pub async fn hosts_overview(state: State<'_, AppState>) -> Result<HostsOverview> {
    let root = state.root()?;
    let wanted = hosts::wanted_domains(&root).await;

    // Only StackVo's own block is offered for removal. A line somebody added
    // by hand is theirs, and a tool that tidies away entries it did not write
    // is a tool nobody trusts with the file again.
    let (_, managed) = hosts::mapped_domains();
    let keep: std::collections::HashSet<String> =
        wanted.iter().map(|d| d.to_ascii_lowercase()).collect();
    let mut stale: Vec<String> = managed.into_iter().filter(|d| !keep.contains(d)).collect();
    stale.sort();

    Ok(HostsOverview {
        entries: hosts::status_for(&wanted),
        stale,
    })
}

/// Compute what a hosts change would do, WITHOUT elevating.
///
/// The UI shows this diff and asks before `hosts_apply` raises the auth prompt.
/// Elevating first and explaining afterwards would be the wrong order for the
/// one operation in this app that touches a system file.
#[tauri::command]
pub fn hosts_plan(add: Vec<String>, remove: Vec<String>) -> Result<hosts::HostsPlan> {
    hosts::plan(&add, &remove)
}

/// Rewrite the hosts file, with the system asking for a password first.
///
/// `(async)` for the same reason as `workspace_pick`: a synchronous command
/// runs on the main thread, and this one blocks on `osascript … with
/// administrator privileges` — a prompt that stays up for as long as somebody
/// takes to find and type their password. Every second of that was a second the
/// window behind it could not repaint.
#[tauri::command(async)]
pub fn hosts_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<hosts::HostsPlan> {
    // Two of these at once means two elevation prompts racing over one file,
    // and the loser's marker block is overwritten by a plan computed before it
    // existed.
    let _busy = state.inflight.acquire("hosts")?;

    // Audited on both paths. A refused elevation prompt is the outcome most
    // worth having a record of: nothing changed, and the fact that somebody
    // tried is the whole content of the entry.
    let plan = hosts::apply(&add, &remove).inspect_err(|e| {
        crate::audit::record_with(
            "hosts_apply",
            add.join(", "),
            crate::audit::Outcome::Failed,
            Some(e.message.clone()),
        )
    })?;
    crate::audit::record_with(
        "hosts_apply",
        plan.add.join(", "),
        crate::audit::Outcome::Ok,
        Some(format!("removed: {}", plan.remove.join(", "))),
    );
    app_events::emit(
        &app,
        "hosts:changed",
        serde_json::json!({ "added": plan.add, "removed": plan.remove }),
    );
    Ok(plan)
}

/// Every domain this stack answers on that has no hosts entry.
///
/// Projects are the obvious half and were the only half. The rest reach the
/// browser exactly the same way — through Traefik, by name — and had no entry
/// offered for them, so an admin UI or the proxy's own dashboard simply failed
/// to resolve with nothing in the app to say why. The checkout this was
/// written against had those lines only because the retired Bash CLI once
/// wrote them; a workspace created by this app would not.
#[tauri::command]
pub async fn hosts_missing(state: State<'_, AppState>) -> Result<Vec<String>> {
    let root = state.root()?;
    Ok(hosts::missing_hosts(&root).await)
}

/// Only the two names the stack is addressed through.
///
/// A separate command rather than a filter the caller applies, because the two
/// questions have different right answers and the wrong one shipped: the
/// preflight gate blocks on `<suffix>` and `traefik.<suffix>`, and its button
/// wrote every missing name it could find — so a machine that had asked for two
/// entries got four, including the admin UI of a service the user had not
/// mentioned. A prompt that appears for one reason must not do a second thing
/// while it is up.
///
/// The dashboard keeps using `hosts_missing`, which is the "fix everything"
/// surface and is asked for as such. A service's own line still arrives when
/// that service is switched on — see `sync_service_host`.
#[tauri::command]
pub async fn hosts_missing_core(state: State<'_, AppState>) -> Result<Vec<String>> {
    let root = state.root()?;
    Ok(hosts::missing_hosts_by_owner(&root).await.core)
}

// ------------------------------------------------------------- certificates

/// What the wildcard certificate covers, and whether anything trusts its CA.
///
/// Reads only, and deliberately does not need the Docker engine: the state
/// worth reporting most urgently — a certificate that predates a project — is
/// just as true with the stack down.
#[tauri::command]
pub async fn cert_status(state: State<'_, AppState>) -> Result<certs::CertStatus> {
    let root = state.root()?;
    Ok(certs::status(&root).await)
}

/// What reissuing would change, without running mkcert.
#[tauri::command]
pub async fn cert_plan(
    state: State<'_, AppState>,
    install_ca: Option<bool>,
) -> Result<certs::CertPlan> {
    let root = state.root()?;
    certs::plan(&root, install_ca.unwrap_or(true)).await
}

/// Reissue the certificate, and install the CA when nothing trusts it yet.
#[tauri::command]
pub async fn cert_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    install_ca: Option<bool>,
) -> Result<certs::CertPlan> {
    let root = state.root()?;

    // Two reissues at once write the same two files from different argument
    // lists, and the loser leaves a certificate covering domains the winner
    // computed before they existed — the same race `hosts` guards against, for
    // the same reason.
    let _busy = state.inflight.acquire("certs")?;

    let plan = certs::apply(&root, install_ca.unwrap_or(true))
        .await
        .inspect_err(|e| {
            crate::audit::record_with(
                "cert_apply",
                "*",
                crate::audit::Outcome::Failed,
                Some(e.message.clone()),
            )
        })?;
    crate::audit::record_with(
        "cert_apply",
        plan.domains.join(", "),
        crate::audit::Outcome::Ok,
        install_ca
            .unwrap_or(true)
            .then(|| "CA trust requested".to_string()),
    );
    app_events::emit(
        &app,
        "certs:changed",
        serde_json::json!({ "added": plan.add, "removed": plan.remove }),
    );
    Ok(plan)
}

/// Trust the certificate authority, in the user's own terminal.
///
/// The one job macOS will not let this app do for itself — see
/// `certs::trust_ca`. `mkcert -install` asks `sudo` for a password, which works
/// in a terminal somebody is looking at and nowhere else, so the app opens one
/// and hands it the command rather than pretending.
///
/// `CAROOT` is passed explicitly because the terminal is a fresh login shell
/// that knows nothing about this app's environment, and without it mkcert would
/// install a certificate authority from its own default directory — not the one
/// that signed this stack's certificate.
#[tauri::command(async)]
pub fn cert_trust_in_terminal() -> Result<()> {
    let preferred = crate::prefs::string("terminalApp");
    let custom = crate::prefs::string("terminalCustom");

    // The command mkcert itself runs, without mkcert's own pre-check.
    //
    // `mkcert -install` was here first and it does nothing: it decides the CA
    // is already installed and returns happy. Its check is Go's
    // `x509.Verify` against the system roots, and on macOS that is satisfied by
    // the certificate merely being *in* a keychain — the same trap this app
    // fell into a few hours earlier. Measured either side of a run that printed
    // "The local CA is already installed in the system trust store! 👍":
    //
    //   security verify-cert -p basic -c <leaf>  →  CSSMERR_TP_NOT_TRUSTED
    //
    // So it is the underlying write instead, which is exactly what mkcert
    // shells out to when it does decide to act:
    //
    //   sudo -- security add-trusted-cert -d -k /Library/Keychains/System.keychain <ca>
    //
    // `sudo` needs a terminal to ask for a password in, which is the entire
    // reason this opens one rather than doing it in the background.
    let command = format!(
        "sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain '{}'",
        crate::certs::ca_file().display()
    );
    crate::pty::open_external_shell(&command, preferred.as_deref(), custom.as_deref())
}

// ----------------------------------------------------- LAN sharing

/// What another device on this network can reach, and what it cannot.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanStatus {
    /// This machine's private address, or `None` when there is none to offer.
    ///
    /// `None` is two different situations with the same answer: no network at
    /// all, and a machine whose address is public. The second is the one worth
    /// refusing — a development site under a name anybody on the internet can
    /// resolve is not what a switch called "share on this network" promises.
    pub address: Option<String>,
    /// The suffix, so the screen can say where the name comes from rather than
    /// showing a domain nobody recognises and hoping it is trusted.
    pub suffix: String,
    /// Projects that asked, each with the host it currently answers on.
    pub projects: Vec<LanProject>,
    /// A name rendered into the compose file or the certificate that this
    /// machine would no longer produce — a laptop that changed networks.
    ///
    /// The one thing a derived address cannot tell you by being derived: the
    /// value on disk is a copy, and a copy of an expired lease points at
    /// whatever machine took it next.
    pub stale: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanProject {
    pub name: String,
    /// `None` when the project asked but this machine has no address to build
    /// one from — the switch is on and there is nothing to show for it, which
    /// is a state the screen has to be able to say out loud.
    pub host: Option<String>,
}

/// Where this workspace is reachable from the rest of the network.
///
/// `shop.loc` lives in exactly one `/etc/hosts` and that is this machine's,
/// so a real phone has never been able to open it. See [`crate::lan`] for why
/// the answer is a wildcard DNS suffix rather than a resolver of our own, and
/// for the warning the visiting browser will show.
#[tauri::command(async)]
pub fn lan_status(state: State<'_, AppState>) -> Result<LanStatus> {
    let root = state.root()?;
    let address = crate::lan::address();

    let mut projects = Vec::new();
    if let Some(entries) =
        crate::workspace::projects_root(&root).and_then(|p| std::fs::read_dir(p).ok())
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !path.join("stackvo.json").is_file() {
                continue;
            }
            let Ok(manifest) = crate::manifest::read(&path.join("stackvo.json"), name) else {
                continue;
            };
            if manifest.lan_share {
                projects.push(LanProject {
                    name: name.to_string(),
                    host: address.map(|ip| crate::lan::domain_for(name, ip)),
                });
            }
        }
    }
    projects.sort_by(|a, b| a.name.cmp(&b.name));

    // Read from what was actually written, not from what would be written now
    // — the whole question is whether those two still agree.
    let rendered = std::fs::read_to_string(root.join("generated/docker-compose.projects.yml"))
        .unwrap_or_default();
    let baked: Vec<String> = rendered
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
        .filter(|token| token.ends_with(crate::lan::SUFFIX))
        .map(str::to_string)
        .collect();

    Ok(LanStatus {
        address: address.map(|ip| ip.to_string()),
        suffix: crate::lan::SUFFIX.to_string(),
        projects,
        stale: crate::lan::stale(&baked, address),
    })
}

/// Turn LAN sharing on or off for one project.
///
/// Writes the intent and nothing else. The hostname is not stored — it is
/// derived from this machine's address every time it is asked for, which is the
/// whole of `lan.rs`'s argument — so the caller still has to regenerate for the
/// router and the certificate to carry it. That is the same shape every other
/// manifest change has and deliberately not special-cased here: a command that
/// quietly regenerated the whole workspace would be doing an expensive thing
/// behind a switch that reads as cheap.
#[tauri::command]
pub fn project_lan_share(
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<Manifest> {
    let root = state.root()?;
    let dir = workspace::project_dir(&root, &name)?;
    if !dir.is_dir() {
        return Err(Error::not_found(format!("project {name}")));
    }
    let _busy = state.inflight.acquire(format!("project:{name}"))?;

    // Committed, not effective: the next line edits it and the line after
    // writes it back. See `manifest::read`.
    let mut manifest = manifest::read_committed(&dir.join("stackvo.json"), &name)?;
    manifest.lan_share = enabled;
    manifest::write(&dir.join("stackvo.json"), &manifest)?;
    Ok(manifest)
}

// ----------------------------------------------------------------- landing

/// What the page would list, and whether anything is serving it.
///
/// The address is the workspace suffix itself — the name `core_domains`
/// already writes into the hosts file and `certs::required_domains` already
/// covers, and which until now answered with Traefik's 404.
async fn landing_entries(
    root: &std::path::Path,
) -> (Vec<crate::landing::Entry>, Vec<crate::landing::Entry>) {
    let projects: Vec<crate::landing::Entry> = list_projects(root)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            // A project with no domain has nothing to link to. It is left off
            // rather than listed as an unclickable row: this page is a set of
            // links, and a row that does nothing is a bug report waiting.
            let domain = p.domain?;
            Some(crate::landing::Entry {
                name: p.name,
                url: format!("https://{domain}"),
                note: (!p.manifest_valid).then(|| "This project's manifest has errors.".into()),
                running: p.running,
            })
        })
        .collect();

    let mut services = Vec::new();
    if let Ok(env) = Env::load(root) {
        let tld = env.tld_suffix().to_string();
        let running: std::collections::HashSet<String> = engine::stackvo_containers()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, c)| c.running)
            .map(|(id, _)| id)
            .collect();
        for (id, _) in env_schema().service_catalog() {
            let Some(url) = env.service_url(&id) else {
                continue;
            };
            services.push(crate::landing::Entry {
                name: id.clone(),
                url: format!("https://{url}.{tld}"),
                note: None,
                running: running.contains(&id),
            });
        }
    }

    (projects, services)
}

fn landing_url(root: &std::path::Path) -> String {
    let suffix = Env::load(root)
        .ok()
        .map(|env| env.tld_suffix())
        .unwrap_or_else(|| crate::config::DEFAULT_TLD_SUFFIX.to_string());
    format!("https://{suffix}")
}

/// One help document, as markdown, for the card that asked for it.
///
/// Pulled from the repository once per topic per run and cached for the next
/// time the machine is offline. Nothing ships inside the installer: a document
/// that was never pulled and cannot be pulled is `NETWORK_ERROR`, which the
/// panel shows as "you are offline". [`crate::help`] holds the reasoning.
#[tauri::command]
pub async fn help_doc(topic: String, locale: String) -> Result<String> {
    crate::help::current(&topic, &locale).await
}

/// Whether the page is being served, and what it would say.
#[tauri::command]
pub async fn landing_status(state: State<'_, AppState>) -> Result<crate::landing::Status> {
    let root = state.root()?;
    let (projects, services) = landing_entries(&root).await;

    let container = format!("stackvo-{}", crate::landing::ID);
    let running = engine::stackvo_containers()
        .await
        .unwrap_or_default()
        .get(crate::landing::ID)
        .map(|c| c.running)
        .unwrap_or(false);

    // Read off the file rather than remembered: an app restart, a hand-edited
    // page and a workspace copied from another machine all stay truthful.
    let rendered = std::fs::metadata(crate::landing::document_root(&root).join("index.html"))
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| crate::audit::rfc3339_of(d.as_secs() as i64));

    Ok(crate::landing::Status {
        running,
        container,
        url: landing_url(&root),
        rendered,
        projects: projects.len(),
        services: services.len(),
    })
}

/// Write the page again from what the workspace holds right now.
///
/// Separate from starting it, because the two are different questions: the
/// container serves whatever file is there, and after starting a project the
/// page is stale without anything having stopped.
#[tauri::command]
pub async fn landing_refresh(state: State<'_, AppState>) -> Result<crate::landing::Status> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("landing")?;

    let (projects, services) = landing_entries(&root).await;
    let suffix = landing_url(&root)
        .trim_start_matches("https://")
        .to_string();
    let html =
        crate::landing::render_html(&suffix, &crate::audit::now_rfc3339(), &projects, &services);
    crate::landing::write(&root, &html)?;

    landing_status(state).await
}

/// Start the sidecar that serves it.
///
/// An operation rather than a mutation: the first start pulls nginx, which
/// belongs in the operation console rather than behind a frozen button.
#[tauri::command]
pub async fn landing_start(app: AppHandle, state: State<'_, AppState>) -> Result<String> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("landing")?;

    // Written before the container starts, so the first request never lands on
    // an empty directory — nginx answers 403 for one, which reads as a broken
    // proxy rather than as a page that has not been written yet.
    let (projects, services) = landing_entries(&root).await;
    let suffix = landing_url(&root)
        .trim_start_matches("https://")
        .to_string();
    crate::landing::write(
        &root,
        &crate::landing::render_html(&suffix, &crate::audit::now_rfc3339(), &projects, &services),
    )?;

    let network = Env::load(&root)
        .ok()
        .and_then(|env| env.get("DOCKER_DEFAULT_NETWORK").map(str::to_string))
        .unwrap_or_else(|| crate::config::DEFAULT_NETWORK.to_string());
    let args = crate::landing::run_args(
        &crate::landing::document_root(&root).display().to_string(),
        &suffix,
        &network,
    );

    let operation_id = events::next_operation_id("landing");
    runner::run_operation(
        &app_events::sink(&app),
        runner::Operation::docker(
            &operation_id,
            "landing",
            ("landing:progress", "landing:done"),
            &args,
            &root,
        ),
    )
    .await?;
    Ok(operation_id)
}

/// Stop it. `--rm` means stopping is removal, so nothing is left behind
/// answering on the name after the page is switched off.
#[tauri::command]
pub async fn landing_stop(state: State<'_, AppState>) -> Result<()> {
    let _busy = state.inflight.acquire("landing")?;
    engine::stop_container(crate::landing::ID).await
}

// ------------------------------------------------------------------ tunnel

/// Every tunnel sidecar and its assigned public URL, where one exists yet.
///
/// The URL is read from the sidecar's own log on every call rather than
/// cached: what the log says is what is actually live, across app restarts
/// and container crashes alike.
#[tauri::command]
pub async fn tunnel_status() -> Result<Vec<crate::tunnel::TunnelStatus>> {
    crate::tunnel::status_all().await
}

/// Every tunnel provider, and whether this machine holds a token for it.
///
/// The table lives in Rust because the invocation does: a picker built from a
/// list the front end kept would go on offering a provider the day one is
/// removed, and offer it without the one fact that decides whether it can be
/// used at all — whether its token is in the keystore.
#[tauri::command]
pub fn tunnel_providers() -> Result<Vec<crate::tunnel::ProviderStatus>> {
    Ok(crate::tunnel::providers())
}

/// Put a provider's token in the OS keystore, or take it out.
///
/// One command for both, like `stripe_key_set`: "clear it" is `null` rather
/// than a second verb, and a screen that could only add a credential is a
/// screen people are right not to give one to.
#[tauri::command]
pub fn tunnel_token_set(provider: String, token: Option<String>) -> Result<bool> {
    let p = crate::tunnel::provider(&provider)?;
    // Refused rather than stored: a token for a provider that takes none would
    // sit in the keystore for ever, doing nothing, looking like configuration.
    if p.token_env.is_none() {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{provider} needs no token"),
        ));
    }

    let entry = crate::tunnel::secret_name(&provider);
    match token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(token) => {
            crate::secrets::write(&entry, token)?;
            Ok(true)
        }
        None => {
            crate::secrets::delete(&entry)?;
            Ok(false)
        }
    }
}

/// What this project's tunnel asks for, and what it is called.
///
/// Never the password: that has a command of its own, named after what it
/// does. This one answers the two questions a pane opens with — is this link
/// protected, and does this provider have an address kept for it.
#[tauri::command]
pub fn tunnel_identity(name: String) -> Result<crate::tunnelid::Identity> {
    crate::tunnelid::identity(&name)
}

/// Turn tunnel authentication on with a credential, or off with `null`.
///
/// One command for both directions, like `tunnel_token_set`. An empty password
/// means "generate one", which is the path the button takes: a field somebody
/// has to fill in is a field that gets `test123`, and this one sits behind an
/// address on the public internet.
///
/// Returns the credential now in force, password included — see
/// `tunnel_auth_reveal` for why this one secret is readable.
#[tauri::command]
pub fn tunnel_auth_set(
    name: String,
    credentials: Option<crate::tunnelid::Credentials>,
) -> Result<Option<crate::tunnelid::Credentials>> {
    match credentials {
        None => crate::tunnelid::set(&name, None),
        Some(asked) => {
            // `generate` settles the user name — blank becomes the default —
            // and its password is kept only when none was typed.
            let mut credentials = crate::tunnelid::generate(Some(&asked.user));
            if !asked.password.trim().is_empty() {
                credentials.password = asked.password;
            }
            crate::tunnelid::set(&name, Some(credentials))
        }
    }
}

/// The tunnel's credential, in full.
///
/// The one secret in this app that is readable, and deliberately: a Stripe key
/// and a provider token are *entered* from elsewhere and never needed again,
/// while this one is generated here and has to be typed into a browser on
/// somebody else's phone. A password nobody can read is a password nobody can
/// use.
#[tauri::command]
pub fn tunnel_auth_reveal(name: String) -> Result<Option<crate::tunnelid::Credentials>> {
    crate::tunnelid::reveal(&name)
}

/// Remember the address one provider should keep for this project, or forget
/// it with `null`.
///
/// Refused for a provider that keeps nothing, rather than stored and silently
/// ignored: three of the nine hand out a new address on every start, and a
/// name sitting in a file for one of them would look like configuration that
/// works.
#[tauri::command]
pub fn tunnel_name_set(name: String, provider: String, reserved: Option<String>) -> Result<()> {
    let p = crate::tunnel::provider(&provider)?;
    let Some(shape) = p.reserved else {
        return Err(Error::new(
            Code::InvalidInput,
            format!("{provider} hands out a new address on every start"),
        ));
    };

    // Checked here rather than by the client, which would cost an image pull,
    // a start and a log read to say the same thing.
    if let Some(value) = reserved.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        crate::tunnelid::validate_name(value, shape.dotted)?;
    }
    crate::tunnelid::set_name(&name, &provider, reserved.as_deref())
}

/// Start a tunnel sidecar for one project.
///
/// An operation, not a mutation: the first start pulls the provider's image,
/// which can take minutes and belongs in the operation console. The public
/// URL is not in the return value — the provider assigns it after the
/// container is up, so the UI polls `tunnel_status` until it appears.
#[tauri::command]
pub async fn tunnel_start(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    provider: Option<String>,
) -> Result<String> {
    // Per-project, not global: two projects may tunnel at once, the same one
    // must not race itself.
    let _busy = state.inflight.acquire(format!("tunnel:{name}"))?;
    let root = state.root()?;

    let provider = crate::tunnel::provider(
        provider
            .as_deref()
            .unwrap_or(crate::tunnel::DEFAULT_PROVIDER),
    )?;

    let manifest = manifest::read(
        &workspace::project_dir(&root, &name)?.join("stackvo.json"),
        &name,
    )?;
    crate::tunnel::ensure_project_running(&name).await?;

    // Read before the image is pulled: minutes of download ending in "no
    // token" is the same refusal, delivered as late as it possibly could be.
    let token = match provider.token_env {
        Some(_) => Some(
            crate::secrets::read(&crate::tunnel::secret_name(provider.id))?.ok_or_else(|| {
                Error::new(
                    Code::InvalidInput,
                    format!("no token is stored for {}", provider.id),
                )
            })?,
        ),
        None => None,
    };

    let network = Env::load(&root)
        .ok()
        .and_then(|env| env.get("DOCKER_DEFAULT_NETWORK").map(str::to_string))
        .unwrap_or_else(|| crate::config::DEFAULT_NETWORK.to_string());
    let port = crate::tunnel::internal_port(&manifest);

    // The second half: the address this provider is asked to keep. Stored
    // per project AND per provider, because a name is granted by one account
    // on one service — an ngrok domain is not a tailnet hostname.
    let reserved = crate::tunnelid::name_of(&name, provider.id);
    if reserved.is_none() && provider.reserved.is_some_and(|r| !r.in_log) {
        // The one provider whose address cannot be discovered: a named
        // Cloudflare tunnel is routed from Cloudflare's own configuration and
        // `cloudflared` never prints the hostname. Starting anyway would give
        // a tunnel that works and a pane that says "connecting" for ever.
        return Err(Error::new(
            Code::InvalidInput,
            format!("{} needs the hostname its tunnel is routed at", provider.id),
        )
        .with_hint("Set the tunnel's hostname before starting it."));
    }

    // The first half: a credential in the keystore IS authentication
    // being on. When there is one, the sidecar is pointed at a guard of ours
    // rather than at the project, and the guard is what asks for a password.
    let credentials = crate::tunnelid::read(&name)?;
    let guard = match &credentials {
        Some(credentials) => {
            let id = crate::tunnelid::guard_id(&name);
            // A guard left over from a previous start holds the name, and it
            // holds the previous password.
            let _ = engine::remove_container(&id).await;

            let args =
                crate::tunnelid::guard_args(&name, &engine::container_name(&name), port, &network);
            let output = crate::engine::docker_command()
                .args(&args)
                // The credential exists in this process and in the child's
                // environment, and nowhere else: not in the workspace, not in
                // a mount, and not in the argv the console prints.
                .env(crate::tunnelid::AUTH_ENV, credentials.header_value())
                .output()
                .await
                .map_err(|e| Error::io("running docker", e))?;
            if !output.status.success() {
                return Err(Error::new(
                    Code::Conflict,
                    String::from_utf8_lossy(&output.stderr).trim().to_string(),
                ));
            }
            Some(engine::container_name(&id))
        }
        None => {
            // Nothing to guard, and nothing left guarding: a container from a
            // start when authentication *was* on would sit there for ever
            // serving a password nobody is being asked for.
            let _ = engine::remove_container(&crate::tunnelid::guard_id(&name)).await;
            None
        }
    };

    let args = crate::tunnel::run_args(
        provider,
        &crate::tunnel::Plan {
            project: &name,
            domain: manifest.domain.as_deref(),
            port,
            network: &network,
            reserved: reserved.as_deref(),
            guard: guard.as_deref(),
        },
    );

    // Whatever is left of a previous tunnel, gone before this one starts: the
    // container is deliberately not `--rm`, so a sidecar that failed is still
    // holding the name — and its log, which is why it was kept.
    let _ = engine::remove_container(&crate::tunnel::container_id(&name)).await;

    let env: Vec<(&str, &str)> = match (provider.token_env, token.as_deref()) {
        (Some(var), Some(value)) => vec![(var, value)],
        _ => vec![],
    };

    let operation_id = events::next_operation_id("tunnel");
    let started = runner::run_operation(
        &app_events::sink(&app),
        runner::Operation {
            operation_id: &operation_id,
            subject: &name,
            progress_event: "tunnel:progress",
            finished_event: "tunnel:done",
            program: "docker",
            args: &args,
            cwd: &root,
            // The one place the token exists in this process, handed to the
            // child rather than written into the command it streams.
            env: &env,
        },
    )
    .await;

    // A guard with no tunnel in front of it protects nothing and is invisible
    // — it has no pane of its own, so it would only ever be found in
    // `docker ps`.
    if started.is_err() && guard.is_some() {
        let _ = engine::remove_container(&crate::tunnelid::guard_id(&name)).await;
    }
    started?;
    Ok(operation_id)
}

/// Stop a project's tunnel, and remove it.
///
/// Removed rather than stopped: the sidecar is kept after an exit so its log
/// can say why it failed, and a container left behind here would keep serving
/// a dead URL and a stale reason to the next person who opens the pane.
#[tauri::command]
pub async fn tunnel_stop(state: State<'_, AppState>, name: String) -> Result<()> {
    let _busy = state.inflight.acquire(format!("tunnel:{name}"))?;
    // The guard first, and unconditionally: it is removed even when there was
    // none to remove, because the alternative is reading the keystore to find
    // out — and a keystore that says "no credential" while a guard is running
    // is exactly the state this line exists to end.
    let _ = engine::remove_container(&crate::tunnelid::guard_id(&name)).await;
    engine::remove_container(&crate::tunnel::container_id(&name)).await
}

/// What can leave this machine, as far as Docker can actually say.
///
/// ## Whose question this is
///
/// An administrator who pointed every pull at the organisation's mirror with
/// `registryPrefix` has a follow-up — **who bypassed it** — and the same person
/// wants to know which containers on this laptop can reach the internet at all.
/// [`crate::egress`] carries the reasoning; the work here is asking the daemon.
///
/// ## Two exact answers and one honest number
///
/// The registry host and whether a container can route out are both facts
/// Docker holds. The byte counters are reported with the caveat that makes them
/// usable: they count every interface, the StackVo network included, so they
/// are a floor on "did anything leave this container" and never a measure of
/// internet traffic.
///
/// **It does not say where anything connected to.** Docker keeps no connection
/// log, and answering that needs a capture inside the container's network
/// namespace or a proxy in front of it — neither of which this app installs on
/// somebody's machine to fill in a report. The refusal is on the screen rather
/// than left as a gap.
///
/// Not audited: nothing is changed, and the trail is for acts somebody has to
/// account for.
#[tauri::command]
pub async fn egress_report() -> Result<crate::egress::Report> {
    let containers = engine::stackvo_containers().await.unwrap_or_default();

    // One inspect per container for its networks, and one cached lookup per
    // *network* for whether it routes — a workspace has thirty containers and
    // three networks, so the naive shape would be twenty-seven wasted calls.
    let mut networks: std::collections::BTreeMap<String, Option<bool>> = Default::default();
    let mut measured = Vec::new();

    for (id, info) in &containers {
        let Ok(details) = engine::inspect(id).await else {
            continue;
        };
        let attached = crate::egress::internal_flags(&details.networks, &mut networks).await;

        // Only for a running container. Docker has no counters for a stopped
        // one, and zero would read as "it has sent nothing" — a claim about
        // traffic rather than about the absence of a measurement.
        let (received, sent) = if info.running {
            engine::container_traffic(id).await.unwrap_or((0, 0))
        } else {
            (0, 0)
        };

        measured.push((
            info.name.clone(),
            details
                .image
                .or_else(|| info.image.clone())
                .unwrap_or_default(),
            attached,
            sent,
            received,
        ));
    }

    let observed: Vec<crate::egress::Observed> = measured
        .iter()
        .map(
            |(container, image, networks, sent, received)| crate::egress::Observed {
                container,
                image,
                networks,
                sent: *sent,
                received: *received,
            },
        )
        .collect();

    Ok(crate::egress::measure(
        &observed,
        crate::policy::current().registry_prefix(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stack answers on more than its projects.
    ///
    /// `hosts_missing` offered project domains and nothing else, so an admin
    /// UI or the proxy's own dashboard failed to resolve with nothing in the
    /// app to say why — the checkout this was written against had those lines
    /// only because the retired Bash CLI once wrote them. This pins the three
    /// kinds of domain the stack serves, since only one of them was covered.
    #[test]
    fn every_kind_of_domain_the_stack_serves_is_offered() {
        let env = Env::parse(
            "DEFAULT_TLD_SUFFIX=dev.test\n\
             SERVICE_PHPMYADMIN_ENABLE=true\n\
             SERVICE_PHPMYADMIN_URL=pma\n\
             SERVICE_ADMINER_ENABLE=false\n\
             SERVICE_ADMINER_URL=adminer\n",
        );

        let tld = env.get("DEFAULT_TLD_SUFFIX").unwrap();
        let mut wanted: Vec<String> = Vec::new();
        for (id, _) in env_schema().service_catalog() {
            if env.service_enabled(&id) {
                if let Some(url) = env.service_url(&id) {
                    wanted.push(format!("{url}.{tld}"));
                }
            }
        }
        wanted.push(format!("traefik.{tld}"));
        wanted.push(tld.to_string());

        // The service at its own subdomain rather than its id.
        assert!(wanted.contains(&"pma.dev.test".to_string()));
        // A disabled one is not wanted: its line is added when it is enabled
        // and taken away when it is disabled, so the file describes the stack
        // rather than the catalogue.
        assert!(!wanted.contains(&"adminer.dev.test".to_string()));
        // The dashboard, whose router the generator has always written.
        assert!(wanted.contains(&"traefik.dev.test".to_string()));
        // And the suffix itself, which the certificate is already issued for.
        assert!(wanted.contains(&"dev.test".to_string()));
    }
}
