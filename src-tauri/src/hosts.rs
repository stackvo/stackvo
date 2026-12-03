//! Reading and rewriting the system hosts file.
//!
//! The web UI could only ever read this, through a read-only bind mount at
//! `/host/etc/hosts`, so the README's `sudo tee -a /etc/hosts` step stayed
//! manual. Here it is read directly, and [`apply`] rewrites only the lines
//! between [`BLOCK_START`] and [`BLOCK_END`] through an elevated copy; anything
//! outside the marker block is the user's and survives untouched.

use crate::config::Env;
use crate::contracts::env_schema;
use crate::engine;
use crate::error::Result;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Lines between these markers are ours to rewrite. Anything outside is the
/// user's and must survive untouched.
pub const BLOCK_START: &str = "# >>> stackvo >>>";
pub const BLOCK_END: &str = "# <<< stackvo <<<";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsEntry {
    pub ip: String,
    pub domain: String,
    pub configured: bool,
    pub managed_by_stackvo: bool,
}

/// Where the hosts file is, or where a test says it is.
///
/// `STACKVO_HOSTS_PATH` is a seam, and the same one `STACKVO_ROOT` is: without
/// it the only way to exercise [`apply`] is to overwrite the real
/// `/etc/hosts`, so "the privilege paths never ran on Windows or
/// Linux" — could only ever be closed by trusting the code. With it, the plan,
/// the write and the marker block round-trip against a temporary file on every
/// platform CI runs, which is all three.
///
/// It is read on every call rather than cached: a test that sets it after this
/// module has been touched once would otherwise write to the real file.
pub fn hosts_path() -> PathBuf {
    if let Ok(from_env) = std::env::var("STACKVO_HOSTS_PATH") {
        if !from_env.trim().is_empty() {
            return PathBuf::from(from_env.trim());
        }
    }
    if cfg!(target_os = "windows") {
        PathBuf::from(r"C:\Windows\System32\drivers\etc\hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}

fn read_raw() -> Option<String> {
    std::fs::read_to_string(hosts_path()).ok()
}

/// Every domain currently mapped, plus whether it sits inside our marker block.
///
/// A hosts line is `<ip> <name> [name…]`, comments start with `#`. Multiple
/// names per line are common (`127.0.0.1 localhost broadcasthost`) and the old
/// substring check in `isDomainConfigured` got those wrong — it looked for the
/// domain anywhere in the file, so `foo.loc` matched a commented-out
/// `#foo.loc` line and reported it configured.
pub fn mapped_domains() -> (HashSet<String>, HashSet<String>) {
    let mut all = HashSet::new();
    let mut managed = HashSet::new();

    let Some(text) = read_raw() else {
        return (all, managed);
    };

    let mut inside_block = false;
    for raw in text.lines() {
        let line = raw.trim();

        if line == BLOCK_START {
            inside_block = true;
            continue;
        }
        if line == BLOCK_END {
            inside_block = false;
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // Strip a trailing comment before splitting into fields.
        let content = line.split('#').next().unwrap_or("").trim();
        let mut fields = content.split_whitespace();
        let Some(_ip) = fields.next() else { continue };

        for name in fields {
            all.insert(name.to_ascii_lowercase());
            if inside_block {
                managed.insert(name.to_ascii_lowercase());
            }
        }
    }

    (all, managed)
}

/// Resolve status for a set of domains in one pass.
pub fn status_for(domains: &[String]) -> Vec<HostsEntry> {
    let (all, managed) = mapped_domains();

    domains
        .iter()
        .map(|d| {
            let key = d.to_ascii_lowercase();
            HostsEntry {
                ip: "127.0.0.1".into(),
                configured: all.contains(&key),
                managed_by_stackvo: managed.contains(&key),
                domain: d.clone(),
            }
        })
        .collect()
}

// ---------------------------------------------------------------- writing

/// What a proposed change would do, for the user to approve before elevating.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsPlan {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    /// The exact text that would replace the file. Shown as a diff, and it is
    /// what actually gets written — no second computation that could differ.
    pub preview: String,
    /// The file as it stands, so the UI can diff against it rather than guess
    /// which lines are new.
    pub current: String,
    pub changed: bool,
    pub path: String,
}

/// Rewrite only the StackVo-managed block, leaving everything else byte-exact.
///
/// The user's hosts file routinely carries work entries, VPN overrides and
/// hand-written comments. Rewriting the whole file from a domain list would be
/// simple and would also, eventually, cost somebody an afternoon.
/// Is this a hostname we are willing to write into `/etc/hosts`?
///
/// The pattern is the one `contracts/project.schema.json` already specifies for
/// `domain`: labels of alphanumerics and hyphens, not starting or ending with a
/// hyphen, at least two of them, 3–253 characters. The contract knew; this code
/// was not asking.
///
/// Why it matters more here than anywhere else: `plan_text` interpolates the
/// value into a line of the hosts file, and `apply` then writes that file with
/// administrator rights. A domain containing a newline does not corrupt the
/// file — it adds a *valid extra entry*, so `evil.loc\n127.0.0.1\tgithub.com`
/// silently points github.com at localhost. Staging the text in a temp file and
/// copying it under elevation defends against shell injection, which is a
/// different problem from content injection.
pub fn is_valid_domain(domain: &str) -> bool {
    if domain.len() < 3 || domain.len() > 253 {
        return false;
    }

    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }

    labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    })
}

/// A hostname, or a wildcard covering exactly one label beneath it.
///
/// One definition, because there were nearly two: the manifest decides whether
/// an alias may be written, the certificate module decides whether it may be a
/// SAN, and the two agreeing by coincidence is how `*.shop.loc` comes to be
/// accepted in a file and dropped on the way to mkcert.
///
/// RFC 6125 puts the star in the leftmost label and nowhere else, which is also
/// exactly what [`crate::certs::san_covers`] matches on and what mkcert issues.
/// `*.*.shop.loc` and `api.*.shop.loc` are not wildcards, they are hostnames
/// with an asterisk in them.
pub fn is_valid_wildcard_or_domain(value: &str) -> bool {
    match value.strip_prefix("*.") {
        Some(rest) => is_valid_domain(rest),
        None => is_valid_domain(value),
    }
}

/// Reject the whole request if any domain is malformed.
///
/// Not "filter out the bad ones": a caller that asked for four domains and got
/// three has been silently given something it did not ask for, and that is the
/// failure mode this project keeps finding in the shell implementation.
fn check_domains(domains: &[String]) -> crate::error::Result<()> {
    use crate::error::{Code, Error};

    for domain in domains {
        if !is_valid_domain(domain) {
            return Err(Error::new(
                Code::InvalidInput,
                format!("{domain:?} is not a valid hostname"),
            )
            .with_hint(crate::hints::HOSTNAME_CHARSET));
        }
    }
    Ok(())
}

pub fn plan_text(original: &str, add: &[String], remove: &[String]) -> String {
    let newline = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut before: Vec<&str> = Vec::new();
    let mut managed: Vec<String> = Vec::new();
    let mut after: Vec<&str> = Vec::new();

    let mut section = 0; // 0 = before block, 1 = inside, 2 = after
    for raw in original.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = line.trim();

        if trimmed == BLOCK_START {
            section = 1;
            continue;
        }
        if trimmed == BLOCK_END {
            section = 2;
            continue;
        }

        match section {
            0 => before.push(line),
            1 => managed.push(line.to_string()),
            _ => after.push(line),
        }
    }

    // Domains currently in our block.
    let mut domains: Vec<String> = managed
        .iter()
        .filter_map(|line| {
            let content = line.split('#').next()?.trim();
            let mut fields = content.split_whitespace();
            fields.next()?; // ip
            fields.next().map(|d| d.to_ascii_lowercase())
        })
        .collect();

    let removing: Vec<String> = remove.iter().map(|d| d.to_ascii_lowercase()).collect();
    domains.retain(|d| !removing.contains(d));

    for domain in add {
        let key = domain.to_ascii_lowercase();
        if !domains.contains(&key) {
            domains.push(key);
        }
    }
    domains.sort();
    domains.dedup();

    let mut out: Vec<String> = before.iter().map(|s| s.to_string()).collect();

    // Drop trailing blanks so repeated edits do not accumulate empty lines.
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }

    if !domains.is_empty() {
        out.push(String::new());
        out.push(BLOCK_START.to_string());
        out.push("# Managed by StackVo Desktop. Edits inside this block are overwritten.".into());
        for domain in &domains {
            out.push(format!("127.0.0.1\t{domain}"));
        }
        out.push(BLOCK_END.to_string());
    }

    for line in after {
        out.push(line.to_string());
    }

    let mut text = out.join(newline);
    if !text.ends_with(newline) {
        text.push_str(newline);
    }
    text
}

/// Build the plan without touching anything.
pub fn plan(add: &[String], remove: &[String]) -> crate::error::Result<HostsPlan> {
    check_domains(add)?;
    check_domains(remove)?;

    let path = hosts_path();
    let original = read_raw().unwrap_or_default();
    let preview = plan_text(&original, add, remove);

    Ok(HostsPlan {
        changed: preview != original,
        add: add.to_vec(),
        remove: remove.to_vec(),
        preview,
        current: original,
        path: path.display().to_string(),
    })
}

/// Apply the plan, prompting for administrator rights.
///
/// This is the one place the app asks for elevation, and it does exactly one
/// thing: replace `/etc/hosts` with text the user has already seen. It replaces
/// the README's `echo "127.0.0.1 x.loc" | sudo tee -a /etc/hosts` step.
pub fn apply(add: &[String], remove: &[String]) -> crate::error::Result<HostsPlan> {
    use crate::error::{Code, Error};

    let plan = plan(add, remove)?;
    if !plan.changed {
        return Ok(plan);
    }

    let path = hosts_path();

    // Write the new contents to a temp file first, so the elevated step is a
    // plain copy rather than a shell heredoc carrying user-supplied domains.
    //
    // Into a private directory, not onto a fixed name in a shared `/tmp`: root
    // copies this file over `/etc/hosts`, so whoever can put bytes at that path
    // in the window before the copy chooses what `/etc/hosts` says. See
    // `elevate::staging_dir`.
    let stage = crate::elevate::staging_dir("hosts")?;
    let staged = stage.join("hosts");
    std::fs::write(&staged, &plan.preview).map_err(|e| Error::io("staging the hosts file", e))?;

    let backup = stage.join("backup");
    if let Ok(original) = std::fs::read_to_string(&path) {
        let _ = std::fs::write(&backup, original);
    }

    // Asked for without a password first, and this is not an optimisation.
    //
    // The elevated path was unconditional, so the app raised a polkit dialog or
    // a UAC prompt even where the file was already ours to write — a root
    // shell, a CI runner, a machine whose administrator made `/etc/hosts`
    // group-writable on purpose. A password prompt that cannot change the
    // outcome is one that teaches people to type their password at anything
    // that asks, which is the opposite of what a single elevation point is for.
    //
    // It is also what makes this testable at all: with `STACKVO_HOSTS_PATH`
    // pointing at a temporary file, this branch is the one that runs, on every
    // platform, without a prompt nobody could answer in CI.
    let ok = write_in_place(&path, &plan.preview) || elevated_here(&staged, &path)?;
    let _ = std::fs::remove_dir_all(&stage);

    if !ok {
        return Err(
            Error::new(Code::PermissionDenied, "The hosts file was not updated.")
                .with_hint(crate::hints::HOSTS_NEEDS_ADMIN),
        );
    }

    Ok(plan)
}

/// [`elevated_copy`], unless we were pointed at a file by `STACKVO_HOSTS_PATH`.
///
/// **A test must never be able to raise a password dialog**, and this is what
/// makes the sentence above `write_in_place` — "this branch is the one that
/// runs, on every platform, without a prompt nobody could answer in CI" —
/// something other than a hope. It was a hope, and it cost a hung suite: on a
/// busy machine `hosts_roundtrip` fell through to the elevated path, macOS put
/// up `osascript`'s administrator dialog behind every other window, and the
/// whole `cargo test` sat at 0% CPU until it was killed. That is the
/// failure exactly — a hanging suite looks like a slow one — one seam over.
///
/// The refusal is the honest answer as well as the safe one. The seam exists
/// precisely to point this at a file we may write; being unable to write it is
/// a broken test rather than a reason to ask a human for a password, and the
/// error says which.
fn elevated_here(from: &Path, to: &Path) -> crate::error::Result<bool> {
    // The refusal is about a *dialog*, not about the seam. A stubbed elevator
    // cannot raise one, and refusing anyway made the one test that exercises
    // this branch unable to reach it — `elevate_probe.rs` sets the hosts path
    // precisely so the unprivileged write fails first, which is the whole shape
    // of the thing it is checking. The guard below was written later, to stop a
    // suite that hung on a real `osascript` prompt, and it took that test with
    // it: green here, red on CI, for as long as nobody ran the Linux branch.
    //
    // So the exemption is as narrow as the problem: the elevator has to have
    // been replaced by a file this process can see. It relaxes a guard that only
    // ever applies when `STACKVO_HOSTS_PATH` is already set — a seam no shipped
    // build has — so it cannot widen anything a user is standing in front of.
    let stubbed = std::env::var_os("STACKVO_ELEVATOR_STUB").is_some();
    if !stubbed && std::env::var_os("STACKVO_HOSTS_PATH").is_some() {
        return Err(crate::error::Error::new(
            crate::error::Code::PermissionDenied,
            format!(
                "STACKVO_HOSTS_PATH points at {} and it could not be written; \
                 refusing to ask for a password for a file a test owns",
                to.display()
            ),
        ));
    }
    elevated_copy(from, to)
}

/// Replace the file's contents without asking anybody, if we already may.
///
/// Opened and truncated rather than written through [`crate::atomic::write`],
/// and the difference matters here in a way it does not anywhere else this app
/// writes: an atomic write replaces the *inode*, so the new `/etc/hosts` would
/// carry the mode and owner of whatever this process created rather than the
/// ones the system set. A hosts file that lands as `0600 developer:staff` is a
/// hosts file the resolver may still read and the next tool will not — and it
/// is not a mistake that announces itself.
///
/// The cost is that this is not atomic, which the elevated `cp` below is not
/// either. `apply` has already written the previous contents to a backup, and
/// the read-back is what turns "the write claimed to succeed" into "the file
/// says what we meant".
fn write_in_place(path: &Path, contents: &str) -> bool {
    use std::io::Write;

    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
    else {
        return false;
    };
    if file.write_all(contents.as_bytes()).is_err() || file.flush().is_err() {
        return false;
    }
    drop(file);

    std::fs::read_to_string(path).is_ok_and(|written| written == contents)
}

/// Copy `from` over `to` with administrator rights.
///
/// The domains live inside the staged file's contents, not in this command line.
/// The paths still do, though — `from` is under `TMPDIR` and `to` comes from
/// `hosts_path()` — so they are passed as separate arguments rather than
/// hand-quoted into one string. `elevate::run` explains why that stopped being
/// the caller's job.
#[cfg(target_os = "macos")]
fn elevated_copy(from: &Path, to: &Path) -> crate::error::Result<bool> {
    // The elevation itself lives in `elevate`, which is the one place in this
    // app that asks for a password — and the place where letting a child
    // process ask for one instead hung the whole app.
    crate::elevate::run(&[
        "/bin/cp",
        &from.display().to_string(),
        &to.display().to_string(),
    ])
    .map_err(|e| e.with_hint(crate::hints::HOSTS_NOT_REPLACED))
}

/// The polkit half used to be written out here, exit codes and all, and there
/// is now a second caller — `dns::install` writes a resolver drop-in the same
/// way. Two copies of "126 means the dialog was dismissed" is one copy too
/// many, so the pkexec call moved to `elevate::run` beside the macOS one and
/// this is the same three facts it always was.
#[cfg(target_os = "linux")]
fn elevated_copy(from: &Path, to: &Path) -> crate::error::Result<bool> {
    crate::elevate::run(&["cp", &from.display().to_string(), &to.display().to_string()])
        .map_err(|e| e.with_hint(crate::hints::HOSTS_NOT_REPLACED))
}

#[cfg(target_os = "windows")]
fn elevated_copy(from: &Path, to: &Path) -> crate::error::Result<bool> {
    use crate::error::{Code, Error};

    // PowerShell's -Verb RunAs raises the UAC prompt.
    let command = format!(
        "Start-Process -FilePath cmd -ArgumentList '/c copy /Y \"{}\" \"{}\"' -Verb RunAs -Wait",
        from.display(),
        to.display()
    );

    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &command])
        .output()
        .map_err(|e| Error::io("running powershell", e))?;

    if output.status.success() {
        Ok(true)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("canceled") || stderr.contains("cancelled") {
            Ok(false)
        } else {
            Err(Error::new(Code::PermissionDenied, stderr.to_string()))
        }
    }
}

/// Whether a service's hosts line should be added, removed, or left alone.
///
/// Split out because it decides whether the user is asked for a password. Every
/// hosts write shows the system prompt and there is no way around it, so a
/// toggle that would change nothing must reach no further than this function.
///
/// Returns `(add, remove)` as a pair of flags, or `None` for "do nothing".
pub(crate) fn host_sync_action(
    enabled: bool,
    configured: bool,
    managed: bool,
) -> Option<(Option<()>, Option<()>)> {
    match (enabled, configured, managed) {
        // On and unresolvable: the admin UI would open on nothing.
        (true, false, _) => Some((Some(()), None)),
        // Off, resolvable, and ours to remove.
        (false, true, true) => Some((None, Some(()))),
        // Everything else — including a line somebody wrote by hand, which
        // stays even when the service is switched off.
        _ => None,
    }
}

/// Add or remove a service's hosts line as it is switched on and off.
///
/// Enabling wrote the route and started the container but left the name
/// unresolvable, so the admin UI opened on nothing. Listing every catalogue
/// service instead was the other extreme: thirteen lines for a stack running
/// three, which is the clutter this avoids.
///
/// Elevation is the constraint. Every write shows the system's authentication
/// prompt and there is no way around it, so this asks only when the file would
/// actually change — toggling a service whose line is already right costs
/// nothing, and the prompt lands while the user is still looking at the button
/// they pressed.
///
/// A failure here is reported, not fatal: the service is running either way,
/// and the Domain pane lists what is still missing.
pub(crate) async fn sync_service_host(
    root: &std::path::Path,
    service: &str,
    enabled: bool,
) -> Result<()> {
    let env = Env::load(root)?;
    let tld = env.tld_suffix();
    let Some(url) = env.service_url(service) else {
        return Ok(());
    };
    let domain = format!("{url}.{tld}");

    let configured = status_for(std::slice::from_ref(&domain))
        .first()
        .is_some_and(|e| e.configured);

    // Only what StackVo wrote comes back out. A line somebody added by hand
    // stays, even for a service being turned off.
    let managed = mapped_domains().1.contains(&domain.to_ascii_lowercase());

    let Some((add, remove)) = host_sync_action(enabled, configured, managed) else {
        return Ok(());
    };

    apply(
        &add.map(|_| domain.clone()).into_iter().collect::<Vec<_>>(),
        &remove.map(|_| domain).into_iter().collect::<Vec<_>>(),
    )
    .map(|_| ())
}

/// The domains this stack serves that `/etc/hosts` does not resolve.
///
/// Shared with the doctor, which had its own copy of the projects-only version.
/// Two answers to "what is missing" is how the panel people open when something
/// is wrong ends up reporting less than the dashboard does.
///
/// `status_for` is what the hosts dialog itself reads, so "missing" here cannot
/// mean something different from "missing" there either.
pub(crate) async fn missing_hosts(root: &std::path::Path) -> Vec<String> {
    let split = missing_hosts_by_owner(root).await;
    split.core.into_iter().chain(split.rest).collect()
}

/// The same list, split by whether the stack can be reached at all without it.
#[derive(Debug, Default)]
pub(crate) struct MissingHosts {
    /// The two names the stack itself is addressed through.
    pub core: Vec<String>,
    /// Everything else: a service's admin UI, a project's domain.
    pub rest: Vec<String>,
}

/// Which missing names hold the gate, and which are just missing.
///
/// The line is drawn at "is the stack reachable at all". `<suffix>` and
/// `traefik.<suffix>` are the address of the thing itself and there is no
/// getting to anything without them, which is why a gate that numbered them as
/// a step and then closed over them had listed a requirement it did not
/// require.
///
/// Everything else is a specific thing being unreachable. A service's admin UI
/// is offered when that service is switched on (`sync_service_host`), a
/// project's domain on the pages that own the project — both belong in the
/// file, neither is a reason to refuse to open the app. That distinction was
/// wrong here once already, in the other direction: the first version of this
/// split blocked on every enabled service's UI too, which would have held the
/// whole app shut over phpMyAdmin.
///
/// ## A name answered by DNS is not a name missing from a file
///
/// E-1's whole point is that a suffix can resolve without a line per project.
/// A machine that asks the responder and gets an answer has every name under
/// that suffix already — so counting them as missing would nag somebody about
/// the file they just stopped needing, and, worse, hold the first-run gate shut
/// over two names that resolve.
///
/// The check is two cheap local facts — is this machine pointed at us, and is
/// anything listening — and never a lookup per domain: a name that does *not*
/// resolve costs a resolver timeout, and this runs on the way to a screen.
pub(crate) async fn missing_hosts_by_owner(root: &std::path::Path) -> MissingHosts {
    let core = core_domains(root);
    let is_core: std::collections::HashSet<String> =
        core.iter().map(|d| d.to_ascii_lowercase()).collect();

    let suffix = crate::certs::suffix(root);
    let answered_by_dns = crate::dns::covers(&suffix);
    let tld = crate::dns::tld_of(&suffix).map(|tld| format!(".{tld}"));

    let mut out = MissingHosts::default();
    for entry in status_for(&wanted_domains(root).await) {
        if entry.configured {
            continue;
        }
        if answered_by_dns {
            let name = entry.domain.to_ascii_lowercase();
            if tld.as_deref().is_some_and(|tld| {
                name.ends_with(tld) || Some(name.as_str()) == tld.strip_prefix('.')
            }) {
                continue;
            }
        }
        if is_core.contains(&entry.domain.to_ascii_lowercase()) {
            out.core.push(entry.domain);
        } else {
            out.rest.push(entry.domain);
        }
    }
    out
}

/// The admin UI of every service whose name is worth asking about.
///
/// **Running, or already written down.** Not "enabled" — that was the bug, and
/// it was the same bug in three places before it was stated properly.
/// `SERVICE_X_ENABLE` decides whether a service is *in* the compose profile,
/// and phpMyAdmin and RabbitMQ ship switched on, so a fresh install with
/// nothing ever started was told two hosts entries were missing. They were, in
/// the sense that the file did not contain them; they were also the addresses
/// of two containers that did not exist.
///
/// The "or already written down" half is what keeps this one list rather than
/// two. A stopped service that has a line stays in the answer, so nothing ever
/// offers to delete it as stale, and the file's own contents never become a
/// thing to argue with. Without that, "what should be here" and "what is not
/// junk" needed separate definitions — and the version of this that had two
/// definitions is exactly how the settings pane went on listing names the
/// dashboard had stopped listing.
///
/// Toggling a service on still writes its line eagerly (`sync_service_host`),
/// and that is not the same thing: a button somebody pressed may act on intent,
/// an unsolicited list may not.
async fn service_domains(root: &std::path::Path) -> Vec<String> {
    let Ok(env) = Env::load(root) else {
        return Vec::new();
    };

    // A dead engine means nothing is running, which is the right answer here
    // rather than a reason to fail.
    let running: std::collections::HashSet<String> = engine::stackvo_containers()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, c)| c.running)
        .map(|(id, _)| id)
        .collect();
    let (_, managed) = mapped_domains();

    // A migrated workspace's services are in the table, not in `.env`, and this
    // function only ever read `.env`. So on such a machine phpMyAdmin got a
    // Traefik router and a certificate SAN and **no hosts line** — the browser
    // never resolved the name, and everything downstream looked correct.
    //
    // Same rule as `service_source`: the table when there is one, `.env` when
    // there is not. No union of the two — a name that came from state the user
    // has already replaced is the drift the table exists to end.
    match instance_domains(root, &env, &running, &managed) {
        Some(domains) => domains,
        None => service_domains_from(&env, &running, &managed),
    }
}

/// The domains a migrated workspace answers on, or `None` when it has not
/// migrated.
///
/// The subdomain comes from the package manifest and the *name* from
/// [`crate::instances::Instance::domain`], so a second instance of phpMyAdmin is
/// `phpmyadmin-5-2` rather than a second claim on `phpmyadmin` — the thing that
/// kept twelve packages single-instance.
fn instance_domains(
    root: &std::path::Path,
    env: &Env,
    running: &std::collections::HashSet<String>,
    managed: &std::collections::HashSet<String>,
) -> Option<Vec<String>> {
    if !crate::instances::path(root).exists() {
        return None;
    }
    let table = crate::instances::Table::load(root).ok()?;
    let tree = crate::market::catalogue(root).ok()?;
    let tld = env.tld_suffix();

    Some(
        table
            .instances
            .iter()
            .filter(|instance| instance.enabled)
            .filter_map(|instance| {
                let manifest = tree.load(&instance.service, &instance.version).ok()?;
                let url = manifest.url.as_ref()?;
                Some((instance.id.clone(), instance.domain(&url.subdomain, &tld)))
            })
            // The same two reasons a name is wanted as on the `.env` path: the
            // container is up, or the hosts file already carries the line and
            // taking it away would break a tab somebody has open.
            .filter(|(id, domain)| {
                running.contains(id) || managed.contains(&domain.to_ascii_lowercase())
            })
            .map(|(_, domain)| domain)
            .collect(),
    )
}

/// The decision itself, with both ambient reads passed in.
///
/// Split out because the test that guards this rule **was not hermetic** and
/// nobody noticed for as long as it only ever ran where the rule was already
/// satisfied. It called the whole chain, which reaches the real Docker daemon
/// and the real `/etc/hosts`, and asserted that a fresh install asks for
/// nothing but the two core names. That is true on a CI runner with no StackVo
/// containers. On the machine of anyone actually running the stack, phpMyAdmin
/// and RabbitMQ *are* running, so they are correctly included and the test
/// fails — reporting a bug in the code when the bug is in the test.
///
/// A test that only passes where the daemon is idle is a test the maintainer
/// cannot run. Both inputs are arguments now, so the rule can be checked
/// against a stated world rather than against whichever one the machine
/// happens to be in.
pub(crate) fn service_domains_from(
    env: &Env,
    running: &std::collections::HashSet<String>,
    managed: &std::collections::HashSet<String>,
) -> Vec<String> {
    let tld = env.tld_suffix();

    env_schema()
        .service_catalog()
        .into_iter()
        .filter_map(|(id, _)| env.service_url(&id).map(|url| (id, format!("{url}.{tld}"))))
        .filter(|(id, domain)| {
            running.contains(id) || managed.contains(&domain.to_ascii_lowercase())
        })
        .map(|(_, domain)| domain)
        .collect()
}

/// The two names the stack answers on before anything else exists.
///
/// `<suffix>` because `certs::required_domains` issues for the bare name as
/// well as the wildcard, so the app already holds that it should answer, and
/// `traefik.<suffix>` because `routes.yml` has always written that router while
/// nothing ever offered the entry that makes it reachable.
///
/// Exactly these two. Anything that can be switched off is not the address of
/// the stack.
pub(crate) fn core_domains(root: &std::path::Path) -> Vec<String> {
    let Ok(env) = Env::load(root) else {
        return Vec::new();
    };
    let tld = env.tld_suffix();

    let mut out = vec![tld.to_string(), format!("traefik.{tld}")];
    out.retain(|d| is_valid_domain(d));
    out
}

/// Every domain the file should carry.
///
/// The one answer, used by the settings pane, the dashboard banner and the
/// preflight gate alike. There were briefly two — a wide one for deciding what
/// in the file is stale and a narrow one for what to warn about — and the two
/// disagreed in the way two definitions of the same thing always do: the
/// dashboard stopped naming phpMyAdmin and the settings pane went on listing
/// it, on a machine where it had never run.
pub(crate) async fn wanted_domains(root: &std::path::Path) -> Vec<String> {
    let mut wanted: Vec<String> = crate::inventory::list_projects(root)
        .await
        .unwrap_or_default()
        .into_iter()
        .flat_map(|p| {
            // The main domain and every alias a hosts file can express. A
            // wildcard is deliberately not here and is not an omission: no
            // hosts file resolves one, so listing it would put a line in the
            // "missing" report that no button could ever fix. It is reported
            // as unresolvable in its own right — see `project_hostnames`.
            p.domain
                .into_iter()
                .chain(
                    p.manifest
                        .extra_hostnames()
                        .into_iter()
                        .filter(|a| crate::manifest::resolves_through_hosts(a)),
                )
                .collect::<Vec<_>>()
        })
        .collect();

    // Everything the stack itself answers on, from the two functions that know.
    // Restating the suffix and the proxy here — as this used to — is how the
    // gate and the dashboard come to disagree about what the stack needs.
    wanted.extend(core_domains(root));
    wanted.extend(service_domains(root).await);

    // A malformed domain would be refused by the writer for the whole batch,
    // taking every valid line with it.
    wanted.retain(|d| is_valid_domain(d));
    wanted.sort();
    wanted.dedup();
    wanted
}

#[cfg(test)]
mod tests {

    /// The bug this guards, verified before it was fixed: a domain carrying a
    /// newline does not corrupt the hosts file — it appends a second, perfectly
    /// valid entry. `apply` then writes that file with administrator rights, so
    /// `shop.loc\n127.0.0.1\tgithub.com` quietly points github.com at
    /// localhost.
    #[test]
    fn a_newline_in_a_domain_cannot_inject_a_hosts_entry() {
        let evil = "shop.loc\n127.0.0.1\tgithub.com".to_string();

        // It really would have been written, had planning not refused.
        let injected = plan_text("127.0.0.1\tlocalhost\n", std::slice::from_ref(&evil), &[]);
        assert!(
            injected.contains("github.com"),
            "the injection is real, so the guard has something to guard"
        );

        assert!(plan(std::slice::from_ref(&evil), &[]).is_err());
        assert!(plan(&[], &[evil]).is_err());
    }

    #[test]
    fn hostnames_follow_the_contract_pattern() {
        for ok in ["shop.loc", "api.oxoeashop.test", "a-b.c-d.loc", "x1.y2"] {
            assert!(is_valid_domain(ok), "{ok} should be accepted");
        }
        for bad in [
            "",                    // nothing
            "loc",                 // a single label is not a domain here
            "shop..loc",           // empty label
            "-shop.loc",           // leading hyphen
            "shop-.loc",           // trailing hyphen
            "shop.loc extra",      // whitespace — a second field on the line
            "shop.loc\t127.0.0.1", // a tab does the same
            "shop.loc\n127.0.0.1", // the injection primitive
            "shop.loc#comment",    // would comment out what follows
            "üzüm.loc",            // non-ASCII; punycode is the caller's job
        ] {
            assert!(!is_valid_domain(bad), "{bad:?} should be rejected");
        }
        assert!(
            !is_valid_domain(&format!("{}.loc", "a".repeat(64))),
            "label cap"
        );
        assert!(!is_valid_domain(&"a.".repeat(200)), "length cap");
    }

    /// A request with one bad entry fails whole, rather than quietly applying
    /// the rest — the caller would have no way to learn what was dropped.
    #[test]
    fn one_bad_domain_rejects_the_whole_request() {
        let result = plan(&["good.loc".into(), "bad domain".into()], &[]);
        assert!(result.is_err());
        assert_eq!(result.unwrap_err().code, crate::error::Code::InvalidInput);
    }

    use super::*;

    /// Same parsing rules, against an in-memory file, so the assertions do not
    /// depend on the developer's real /etc/hosts.
    fn parse(text: &str) -> (HashSet<String>, HashSet<String>) {
        let mut all = HashSet::new();
        let mut managed = HashSet::new();
        let mut inside = false;

        for raw in text.lines() {
            let line = raw.trim();
            if line == BLOCK_START {
                inside = true;
                continue;
            }
            if line == BLOCK_END {
                inside = false;
                continue;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let content = line.split('#').next().unwrap_or("").trim();
            let mut fields = content.split_whitespace();
            if fields.next().is_none() {
                continue;
            }
            for name in fields {
                all.insert(name.to_ascii_lowercase());
                if inside {
                    managed.insert(name.to_ascii_lowercase());
                }
            }
        }
        (all, managed)
    }

    const SAMPLE: &str = r#"
127.0.0.1	localhost broadcasthost
# 127.0.0.1  commented-out.loc
127.0.0.1  live.loc   # trailing comment
# >>> stackvo >>>
127.0.0.1  managed.loc
# <<< stackvo <<<
"#;

    #[test]
    fn a_commented_line_is_not_a_mapping() {
        // The old substring check reported this as configured.
        let (all, _) = parse(SAMPLE);
        assert!(!all.contains("commented-out.loc"));
        assert!(all.contains("live.loc"));
    }

    #[test]
    fn multiple_names_on_one_line_all_count() {
        let (all, _) = parse(SAMPLE);
        assert!(all.contains("localhost"));
        assert!(all.contains("broadcasthost"));
    }

    #[test]
    fn trailing_comments_are_stripped() {
        let (all, _) = parse(SAMPLE);
        assert!(!all.contains("#"));
        assert!(!all.iter().any(|d| d.contains("trailing")));
    }

    #[test]
    fn marker_block_membership_is_tracked() {
        let (all, managed) = parse(SAMPLE);
        assert!(managed.contains("managed.loc"));
        assert!(!managed.contains("live.loc"));
        assert!(all.contains("managed.loc"));
    }

    /// Every hosts write shows the system's password prompt, so the question
    /// this table answers is "does the user get asked". A toggle that would
    /// change nothing must not.
    #[test]
    fn a_hosts_prompt_only_happens_when_the_file_would_change() {
        // Enabled and unresolvable: add it — otherwise the admin UI opens on
        // a name that does not resolve, which is the bug this exists for.
        assert!(host_sync_action(true, false, false).is_some());
        assert!(host_sync_action(true, false, true).is_some());
        // Enabled and already there: nothing to do, so no prompt.
        assert!(host_sync_action(true, true, true).is_none());

        // Disabled and ours: take it out, so the file describes the stack.
        assert!(host_sync_action(false, true, true).is_some());
        // Disabled but written by hand: leave it. A tool that deletes lines it
        // did not write is a tool nobody trusts with the file again.
        assert!(host_sync_action(false, true, false).is_none());
        // Disabled and already absent: nothing to do.
        assert!(host_sync_action(false, false, true).is_none());
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    const USER_FILE: &str = "\
##
# Host Database
##
127.0.0.1\tlocalhost
255.255.255.255\tbroadcasthost
10.0.0.5\tinternal.corp   # work VPN
";

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn adds_a_managed_block_without_touching_user_lines() {
        let out = plan_text(USER_FILE, &s(&["shop.loc"]), &[]);

        assert!(out.contains("127.0.0.1\tshop.loc"));
        assert!(out.contains(BLOCK_START) && out.contains(BLOCK_END));
        // Every original line survives, including the commented VPN note.
        for line in [
            "# Host Database",
            "127.0.0.1\tlocalhost",
            "10.0.0.5\tinternal.corp   # work VPN",
        ] {
            assert!(out.contains(line), "lost: {line}");
        }
    }

    #[test]
    fn removing_a_domain_leaves_the_others() {
        let with_two = plan_text(USER_FILE, &s(&["a.loc", "b.loc"]), &[]);
        let after = plan_text(&with_two, &[], &s(&["a.loc"]));

        assert!(!after.contains("a.loc"));
        assert!(after.contains("b.loc"));
        assert!(after.contains("127.0.0.1\tlocalhost"));
    }

    #[test]
    fn repeated_edits_do_not_accumulate_blank_lines_or_blocks() {
        let once = plan_text(USER_FILE, &s(&["a.loc"]), &[]);
        let twice = plan_text(&once, &s(&["a.loc"]), &[]);
        assert_eq!(once, twice, "applying the same plan twice must be a no-op");
        assert_eq!(twice.matches(BLOCK_START).count(), 1);
    }

    #[test]
    fn the_block_disappears_when_the_last_domain_is_removed() {
        let with_one = plan_text(USER_FILE, &s(&["only.loc"]), &[]);
        let emptied = plan_text(&with_one, &[], &s(&["only.loc"]));

        assert!(
            !emptied.contains(BLOCK_START),
            "an empty marker block is litter"
        );
        assert!(emptied.contains("127.0.0.1\tlocalhost"));
    }

    #[test]
    fn user_lines_after_the_block_are_preserved() {
        let seeded = plan_text(USER_FILE, &s(&["a.loc"]), &[]);
        let with_tail = format!("{seeded}192.168.1.9\tprinter.local\n");
        let out = plan_text(&with_tail, &s(&["b.loc"]), &[]);

        assert!(out.contains("192.168.1.9\tprinter.local"));
        assert!(out.contains("a.loc") && out.contains("b.loc"));
    }

    #[test]
    fn a_user_entry_outside_the_block_is_not_hijacked() {
        // manual.loc is the user's line; asking to remove it must not touch it,
        // because we only ever rewrite our own block.
        let manual = format!("{USER_FILE}127.0.0.1\tmanual.loc\n");
        let out = plan_text(&manual, &[], &s(&["manual.loc"]));
        assert!(out.contains("127.0.0.1\tmanual.loc"));
    }

    #[test]
    fn domains_are_normalised_and_deduplicated() {
        let out = plan_text(USER_FILE, &s(&["Shop.LOC", "shop.loc"]), &[]);
        assert_eq!(out.matches("shop.loc").count(), 1);
        assert!(!out.contains("Shop.LOC"));
    }
}
