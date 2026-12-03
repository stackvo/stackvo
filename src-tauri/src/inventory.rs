//! What this workspace holds: its projects, its services, and the catalogue of
//! runtimes, servers and extensions a project can choose from.
//!
//! These are the rows every surface lists — the window's Projects and Services
//! pages, `stackvo projects`, the MCP server's tools, the tray, the TUI, the
//! `diagnose` example. They lived in `commands.rs` and every one of those
//! callers reached *up* into the command layer to get at them; here they take
//! a workspace root and return plain values, with no Tauri type in sight.

use crate::config::Env;
use crate::contracts::{env_schema, php_extensions};
use crate::engine::{self, ContainerInfo, Port};
use crate::error::{Error, Result};
use crate::hosts;
use crate::manifest::{self, Manifest};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub name: String,
    pub domain: Option<String>,
    pub runtime: String,
    pub path: String,
    pub container_name: String,
    pub running: bool,
    pub built: bool,
    pub manifest: Manifest,
    /// Mirrors `manifest.valid`, hoisted so list views do not have to dig.
    pub manifest_valid: bool,
    pub domain_configured: bool,
    /// The manifest has been edited since anything was generated from it.
    ///
    /// Measured from the two files' timestamps rather than remembered from
    /// watcher events, so it is right on first load — an edit made while the
    /// app was closed used to go unreported — and it stops being true the
    /// moment a regenerate makes it untrue.
    pub generated_stale: bool,
    pub ports: Vec<Port>,
    /// Whether the code came out of a repository, and which one.
    ///
    /// `None` is a directory that was never versioned. `Some` with no `remote`
    /// is local history and no upstream — a distinction worth keeping, because
    /// "somebody cloned this" and "somebody started this here" are different
    /// answers to where a project came from.
    pub git: Option<crate::git::Checkout>,
}

/// The command's logic, free of Tauri `State` so it can be exercised from tests
/// and from the `diagnose` example.
///
/// ## There is no cache here, and that is the measured answer rather than an
/// omission
///
/// "No cache" stood as a gap for a long time. `examples/list_bench.rs`
/// is what settles it, and the split it prints is the whole argument:
///
/// | | 1 project | 50 projects |
/// | --- | --- | --- |
/// | the whole call | 26.7 ms | 38.1 ms |
/// | of which the engine | 24.6 ms | 34.4 ms |
/// | the tree, by difference | 2.1 ms | 3.7 ms |
/// | per project | 2.09 ms | **0.07 ms** |
///
/// The half that grows with the workspace is free — fifty projects cost under
/// four milliseconds of directory scanning and manifest reading. Everything
/// else is one `stackvo_containers()` call, and that is a fixed cost that does
/// not care how many projects there are.
///
/// So a cache could only usefully hold the engine's answer, and the engine's
/// answer is `running` — the one field on this row that must never be stale.
/// It is what the start, stop, rebuild and terminal buttons are enabled by, and
/// a row that says "running" about a container that stopped ten seconds ago is
/// worse than a row that took twenty-five milliseconds to fetch. Re-run the
/// bench before reopening this.
pub async fn list_projects(root: &std::path::Path) -> Result<Vec<Project>> {
    let projects_dir = crate::workspace::require_projects_root(root)?;

    // A dead engine must not hide the project list — the manifests are on disk
    // and readable either way. Container state simply degrades to "not running".
    let containers = engine::stackvo_containers().await.unwrap_or_default();

    let entries = std::fs::read_dir(&projects_dir)
        .map_err(|e| Error::io(format!("reading {}", projects_dir.display()), e))?;

    let mut manifests = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if dir_name.starts_with('.') {
            continue;
        }
        let manifest_path = path.join("stackvo.json");
        if !manifest_path.is_file() {
            continue;
        }

        match manifest::read(&manifest_path, dir_name) {
            Ok(m) => manifests.push((dir_name.to_string(), path.clone(), m)),
            Err(e) => {
                // Unparseable JSON still yields a row, so a broken project is
                // visible instead of silently absent.
                manifests.push((
                    dir_name.to_string(),
                    path.clone(),
                    Manifest {
                        name: dir_name.to_string(),
                        domain: None,
                        runtime: "php".into(),
                        server: None,
                        document_root: None,
                        aliases: Vec::new(),
                        lan_share: false,
                        schedule: Vec::new(),
                        processes: Vec::new(),
                        services: Vec::new(),
                        php: None,
                        node: None,
                        lang: None,
                        valid: false,
                        errors: vec![manifest::Finding {
                            code: "PARSE_ERROR".into(),
                            path: "stackvo.json".into(),
                            message: e.message,
                        }],
                        warnings: Vec::new(),
                        hooks: Default::default(),
                        commands: Default::default(),
                        sidecars: Default::default(),
                        components: Default::default(),
                        providers: Vec::new(),
                        local: Vec::new(),
                    },
                ));
            }
        }
    }

    let domains: Vec<String> = manifests
        .iter()
        .flat_map(|(_, _, m)| {
            m.domain
                .iter()
                .cloned()
                .chain(
                    m.aliases
                        .iter()
                        .filter(|a| crate::manifest::resolves_through_hosts(a))
                        .cloned(),
                )
                .collect::<Vec<_>>()
        })
        .collect();
    let hosts_status = hosts::status_for(&domains);

    let mut out: Vec<Project> = manifests
        .into_iter()
        .map(|(dir_name, path, m)| {
            let container = containers.get(&dir_name);
            let domain_configured = m
                .domain
                .as_ref()
                .and_then(|d| hosts_status.iter().find(|h| &h.domain == d))
                .is_some_and(|h| h.configured);

            Project {
                container_name: format!("{}{}", engine::CONTAINER_PREFIX, dir_name),
                running: container.is_some_and(|c| c.running),
                built: container.is_some(),
                ports: container.map(|c| c.ports.clone()).unwrap_or_default(),
                path: path.display().to_string(),
                domain: m.domain.clone(),
                runtime: m.runtime.clone(),
                manifest_valid: m.valid,
                generated_stale: crate::doctor::project_generated_is_stale(root, &dir_name),
                git: crate::git::checkout(&path),
                name: dir_name,
                manifest: m,
                domain_configured,
            }
        })
        .collect();

    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    /// The key with its `SERVICE_<ID>_` prefix removed — `ROOT_PASSWORD`.
    pub key: String,
    /// The full `.env` key, so revealing one does not mean rebuilding the
    /// prefix transform in the frontend (CONFLICTS.md C-09 is about exactly
    /// that kind of round trip).
    pub env_key: String,
    /// Masked when `secret`; the real value comes from `env_reveal`.
    pub value: String,
    pub secret: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub id: String,
    pub category: String,
    pub enabled: bool,
    pub running: bool,
    pub built: bool,
    pub version: Option<String>,
    pub container_name: String,
    /// The whole domain this is reached at — `phpmyadmin.stackvo.loc` — and not
    /// the subdomain on its own. A caller pastes it into a browser or a hosts
    /// file; neither wants half of it, and a half that has to be completed is a
    /// half two callers will complete differently.
    pub url: Option<String>,
    /// `healthy`, `unhealthy`, `starting`, or `None` when the image declares no
    /// healthcheck.
    ///
    /// Distinct from `running`, and the distinction is the point: twenty-four
    /// packages in the catalogue declare a healthcheck, and until this field
    /// existed a container whose database was refusing every connection was
    /// reported to the user with the same green chip as a healthy one.
    pub health: Option<String>,
    pub host_port: Option<u16>,
    pub ports: Vec<Port>,
    /// Every port the package declares, by the handle it declares it under,
    /// with the host number in force.
    ///
    /// `ports` above is what the *container* publishes, which is nothing at all
    /// until one exists — so a service that had been installed and never
    /// started showed no ports, and a running MinIO showed `9000, 9001` with
    /// nothing saying which of them is the console. Empty on a workspace that
    /// has not migrated: there is no manifest there to declare anything.
    pub declared_ports: Vec<DeclaredPort>,
    /// The names this instance answers to on the Docker network, its own first.
    ///
    /// The second one is the whole reason `primary` exists: every project's
    /// `DB_HOST=stackvo-mysql` reaches whichever instance holds it, and until
    /// now the only place that said so was a chip reading "Primary" on another
    /// page, which does not tell you the name.
    pub aliases: Vec<String>,
    /// What upstream says about this version — `supported`, `deprecated`, `eol`
    /// — and when it ends. `None` before the migration, which has no manifests.
    ///
    /// It was readable only in the catalogue tree, on the page you install
    /// from. The person who hits a bug in an end-of-life database is usually
    /// not the person who installed it.
    pub support: Option<String>,
    pub eol_date: Option<String>,
    /// Containers this instance cannot run without and that are not separately
    /// installable — Kafka's Zookeeper, the only one in the catalogue today.
    ///
    /// They were rendered into the compose file and then invisible: no row, no
    /// status, no way to reach their logs. When Kafka does not come up the
    /// answer is usually in one of these.
    pub companions: Vec<CompanionRow>,
    /// `SERVICE_<ID>_*` values, secrets masked. See `Env::service_credentials`.
    pub credentials: Vec<Credential>,
    pub required: Vec<DependencyRow>,
    pub optional: Vec<DependencyRow>,
    /// The subject of every required dependency that is not answered — nothing
    /// provides it, or something does and is not running. The web UI only knew
    /// about three services' dependencies, so it started admin UIs against
    /// nothing.
    pub unmet_dependencies: Vec<String>,
}

/// One port a package declares, under the name it declares it under.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredPort {
    /// The manifest's handle — `main`, `console`, `smtp`. This is the half that
    /// was being thrown away, and it is the half that says what the port is
    /// for.
    pub name: String,
    pub container: u16,
    /// The host number in force: what the container actually publishes when
    /// there is one, and the allocation recorded in `instances.json` when there
    /// is not. `None` only when nothing has been allocated at all.
    pub host: Option<u16>,
    pub protocol: String,
}

/// A container that comes with an instance rather than being installed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionRow {
    /// The manifest's handle, and the suffix of the derived container name.
    pub name: String,
    /// `stackvo-<instance>-<name>`, derived exactly as `render::context`
    /// derives it. A companion named per service rather than per instance is
    /// how two Kafkas came to fight over one Zookeeper.
    pub container_name: String,
    pub image: String,
    pub built: bool,
    pub running: bool,
    pub health: Option<String>,
}

/// One line of "what this service needs", answered or not.
///
/// It used to be a bare instance id, resolved through `provider_instance` and
/// dropped when that returned `None` — so Kibana with no Elasticsearch
/// installed rendered **"No dependencies."**, which is the opposite of the
/// truth and is exactly the state somebody opens this panel in. A dependency
/// nothing answers is the one worth a row; the row is what carries the reason.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyRow {
    /// What the manifest asks for — `sql`, `search`. Stated as a capability
    /// rather than a service so MariaDB can answer a package that says `sql`.
    pub capability: String,
    /// The one service that will do, when only one will (Kafbat genuinely
    /// needs Kafka, not any queue).
    pub service: Option<String>,
    /// The installed instance answering it, or `None` when none does.
    pub provider: Option<String>,
    pub required: bool,
    /// Whether the provider is up. False whenever there is no provider — the
    /// two states are told apart by `provider`, and collapsing them here would
    /// make "not installed" and "installed but stopped" the same sentence.
    pub running: bool,
}

impl DependencyRow {
    /// What to call this dependency when there is no provider to name: the
    /// service the manifest narrowed to, else the capability it asked for.
    fn subject(&self) -> String {
        self.provider
            .clone()
            .or_else(|| self.service.clone())
            .unwrap_or_else(|| self.capability.clone())
    }

    fn unmet(&self) -> bool {
        self.required && !self.running
    }
}

/// The Services page's rows, built from the instance table.
///
/// `None` when this workspace has not migrated, which is the caller's signal to
/// use `.env`.
///
/// The row's `id` is the **instance** id — `mysql-8-0`, not `mysql` — because
/// everything downstream keys off it: the detail sheet asks for logs by
/// container, `container_inspect` wants a name, and two versions of one service
/// are two rows that must not collapse into one. `category` comes from the
/// package's own identity, so the page groups the way the Market page does.
fn instance_services(
    root: &std::path::Path,
    env: &Env,
    containers: &std::collections::HashMap<String, ContainerInfo>,
) -> Option<Vec<Service>> {
    if !crate::instances::path(root).exists() {
        return None;
    }
    let table = crate::instances::Table::load(root).ok()?;
    let tree = crate::market::catalogue(root).ok()?;
    let tld = env.tld_suffix();

    let mut out: Vec<Service> = table
        .instances
        .iter()
        .map(|instance| {
            let manifest = tree.load(&instance.service, &instance.version).ok();
            let container = containers.get(&instance.id);

            // A dependency is stated by capability in a manifest, and answered
            // by whichever instance provides it — which is the whole point of
            // stating it that way: phpMyAdmin is satisfied by MariaDB.
            //
            // Every declared dependency yields a row, answered or not. The
            // unanswered one used to be dropped here, which meant the panel
            // said "no dependencies" in precisely the case where the sentence
            // needed to be "Elasticsearch is required and is not installed".
            let rows: Vec<DependencyRow> = manifest
                .as_ref()
                .map(|m| {
                    m.depends_on
                        .iter()
                        .map(|d| {
                            let provider = provider_instance(&table, &tree, d);
                            DependencyRow {
                                capability: d.capability.clone(),
                                service: d.service.clone(),
                                running: provider.as_ref().is_some_and(|id| {
                                    containers.get(id).is_some_and(|c| c.running)
                                }),
                                provider,
                                required: d.required,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let (required, optional): (Vec<_>, Vec<_>) =
                rows.into_iter().partition(|row| row.required);

            // The host number in force, which is two different facts depending
            // on whether a container exists. A running one publishes what it
            // publishes and that is the truth; a stopped one has only the
            // allocation, and reporting nothing for it is how a service that
            // has never been started came to show no ports at all.
            let declared_ports: Vec<DeclaredPort> = manifest
                .as_ref()
                .map(|m| {
                    m.ports
                        .iter()
                        .map(|port| DeclaredPort {
                            host: container
                                .and_then(|c| {
                                    c.ports
                                        .iter()
                                        .find(|p| p.container == port.container)
                                        .and_then(|p| p.host)
                                })
                                .or_else(|| instance.ports.get(&port.name).copied()),
                            name: port.name.clone(),
                            container: port.container,
                            protocol: port.protocol.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();

            // Named the way `render::context` names them, and that is not a
            // coincidence to be maintained by hand: a companion the compose
            // file calls one thing and this panel calls another is a row that
            // reports the wrong container's health.
            let companions: Vec<CompanionRow> = manifest
                .as_ref()
                .map(|m| {
                    m.companions
                        .iter()
                        .map(|companion| {
                            let id = format!("{}-{}", instance.id, companion.name);
                            let container = containers.get(&id);
                            CompanionRow {
                                container_name: format!("stackvo-{id}"),
                                name: companion.name.clone(),
                                image: companion.image.reference(),
                                built: container.is_some(),
                                running: container.is_some_and(|c| c.running),
                                health: container.and_then(|c| c.health.clone()),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();

            Service {
                declared_ports,
                companions,
                aliases: instance.aliases(),
                support: manifest.as_ref().map(|m| m.support.status.clone()),
                eol_date: manifest.as_ref().and_then(|m| m.support.eol_date.clone()),
                container_name: instance.container(),
                enabled: instance.enabled,
                running: container.is_some_and(|c| c.running),
                built: container.is_some(),
                health: container.and_then(|c| c.health.clone()),
                version: Some(instance.version.clone()),
                url: manifest
                    .as_ref()
                    .and_then(|m| m.url.as_ref())
                    .map(|u| instance.domain(&u.subdomain, &tld)),
                // The published number, which is the one somebody pastes into a
                // client. The manifest's `primary` port names which that is.
                host_port: manifest
                    .as_ref()
                    .and_then(|m| m.ports.iter().find(|p| p.primary).or(m.ports.first()))
                    .and_then(|p| instance.ports.get(&p.name).copied()),
                // Settings, never secrets: the value of a `secret` setting lives
                // in the keystore and `instances.json` holds a reference (ADR
                // 0010). Reporting the reference as a credential would put a
                // keystore path on a screen that masks passwords.
                credentials: manifest
                    .as_ref()
                    .map(|m| {
                        m.settings
                            .iter()
                            .map(|setting| {
                                let secret = setting.kind == "secret";
                                Credential {
                                    env_key: format!(
                                        "{}{}",
                                        Env::service_prefix(&instance.service),
                                        setting.key
                                    ),
                                    key: setting.key.clone(),
                                    value: if secret {
                                        crate::config::MASK.to_string()
                                    } else {
                                        instance
                                            .settings
                                            .get(&setting.key)
                                            .cloned()
                                            .or_else(|| setting.default_text())
                                            .unwrap_or_default()
                                    },
                                    secret,
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                ports: container.map(|c| c.ports.clone()).unwrap_or_default(),
                unmet_dependencies: required
                    .iter()
                    .filter(|row| row.unmet())
                    .map(DependencyRow::subject)
                    .collect(),
                required,
                optional,
                category: tree
                    .identity(&instance.service)
                    .map(|i| i.category.clone())
                    .unwrap_or_else(|| "services".into()),
                id: instance.id.clone(),
            }
        })
        .collect();

    out.sort_by(|a, b| a.id.cmp(&b.id));
    Some(out)
}

/// Which installed instance answers a declared capability.
pub(crate) fn provider_instance(
    table: &crate::instances::Table,
    tree: &crate::pkg::Tree,
    dependency: &crate::pkg::Dependency,
) -> Option<String> {
    table
        .instances
        .iter()
        .find(|other| {
            if let Some(named) = &dependency.service {
                if &other.service != named {
                    return false;
                }
            }
            tree.load(&other.service, &other.version)
                .map(|m| m.capabilities.iter().any(|c| c == &dependency.capability))
                .unwrap_or(false)
        })
        .map(|other| other.id.clone())
}

pub async fn list_services(root: &std::path::Path) -> Result<Vec<Service>> {
    let env = Env::load(root)?;
    let containers = engine::stackvo_containers().await.unwrap_or_default();

    // A migrated workspace's services are instances, and this function did not
    // know that. It walked the compiled-in catalogue and built every container
    // name as `stackvo-<id>` — so after a handover the Services page listed
    // twenty-five services, reported all of them stopped (the containers are
    // `stackvo-mysql-8-0` now), and the detail sheet with its connection
    // string, its dumps and its **logs** was reachable for none of them.
    //
    // Same rule as `service_source` and `service_domains`: the table when there
    // is one, `.env` when there is not. Not a union — a page built from both
    // would list a service twice under two names, and one of them would be a
    // container that has not existed since the migration.
    if let Some(services) = instance_services(root, &env, &containers) {
        return Ok(services);
    }

    let schema = env_schema();
    let tld = env.tld_suffix();

    let is_running = |id: &str| {
        containers
            .get(id)
            .is_some_and(|c: &ContainerInfo| c.running)
    };

    let mut out: Vec<Service> = schema
        .service_catalog()
        .into_iter()
        .map(|(id, category)| {
            let deps = schema.dependencies_for(&id);
            // Before packages a dependency was a service id and nothing else —
            // there are no capabilities in `env.schema.json`. The row is filled
            // out with the id in all three places rather than left half empty,
            // because the panel reading it must not need to know which of the
            // two models produced the row.
            let row = |service: &String, required: bool| DependencyRow {
                capability: service.clone(),
                service: Some(service.clone()),
                provider: Some(service.clone()),
                running: is_running(service),
                required,
            };
            let required: Vec<DependencyRow> = deps.required.iter().map(|d| row(d, true)).collect();
            let optional: Vec<DependencyRow> =
                deps.optional.iter().map(|d| row(d, false)).collect();
            let unmet: Vec<String> = required
                .iter()
                .filter(|row| row.unmet())
                .map(DependencyRow::subject)
                .collect();
            let container = containers.get(&id);

            Service {
                container_name: format!("{}{}", engine::CONTAINER_PREFIX, id),
                enabled: env.service_enabled(&id),
                running: container.is_some_and(|c| c.running),
                built: container.is_some(),
                health: container.and_then(|c| c.health.clone()),
                version: env.service_version(&id).map(str::to_string),
                // The whole domain, as the instance branch above already
                // returns. This used to be the subdomain alone, and the two
                // callers made up the difference by appending the suffix
                // themselves — which is why a migrated phpMyAdmin rendered as
                // `phpmyadmin.stackvo.loc.stackvo.loc` and its Open button led
                // nowhere. One field cannot mean two things.
                url: env.service_url(&id).map(|url| format!("{url}.{tld}")),
                host_port: env.service_host_port(&id),
                credentials: env
                    .service_credentials(&id)
                    .into_iter()
                    .map(|(key, value, secret)| Credential {
                        env_key: format!("{}{}", Env::service_prefix(&id), key),
                        key,
                        value,
                        secret,
                    })
                    .collect(),
                ports: container.map(|c| c.ports.clone()).unwrap_or_default(),
                // Nothing to declare them: before the migration there is no
                // manifest, the container name is the only network name, and
                // the compiled-in catalogue never carried a support status.
                declared_ports: Vec::new(),
                companions: Vec::new(),
                aliases: vec![format!("{}{}", engine::CONTAINER_PREFIX, id)],
                support: None,
                eol_date: None,
                required,
                optional,
                unmet_dependencies: unmet,
                id,
                category,
            }
        })
        .collect();

    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeOption {
    pub id: String,
    pub versions: Vec<String>,
    pub default: Option<String>,
    /// False for a runtime `.env` advertises with no generator behind it
    /// (CONFLICTS.md C-02). The UI greys those out instead of offering a
    /// choice that silently produces nothing.
    ///
    /// True is not the same as "`.env` lists it": `build_catalog` also appends
    /// the runtimes this binary can generate for that the workspace's `.env`
    /// predates, which is how Bun and Deno reach a picker on a machine set up
    /// before they existed here.
    pub available: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionOption {
    pub name: String,
    pub install: String,
    pub in_default_set: bool,
    pub min_php: Option<String>,
    pub removed_in: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub runtimes: Vec<RuntimeOption>,
    pub servers: Vec<String>,
    pub default_server: String,
    pub php_extensions: Vec<ExtensionOption>,
    /// How many extensions a manifest may carry.
    ///
    /// This used to be a hard 50 — the Bash extractor's `grep -A 50` window,
    /// CONFLICTS.md C-04, which promised to lift the moment the generator was
    /// ported. It has been: nothing reads `stackvo.json` with grep any more, so
    /// the ceiling is now simply the size of the catalog. Still exposed, and
    /// still derived rather than hardcoded, so the picker's counter cannot
    /// disagree with the list it is counting.
    pub max_extensions: usize,
}

/// Every runtime the generator can build. The Bash CLI it replaced knew only
/// php and node; since Sprint 17 the app generates for itself, so the six
/// other runtimes exist here first and nowhere else (C-02, closed).
const IMPLEMENTED_RUNTIMES: [&str; 8] =
    ["php", "node", "python", "go", "ruby", "rust", "bun", "deno"];

pub fn build_catalog(root: &std::path::Path) -> Result<Catalog> {
    let env = Env::load(root)?;

    let default_set: Vec<String> = env.list("SUPPORTED_LANGUAGES_PHP_EXTENSIONS_DEFAULT");

    let runtimes = env
        .list("SUPPORTED_LANGUAGES")
        .into_iter()
        .map(|lang| {
            // `.env` spells it nodejs; the manifest key is node (C-01).
            let id = if lang == "nodejs" {
                "node".to_string()
            } else {
                lang.clone()
            };
            let key = lang.to_uppercase();
            RuntimeOption {
                versions: env.list(&format!("SUPPORTED_LANGUAGES_{key}_VERSIONS")),
                default: env
                    .get(&format!("SUPPORTED_LANGUAGES_{key}_DEFAULT"))
                    .map(str::to_string),
                available: IMPLEMENTED_RUNTIMES.contains(&id.as_str()),
                id,
            }
        })
        .collect();

    // Runtimes this build can generate for that `.env` has never heard of.
    //
    // `SUPPORTED_LANGUAGES` is a workspace setting written when the workspace
    // was created, so a machine set up before Bun and Deno existed here lists
    // neither — and keying the picker off it alone would mean the feature
    // arrives only for people who edit `.env` by hand, or not at all. What the
    // app can build is a fact about this binary, not about a file on disk.
    //
    // No versions and no default from `.env`, because neither has a key there:
    // the answer comes from `manifest::lang_defaults`, which is where the rest
    // of the app already reads it. Deno's is a full patch version and has to
    // be — see that function.
    let mut runtimes: Vec<RuntimeOption> = runtimes;
    for id in IMPLEMENTED_RUNTIMES {
        if runtimes.iter().any(|r| r.id == id) {
            continue;
        }
        runtimes.push(RuntimeOption {
            id: id.to_string(),
            versions: Vec::new(),
            default: crate::manifest::lang_defaults(id).map(|l| l.version),
            available: true,
        });
    }

    let catalog_names = env.list("SUPPORTED_LANGUAGES_PHP_EXTENSIONS");
    let matrix = &php_extensions().extensions;
    let php_ext: Vec<ExtensionOption> = catalog_names
        .into_iter()
        .filter_map(|name| {
            let spec = matrix.get(&name)?;
            Some(ExtensionOption {
                in_default_set: default_set.contains(&name),
                install: spec.install.clone(),
                min_php: spec.min_php.clone(),
                removed_in: spec.removed_in.clone(),
                name,
            })
        })
        .collect();

    Ok(Catalog {
        runtimes,
        servers: env.get("SUPPORTED_SERVERS").map_or_else(
            || vec![crate::config::DEFAULT_SERVER.to_string()],
            |v| v.split(',').map(|s| s.trim().to_string()).collect(),
        ),
        default_server: env.default_server(),
        max_extensions: php_ext.len(),
        php_extensions: php_ext,
    })
}
