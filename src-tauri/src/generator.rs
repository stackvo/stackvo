//! Porting the generator to Rust.
//!
//! This is the piece that decides whether StackVo Desktop can ever run on
//! Windows natively: `core/cli/` is 4.5k lines of Bash, and while a bundled
//! sidecar works on macOS and Linux, it is exactly what forces the WSL2
//! requirement the README documents.
//!
//! The port is verified DIFFERENTIALLY rather than by inspection: `resolve`
//! and `render_dockerfile` are checked byte-for-byte against the Dockerfiles
//! the Bash generator has already written to `generated/projects/` in a real
//! checkout. A generator that produces "basically the same" output is a
//! generator that silently changes people's images.
//!
//! Scope: all eight runtimes. PHP (five servers) and Node were ported from the
//! Bash generator and held to byte parity; Python, Go, Ruby, Rust, Bun and Deno
//! exist here first — written once, after the takeover, which closed C-02.
//! The lang runtimes share the node template's shape: snapshot container,
//! HOST/PORT contract, Traefik to the app port.

use crate::config::Env;
use crate::contracts::{cmp_php_version, env_schema, php_extensions};
use crate::error::{Code, Error};
use crate::manifest::{self, Manifest};
use crate::workspace;
use std::cmp::Ordering;

/// Extensions PHP 8.0+ ships enabled. Skipped entirely — no install line and
/// no apt packages, matching `project.sh`, which `continue`s before it reaches
/// `get_extension_packages`.
const BUILTIN: [&str; 25] = [
    "core",
    "date",
    "pcre",
    "reflection",
    "spl",
    "standard",
    "random",
    "zlib",
    "tokenizer",
    "json",
    "filter",
    "hash",
    "session",
    "ctype",
    "iconv",
    "fileinfo",
    "phar",
    "posix",
    "openssl",
    "dom",
    "xml",
    "simplexml",
    "xmlreader",
    "xmlwriter",
    "libxml",
];

/// docker-php-ext-install batching. The order is load-bearing: `pdo` must be
/// built before the `pdo_*` drivers, and xmlreader/xmlwriter need dom's headers
/// present in the same layer.
fn batch_of(ext: &str) -> usize {
    match ext {
        "pdo" => 0,
        "pdo_mysql" | "pdo_pgsql" | "pdo_sqlite" | "mysqli" | "pgsql" => 1,
        "dom" | "xml" | "simplexml" | "xmlreader" | "xmlwriter" | "xmlrpc" => 2,
        _ => 3,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Sorted and de-duplicated.
    pub apt_packages: Vec<String>,
    pub configure: Vec<String>,
    /// Manifest order, builtins and PECL removed.
    pub docker_ext: Vec<String>,
    /// Manifest order, PECL dependencies prepended.
    pub pecl: Vec<(String, Option<String>)>,
    /// As requested, WITHOUT dependency expansion. FrankenPHP installs through
    /// its own `install-php-extensions`, which resolves dependencies itself —
    /// so it gets this list, not the expanded one.
    pub pecl_requested: Vec<String>,
    /// Extensions the Bash generator drops silently, with the reason. In strict
    /// mode these are errors; in compat mode they are what makes the output
    /// match byte-for-byte.
    pub skipped: Vec<(String, String)>,
}

/// What this generator cannot render, in the words the user sees.
fn unsupported(message: impl Into<String>) -> Error {
    Error::new(Code::Unsupported, message)
}

/// Resolve a manifest's extension list into an install plan.
///
/// `strict` is the v1 behaviour change: the Bash generator answers "unknown
/// extension" and "removed in this PHP version" with `continue`, so a typo
/// produces an image that builds fine and lacks the extension. Strict mode
/// turns those into errors; compat mode reproduces the silence, and is what the
/// differential test runs.
pub fn resolve(
    php_version: &str,
    extensions: &[String],
    strict: bool,
) -> crate::error::Result<Plan> {
    let matrix = &php_extensions().extensions;

    let mut apt = Vec::new();
    let mut configure = Vec::new();
    let mut docker_ext = Vec::new();
    let mut pecl_names: Vec<String> = Vec::new();
    let mut skipped = Vec::new();

    for ext in extensions {
        let skip = |reason: &str, skipped: &mut Vec<(String, String)>| {
            skipped.push((ext.clone(), reason.to_string()));
        };

        let Some(spec) = matrix.get(ext) else {
            if strict {
                return Err(unsupported(format!(
                    "`{ext}` is not in the extension matrix"
                )));
            }
            // The Bash `*)` catch-all returns an empty package list, so an
            // unknown name reaches docker-php-ext-install verbatim and fails
            // the build there. Reproduce that rather than inventing a skip.
            docker_ext.push(ext.clone());
            continue;
        };

        if spec.install == "composer" {
            skip("Composer package, not an extension", &mut skipped);
            continue;
        }

        if BUILTIN.contains(&ext.as_str()) {
            skip("built-in since PHP 8.0", &mut skipped);
            continue;
        }

        // Compiled into the base image from this release on: asking
        // docker-php-ext-install for it builds no module and fails the batch.
        if let Some(from) = &spec.builtin_from {
            if cmp_php_version(php_version, from) != Ordering::Less {
                skip(&format!("built-in since PHP {from}"), &mut skipped);
                continue;
            }
        }

        if let Some(removed) = &spec.removed_in {
            if cmp_php_version(php_version, removed) != Ordering::Less {
                if strict {
                    return Err(unsupported(format!("`{ext}` was removed in PHP {removed}")));
                }
                skip(&format!("removed in PHP {removed}"), &mut skipped);
                continue;
            }
        }

        if spec.install == "special" {
            if strict {
                return Err(unsupported(format!(
                    "`{ext}` needs an install path v1 does not implement"
                )));
            }
            skip("requires special setup", &mut skipped);
            continue;
        }

        if let Some(min) = &spec.min_php {
            if cmp_php_version(php_version, min) == Ordering::Less {
                if strict {
                    return Err(unsupported(format!("`{ext}` needs PHP >= {min}")));
                }
                skip(&format!("needs PHP >= {min}"), &mut skipped);
                continue;
            }
        }

        apt.extend(spec.packages.iter().cloned());
        if let Some(cmd) = &spec.configure {
            if !cmd.is_empty() {
                configure.push(cmd.clone());
            }
        }

        if spec.install == "pecl" {
            pecl_names.push(ext.clone());
        } else {
            docker_ext.push(ext.clone());
        }
    }

    // `sort -u`.
    apt.sort();
    apt.dedup();

    // PECL dependencies come first, then the requested extensions, each once.
    let mut ordered: Vec<String> = Vec::new();
    for ext in &pecl_names {
        if let Some(spec) = matrix.get(ext) {
            for dep in &spec.pecl_dependencies {
                if !ordered.contains(dep) {
                    ordered.push(dep.clone());
                }
            }
        }
    }
    for ext in &pecl_names {
        if !ordered.contains(ext) {
            ordered.push(ext.clone());
        }
    }

    let pecl: Vec<(String, Option<String>)> = ordered
        .into_iter()
        .map(|ext| {
            let version = matrix.get(&ext).and_then(|spec| {
                spec.pecl_versions
                    .get(php_version)
                    .or_else(|| spec.pecl_versions.get("default"))
                    .filter(|v| !v.is_empty() && v.as_str() != "latest")
                    .cloned()
            });
            (ext, version)
        })
        .collect();

    Ok(Plan {
        apt_packages: apt,
        configure,
        docker_ext,
        pecl,
        pecl_requested: pecl_names,
        skipped,
    })
}

/// The `docker-php-ext-install` RUN lines, batched.
fn extension_install_block(plan: &Plan) -> String {
    if plan.docker_ext.is_empty() {
        return String::new();
    }

    let mut out = String::from("# Install PHP extensions\n");
    for batch in 0..4 {
        let group: Vec<&String> = plan
            .docker_ext
            .iter()
            .filter(|e| batch_of(e) == batch)
            .collect();
        if group.is_empty() {
            continue;
        }
        out.push_str("RUN docker-php-ext-install");
        for ext in group {
            out.push(' ');
            out.push_str(ext);
        }
        out.push('\n');
    }
    out.push('\n');
    out
}

fn pecl_install_block(plan: &Plan) -> String {
    if plan.pecl.is_empty() {
        return String::new();
    }

    let mut out = String::from(
        "# Install PECL extensions\n# Note: Versions are pinned for stability; each install is retried because\n# pecl.php.net occasionally fails to serve package metadata.\n\n",
    );
    for (ext, version) in &plan.pecl {
        let target = match version {
            Some(v) => format!("{ext}-{v}"),
            None => ext.clone(),
        };
        out.push_str("RUN --mount=type=cache,target=/tmp/pear,sharing=locked \\\n");
        out.push_str(&format!(
            "    for i in 1 2 3; do pecl install {target} && break; \\\n"
        ));
        out.push_str(
            "      [ \"$i\" = 3 ] && exit 1; echo \"pecl install failed (attempt $i/3), retrying...\"; sleep $((i * 5)); done \\\n",
        );
        out.push_str(&format!("    && docker-php-ext-enable {ext}\n\n"));
    }
    out
}

fn apt_block(packages: &[String], cached: bool) -> String {
    if packages.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    if cached {
        out.push_str("# Install System Packages with BuildKit cache\n");
        out.push_str("RUN --mount=type=cache,target=/var/cache/apt,sharing=locked \\\n");
        out.push_str("    --mount=type=cache,target=/var/lib/apt,sharing=locked \\\n");
        out.push_str("    apt-get update && apt-get install -y \\\n");
    } else {
        out.push_str("# Install System Packages\n");
        out.push_str("RUN apt-get update && apt-get install -y \\\n");
    }
    for pkg in packages {
        out.push_str(&format!("    {pkg} \\\n"));
    }
    out.push_str("    && rm -rf /var/lib/apt/lists/*\n");
    out
}

fn tools_block(tools: &[String], composer_version: &str, nodejs_version: &str) -> String {
    let mut out = String::from("\n# Install Development Tools\n");
    for tool in tools {
        match tool.as_str() {
            "composer" => {
                out.push_str("# Install Composer\n");
                out.push_str(&format!(
                    "COPY --from=composer:{composer_version} /usr/bin/composer /usr/bin/composer\n"
                ));
            }
            "nodejs" => {
                out.push_str(&format!("\n# Install Node.js {nodejs_version}.x\n"));
                out.push_str(&format!(
                    "RUN curl -fsSL --retry 5 --retry-all-errors --retry-delay 3 -o /tmp/nodesource_setup.sh https://deb.nodesource.com/setup_{nodejs_version}.x \\\n"
                ));
                out.push_str("    && bash /tmp/nodesource_setup.sh \\\n");
                out.push_str("    && rm -f /tmp/nodesource_setup.sh \\\n");
                out.push_str("    && apt-get install -y nodejs \\\n");
                out.push_str("    && rm -rf /var/lib/apt/lists/*\n");
            }
            "git" | "wget" | "unzip" => {
                out.push_str(&format!(
                    "# Install {}\nRUN apt-get update && apt-get install -y {tool} && rm -rf /var/lib/apt/lists/*\n",
                    tool[..1].to_uppercase() + &tool[1..]
                ));
            }
            // Unknown tool names produce nothing, matching the Bash `*)` case.
            _ => {}
        }
    }
    out
}

/// Everything the nginx Dockerfile template needs from `.env`.
pub struct ToolchainOptions {
    pub tools: Vec<String>,
    pub apt_packages: Vec<String>,
    pub composer_version: String,
    pub nodejs_version: String,
}

/// The six web servers that have generators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Server {
    Nginx,
    Apache,
    Caddy,
    FrankenPhp,
    Swoole,
    /// The other half of Laravel Octane.
    ///
    /// Octane has exactly two drivers — Swoole and RoadRunner — and this
    /// application shipped one of them, which for a project using Octane is a
    /// coin toss it can lose. Everything about the shape is Swoole's: the CLI
    /// image, its own HTTP server on 8000, no FPM and no directory listing.
    /// What differs is that the server is a **Go binary** rather than a PHP
    /// extension, so nothing has to be compiled into PHP for it.
    RoadRunner,
}

impl Server {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "nginx" => Some(Server::Nginx),
            "apache" => Some(Server::Apache),
            "caddy" => Some(Server::Caddy),
            "frankenphp" => Some(Server::FrankenPhp),
            "swoole" => Some(Server::Swoole),
            "roadrunner" => Some(Server::RoadRunner),
            _ => None,
        }
    }

    /// `FROM php:<version>-<variant>`. Swoole is the odd one: it IS the HTTP
    /// server, so it runs on the CLI image rather than fpm or apache.
    fn base_image(self, php_version: &str) -> String {
        match self {
            Server::Nginx | Server::Caddy => format!("FROM php:{php_version}-fpm"),
            Server::Apache => format!("FROM php:{php_version}-apache"),
            // Both Octane drivers are the HTTP server themselves, so both run
            // on the CLI image rather than fpm or apache.
            Server::Swoole | Server::RoadRunner => format!("FROM php:{php_version}-cli"),
            // FrankenPHP ships its own image with the runtime baked in.
            Server::FrankenPhp => format!("FROM dunglas/frankenphp:1-php{php_version}-bookworm"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Server::Nginx => "Nginx + PHP-FPM",
            Server::Apache => "Apache + mod_php",
            Server::Caddy => "Caddy + PHP-FPM",
            Server::FrankenPhp => "FrankenPHP (Caddy + embedded PHP)",
            Server::Swoole => "Swoole",
            Server::RoadRunner => "RoadRunner",
        }
    }

    /// nginx and caddy proxy to PHP-FPM over TCP; the others do not use FPM.
    fn uses_fpm(self) -> bool {
        matches!(self, Server::Nginx | Server::Caddy)
    }
}

const NGINX_PREAMBLE: &str = "# Install Nginx and Supervisord with BuildKit cache\nRUN --mount=type=cache,target=/var/cache/apt,sharing=locked \\\n    --mount=type=cache,target=/var/lib/apt,sharing=locked \\\n    apt-get update && apt-get install -y \\\n    nginx \\\n    supervisor \\\n    && rm -rf /var/lib/apt/lists/*\n\n";

const CADDY_PREAMBLE: &str = "# Install Caddy and Supervisord with BuildKit cache\nRUN --mount=type=cache,target=/var/cache/apt,sharing=locked \\\n    --mount=type=cache,target=/var/lib/apt,sharing=locked \\\n    apt-get update && apt-get install -y \\\n    debian-keyring \\\n    debian-archive-keyring \\\n    apt-transport-https \\\n    curl \\\n    supervisor \\\n    && curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' | gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg \\\n    && curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' | tee /etc/apt/sources.list.d/caddy-stable.list \\\n    && apt-get update \\\n    && apt-get install -y caddy \\\n    && rm -rf /var/lib/apt/lists/*\n\n";

const FPM_TCP: &str = "# Configure PHP-FPM to listen on TCP port 127.0.0.1:9000\nRUN sed -i 's|listen = .*|listen = 127.0.0.1:9000|' /usr/local/etc/php-fpm.d/www.conf\n";

/// The runtime log-directory entrypoint, parameterised by server name.
fn entrypoint_script(log_dir: &str) -> String {
    format!(
        "# Create entrypoint script to ensure log directories exist at runtime\nRUN echo '#!/bin/bash' > /entrypoint.sh && \\\n    echo 'mkdir -p /var/log/{log_dir} /var/log/php-fpm' >> /entrypoint.sh && \\\n    echo 'touch /var/log/{log_dir}/access.log /var/log/{log_dir}/error.log' >> /entrypoint.sh && \\\n    echo 'chmod 666 /var/log/{log_dir}/*.log' >> /entrypoint.sh && \\\n    echo 'exec \"$@\"' >> /entrypoint.sh && \\\n    chmod +x /entrypoint.sh\n"
    )
}

const SUPERVISORD_CMD: &str = "\nWORKDIR /var/www/html\n\n# Use entrypoint to create log directories before starting supervisord\nENTRYPOINT [\"/entrypoint.sh\"]\nCMD [\"/usr/bin/supervisord\", \"-c\", \"/etc/supervisor/conf.d/supervisord.conf\"]\n";

/// FrankenPHP installs everything through its own `install-php-extensions`
/// helper, which handles core and PECL alike — so the careful batching the
/// other servers need does not apply here.
fn frankenphp_extension_block(plan: &Plan) -> String {
    let mut all: Vec<&str> = plan.docker_ext.iter().map(|s| s.as_str()).collect();
    all.extend(plan.pecl_requested.iter().map(|s| s.as_str()));
    if all.is_empty() {
        return String::new();
    }

    let mut out = String::from(
        "# Install PHP extensions via install-php-extensions\n# FrankenPHP provides this tool (supports both standard and PECL extensions)\nRUN install-php-extensions \\\n",
    );
    for (i, ext) in all.iter().enumerate() {
        let last = i + 1 == all.len();
        out.push_str(&format!("    {ext}{}\n", if last { "" } else { " \\" }));
    }
    out.push('\n');
    out
}

fn swoole_postamble(document_root: &str) -> String {
    let mut out = String::from("\n\n# Expose Swoole port\nEXPOSE 8000\n\n");

    out.push_str("# Swoole fallback server for non-Laravel projects\nRUN { \\\n");
    out.push_str("    echo '<?php'; \\\n");
    out.push_str("    echo '$http = new Swoole\\\\HTTP\\\\Server(\"0.0.0.0\", 8000);'; \\\n");
    out.push_str(&format!(
        "    echo '$http->set([\"document_root\" => \"/var/www/html/{document_root}\", \"enable_static_handler\" => true]);'; \\\n"
    ));
    out.push_str("    echo '$http->on(\"request\", function ($request, $response) {'; \\\n");
    out.push_str("    echo '    ob_start();'; \\\n");
    out.push_str(&format!(
        "    echo '    include \"/var/www/html/{document_root}/index.php\";'; \\\n"
    ));
    out.push_str("    echo '    $response->end(ob_get_clean());'; \\\n");
    out.push_str("    echo '});'; \\\n");
    out.push_str("    echo '$http->start();'; \\\n");
    out.push_str("    } > /swoole-server.php\n\n");

    out.push_str("# Entrypoint: Laravel Octane if available, otherwise standalone Swoole HTTP server\nRUN { \\\n");
    out.push_str("    echo '#!/bin/bash'; \\\n");
    out.push_str("    echo 'cd /var/www/html'; \\\n");
    out.push_str("    echo 'if [ -f artisan ]; then'; \\\n");
    out.push_str("    echo '    exec php artisan octane:start --server=swoole --host=0.0.0.0 --port=8000'; \\\n");
    out.push_str("    echo 'else'; \\\n");
    out.push_str("    echo '    exec php /swoole-server.php'; \\\n");
    out.push_str("    echo 'fi'; \\\n");
    out.push_str("    } > /swoole-entrypoint.sh && chmod +x /swoole-entrypoint.sh\n\n");
    out.push_str("WORKDIR /var/www/html\n\nCMD [\"/swoole-entrypoint.sh\"]\n");
    out
}

/// RoadRunner's half of Octane.
///
/// Shorter than Swoole's, and the difference is the whole reason both exist:
/// Swoole is a **PHP extension** that has to be compiled into the interpreter,
/// so its block installs a PECL module and two dev libraries. RoadRunner is a
/// **Go binary** that speaks to PHP over a pipe, so it is a download and a
/// `chmod` — nothing about the PHP build changes.
///
/// The fallback matters more here than it does for Swoole. Without `artisan`
/// there is no Octane, and RoadRunner without Octane needs a `.rr.yaml` and a
/// PSR-7 worker this application cannot write for somebody — so a non-Laravel
/// project gets PHP's own development server on the same port, which is a
/// working site rather than a container that exits. Swoole can fall back to a
/// twelve-line script because the extension *is* an HTTP server; the Go binary
/// has nothing to serve without a worker.
///
/// `rr get-binary` rather than a pinned URL: it resolves the right build for
/// the image's architecture, which a hardcoded release asset does not — and
/// this image is built on whatever the developer's machine is.
fn roadrunner_postamble(document_root: &str) -> String {
    let mut out = String::from("\n\n# Expose RoadRunner port\nEXPOSE 8000\n\n");

    out.push_str("# RoadRunner is a Go binary, not a PHP extension: nothing is compiled into PHP\nRUN --mount=type=cache,target=/var/cache/apt,sharing=locked \\\n    --mount=type=cache,target=/var/lib/apt,sharing=locked \\\n    apt-get update && apt-get install -y \\\n    curl \\\n    && rm -rf /var/lib/apt/lists/* \\\n    && curl -sSL https://raw.githubusercontent.com/roadrunner-server/roadrunner/master/download-latest.sh | sh -s -- -b /usr/local/bin \\\n    && chmod +x /usr/local/bin/rr\n\n");

    out.push_str(
        "# Entrypoint: Laravel Octane if available, otherwise PHP's own server\nRUN { \\\n",
    );
    out.push_str("    echo '#!/bin/bash'; \\\n");
    out.push_str("    echo 'cd /var/www/html'; \\\n");
    out.push_str("    echo 'if [ -f artisan ]; then'; \\\n");
    out.push_str("    echo '    exec php artisan octane:start --server=roadrunner --host=0.0.0.0 --port=8000'; \\\n");
    out.push_str("    echo 'else'; \\\n");
    out.push_str(&format!(
        "    echo '    exec php -S 0.0.0.0:8000 -t /var/www/html/{document_root}'; \\\n"
    ));
    out.push_str("    echo 'fi'; \\\n");
    out.push_str("    } > /roadrunner-entrypoint.sh && chmod +x /roadrunner-entrypoint.sh\n\n");
    out.push_str("WORKDIR /var/www/html\n\nCMD [\"/roadrunner-entrypoint.sh\"]\n");
    out
}

/// Render a PHP project's Dockerfile for any of the six servers.
///
/// Byte-for-byte equivalent to the Bash generators. The blank lines and their
/// placement are load-bearing for the differential test — they are artefacts of
/// how the Bash version concatenates heredocs, and reproducing them is what
/// proves nothing else drifted.
pub fn render_php_dockerfile(
    server: Server,
    project_name: &str,
    php_version: &str,
    document_root: &str,
    plan: &Plan,
    opts: &ToolchainOptions,
) -> String {
    let mut out = String::from("# syntax=docker/dockerfile:1.4\n\n");

    // The two Octane drivers have a bespoke header; the rest share one. The
    // note is not decoration — it is the answer to "why is this a cli image",
    // which is the first thing anybody reading the file asks.
    if server == Server::Swoole || server == Server::RoadRunner {
        out.push_str(&format!(
            "# Auto-generated Dockerfile for {project_name}\n# Server: {}\n# PHP Version: {php_version}\n# Note: Uses php-cli image - {} IS the HTTP server\n{}\n\n",
            server.label(),
            server.label(),
            server.base_image(php_version)
        ));
    } else {
        out.push_str(&format!(
            "# Auto-generated Dockerfile for {project_name}\n# Web Server: {}\n# PHP Version: {php_version}\n{}\n\n",
            server.label(),
            server.base_image(php_version)
        ));
    }

    match server {
        Server::Nginx => out.push_str(NGINX_PREAMBLE),
        Server::Caddy => out.push_str(CADDY_PREAMBLE),
        _ => {}
    }

    out.push_str(&apt_block(&plan.apt_packages, true));

    // Bash accumulates these as a literal `\nRUN …` string and then runs it
    // through `echo -e`, which expands the escape — so each command is
    // preceded by a blank line, and the block is followed by one more.
    if server != Server::FrankenPhp {
        for cmd in &plan.configure {
            out.push_str(&format!("\nRUN {cmd}"));
        }
        if !plan.configure.is_empty() {
            out.push_str("\n\n");
        }
    }

    if server == Server::FrankenPhp {
        out.push_str(&frankenphp_extension_block(plan));
    } else {
        out.push_str(&extension_install_block(plan));
        out.push_str(&pecl_install_block(plan));
    }

    out.push('\n');
    out.push_str(&apt_block(&opts.apt_packages, false));
    out.push('\n');
    out.push_str(&tools_block(
        &opts.tools,
        &opts.composer_version,
        &opts.nodejs_version,
    ));

    match server {
        Server::Nginx => {
            out.push_str("\n\n");
            out.push_str(FPM_TCP);
            out.push_str("\n# Remove 'main' log format reference from Nginx config\nRUN sed -i 's/ main;/;/' /etc/nginx/nginx.conf\n\n# Disable default Nginx site (it conflicts with our config)\nRUN rm -f /etc/nginx/sites-enabled/default\n\n# Copy Nginx configuration\nCOPY nginx.conf /etc/nginx/conf.d/default.conf\n\n# Copy Supervisord configuration\nCOPY supervisord.conf /etc/supervisor/conf.d/supervisord.conf\n\n");
            out.push_str(&entrypoint_script("nginx"));
            out.push_str(SUPERVISORD_CMD);
        }
        Server::Caddy => {
            out.push_str("\n\n");
            out.push_str(FPM_TCP);
            out.push_str("\n# Copy Caddyfile\nCOPY Caddyfile /etc/caddy/Caddyfile\n\n# Copy Supervisord configuration\nCOPY supervisord.conf /etc/supervisor/conf.d/supervisord.conf\n\n");
            out.push_str(&entrypoint_script("caddy"));
            out.push_str(SUPERVISORD_CMD);
        }
        Server::Apache => {
            out.push_str("\n\n# Enable Apache modules\nRUN a2enmod rewrite\n\n");
            out.push_str(&format!(
                "# Configure Apache DocumentRoot to /var/www/html/{document_root}\nENV APACHE_DOCUMENT_ROOT /var/www/html/{document_root}\nRUN sed -ri -e 's!/var/www/html!${{APACHE_DOCUMENT_ROOT}}!g' /etc/apache2/sites-available/000-default.conf\nRUN sed -ri -e 's!/var/www/!${{APACHE_DOCUMENT_ROOT}}!g' /etc/apache2/apache2.conf /etc/apache2/conf-available/*.conf\n\n"
            ));
            out.push_str("WORKDIR /var/www/html\n");
        }
        Server::FrankenPhp => {
            out.push_str(
                "\n\n# Copy FrankenPHP Caddyfile\nCOPY Caddyfile /etc/caddy/Caddyfile\n\n",
            );
            out.push_str("\nWORKDIR /var/www/html\n\nCMD [\"frankenphp\", \"run\", \"--config\", \"/etc/caddy/Caddyfile\"]\n");
        }
        Server::Swoole => out.push_str(&swoole_postamble(document_root)),
        Server::RoadRunner => out.push_str(&roadrunner_postamble(document_root)),
    }

    let _ = server.uses_fpm();
    out
}

/// Swoole forces its own runtime requirements into the plan.
///
/// The server cannot work without the `swoole` extension and `pcntl`, so the
/// generator adds them rather than letting a project fail at runtime for a
/// missing dependency the user could not reasonably know about.
pub fn apply_swoole_requirements(plan: &mut Plan, php_version: &str) {
    if !plan.pecl.iter().any(|(e, _)| e == "swoole") {
        let version = php_extensions().extensions.get("swoole").and_then(|s| {
            s.pecl_versions
                .get(php_version)
                .or_else(|| s.pecl_versions.get("default"))
                .filter(|v| !v.is_empty() && v.as_str() != "latest")
                .cloned()
        });
        plan.pecl.push(("swoole".to_string(), version));

        for dep in ["libssl-dev", "libcurl4-openssl-dev"] {
            if !plan.apt_packages.iter().any(|p| p == dep) {
                plan.apt_packages.push(dep.to_string());
            }
        }
        plan.apt_packages.sort();
        plan.apt_packages.dedup();
    }

    if !plan.docker_ext.iter().any(|e| e == "pcntl") {
        plan.docker_ext.push("pcntl".to_string());
    }
}

/// Render a Node project's Dockerfile.
///
/// Note where this lands: the Bash generator writes it into the project SOURCE
/// directory, not `generated/projects/`, because the build context has to be
/// the real source for `COPY . .` to work. That asymmetry with PHP projects is
/// surprising but load-bearing.
/// The base image a node project builds on.
///
/// Named rather than inlined into the `FROM` line, because a second reader
/// appeared: [`crate::editor`] has to know whether the userland is glibc or
/// musl before it will attach an editor to the container, and the only honest
/// answer is the image this Dockerfile actually says. Written twice, the two
/// would agree until the day node's tags changed and then disagree silently —
/// and the disagreement would surface as an editor server that unpacks and
/// cannot run.
pub fn node_base_image(version: &str) -> String {
    format!("node:{version}-alpine")
}

pub fn render_node_dockerfile(project_name: &str, node: &crate::manifest::NodeConfig) -> String {
    let mut out = String::new();
    out.push_str("# Auto-generated by Stackvo — standalone Node.js runtime\n");
    out.push_str(&format!("# Project: {project_name}\n"));
    out.push_str(&format!("FROM {}\n\n", node_base_image(&node.version)));
    out.push_str("WORKDIR /app\n\n");

    // Emitted only when the manifest names a package manager, so a project
    // that never asked builds the image it has always built — byte for byte,
    // which `fixtures_differential.rs` checks.
    //
    // Before `COPY . .`, and that ordering is the point rather than tidiness:
    // `corepack enable` installs the shims, and the shim reads
    // `packageManager` out of `package.json` when it first runs. Enabling after
    // the copy would work too; enabling before it means the layer is cached
    // across every source change, and this layer is the one that reaches the
    // network.
    if let Some(pm) = node.package_manager.as_deref() {
        out.push_str(&format!(
            "# Pin the package manager (reads `packageManager` from package.json)\n\
             RUN corepack enable {pm}\n\n"
        ));
    }

    out.push_str("# Copy project source (node_modules excluded via .dockerignore)\nCOPY . .\n\n");
    out.push_str(&format!("# Install dependencies\nRUN {}\n", node.install));

    if let Some(build) = node.build.as_deref().filter(|b| !b.is_empty()) {
        out.push_str(&format!(
            "\n# Build for production\nENV NODE_ENV=production\nRUN {build}\n"
        ));
    }

    out.push_str(&format!(
        "\n# Network configuration (Traefik proxies to this port)\nENV HOST=0.0.0.0\nENV PORT={port}\nEXPOSE {port}\n",
        port = node.port
    ));
    out.push_str(&format!(
        "\n# Start the application\nCMD [\"sh\", \"-c\", \"{}\"]\n",
        node.start
    ));
    out
}

/// Keeps host `node_modules` and build output out of the image — copying them
/// in is how you get an arm64 binary in an amd64 container.
pub const NODE_DOCKERIGNORE: &str = "node_modules\n.output\n.nuxt\ndist\n.git\n.gitignore\n*.log\nnpm-debug.log*\nDockerfile\n.dockerignore\n";

// =================================================== the six lang runtimes

/// Per-runtime facts the shared template needs: the image, its tag suffix,
/// and what must never be copied into the build context — each ecosystem's
/// version of the arm64-binary-in-an-amd64-container mistake.
fn lang_image(runtime: &str) -> Option<(&'static str, &'static str)> {
    match runtime {
        "python" => Some(("python", "-slim")),
        "go" => Some(("golang", "")),
        "ruby" => Some(("ruby", "-slim")),
        "rust" => Some(("rust", "")),
        "bun" => Some(("oven/bun", "-alpine")),
        // No suffix, and the version carries the whole tag — `denoland/deno`
        // publishes only patch-level tags. See `manifest::lang_defaults`.
        "deno" => Some(("denoland/deno", "")),
        _ => None,
    }
}

/// `FROM` line for a lang runtime, without the rest of the Dockerfile.
///
/// Public for [`crate::devcontainer`], which needs the same base image and
/// none of what follows it: the dev Dockerfile copies the source, installs and
/// sets a `CMD`, and a container somebody develops *inside* must do none of
/// those three. Derived here rather than there so the two cannot disagree
/// about which image a runtime means.
pub fn lang_base_image(runtime: &str, version: &str) -> Option<String> {
    let (image, suffix) = lang_image(runtime)?;
    Some(format!("{image}:{version}{suffix}"))
}

pub fn lang_dockerignore(runtime: &str) -> Option<&'static str> {
    match runtime {
        "python" => Some(
            "__pycache__\n*.pyc\n.venv\nvenv\n.mypy_cache\n.pytest_cache\n.git\n.gitignore\n*.log\nDockerfile\n.dockerignore\n",
        ),
        // `node_modules` in both: a Go or Rust application with a Vite
        // frontend — Laravel for Go and for Rust are two — keeps a
        // `package.json` at its root, and the tree a host `npm install` leaves
        // is hundreds of megabytes of host-platform binaries the image neither
        // runs nor should carry. The built assets in `public/build` still come.
        "go" => Some("bin\nnode_modules\n.git\n.gitignore\n*.log\nDockerfile\n.dockerignore\n"),
        "ruby" => Some(
            ".bundle\nvendor/bundle\nlog\ntmp\n.git\n.gitignore\n*.log\nDockerfile\n.dockerignore\n",
        ),
        "rust" => Some(
            "target\nnode_modules\n.git\n.gitignore\n*.log\nDockerfile\n.dockerignore\n",
        ),
        // The lockfile is deliberately NOT excluded, in either of these: it is
        // the whole point of copying the project in. What must not come is the
        // installed tree — a `node_modules` built on an arm64 laptop carries
        // arm64 binaries into an amd64 image, which is the mistake every entry
        // in this table is a version of.
        "bun" => Some(
            "node_modules\n.output\ndist\n.git\n.gitignore\n*.log\nDockerfile\n.dockerignore\n",
        ),
        "deno" => Some(
            "node_modules\nvendor\n.output\ndist\n.git\n.gitignore\n*.log\nDockerfile\n.dockerignore\n",
        ),
        _ => None,
    }
}

/// The Dockerfile for a `LANG_RUNTIMES` project — the node template's shape,
/// one runtime knob per line: same snapshot container (`COPY . .`, no bind
/// mount), same Traefik-facing HOST/PORT contract, same `sh -c` start.
pub fn render_lang_dockerfile(
    runtime: &str,
    project_name: &str,
    lang: &crate::manifest::LangConfig,
) -> crate::error::Result<String> {
    let (image, tag_suffix) = lang_image(runtime)
        .ok_or_else(|| unsupported(format!("{runtime} is not a lang runtime")))?;
    let label = match runtime {
        "python" => "Python",
        "go" => "Go",
        "ruby" => "Ruby",
        "rust" => "Rust",
        "bun" => "Bun",
        "deno" => "Deno",
        other => other,
    };

    let mut out = String::new();
    out.push_str(&format!(
        "# Auto-generated by Stackvo — standalone {label} runtime\n"
    ));
    out.push_str(&format!("# Project: {project_name}\n"));
    out.push_str(&format!("FROM {image}:{}{tag_suffix}\n\n", lang.version));
    out.push_str("WORKDIR /app\n\n");
    out.push_str(
        "# Copy project source (build artefacts excluded via .dockerignore)\nCOPY . .\n\n",
    );

    if let Some(install) = lang.install.as_deref().filter(|s| !s.is_empty()) {
        out.push_str(&format!("# Install dependencies\nRUN {install}\n\n"));
    }
    if let Some(build) = lang.build.as_deref().filter(|s| !s.is_empty()) {
        out.push_str(&format!("# Build for production\nRUN {build}\n\n"));
    }

    out.push_str(&format!(
        "# Network configuration (Traefik proxies to this port)\nENV HOST=0.0.0.0\nENV PORT={port}\nEXPOSE {port}\n",
        port = lang.port
    ));
    out.push_str(&format!(
        "\n# Start the application\nCMD [\"sh\", \"-c\", \"{}\"]\n",
        lang.start
    ));
    Ok(out)
}

/// Convenience: resolve and render from a manifest in one call.
pub fn render_from_manifest(
    manifest: &Manifest,
    opts: &ToolchainOptions,
    strict: bool,
    default_server: &str,
) -> crate::error::Result<String> {
    if manifest.runtime == "node" {
        let node = manifest
            .node
            .as_ref()
            .ok_or_else(|| unsupported("runtime is node but there is no node block"))?;
        return Ok(render_node_dockerfile(&manifest.name, node));
    }

    if crate::manifest::LANG_RUNTIMES.contains(&manifest.runtime.as_str()) {
        let lang = manifest.lang.as_ref().ok_or_else(|| {
            unsupported(format!(
                "runtime is {} but there is no config block",
                manifest.runtime
            ))
        })?;
        return render_lang_dockerfile(&manifest.runtime, &manifest.name, lang);
    }

    let php = manifest
        .php
        .as_ref()
        .ok_or_else(|| unsupported("not a PHP project"))?;
    let server = Server::parse(manifest.server_or(default_server))
        .ok_or_else(|| unsupported(format!("unknown server: {:?}", manifest.server)))?;

    let mut plan = resolve(&php.version, &php.extensions, strict)?;
    if server == Server::Swoole {
        apply_swoole_requirements(&mut plan, &php.version);
    }

    Ok(render_php_dockerfile(
        server,
        &manifest.name,
        &php.version,
        manifest.document_root.as_deref().unwrap_or("public"),
        &plan,
        opts,
    ))
}

// ================================================== project config files

/// A directive the settings can set, and where nginx wants it.
///
/// A table rather than a field per knob: adding one is a line here plus a line
/// in `EMBEDDED`, and the renderer does not grow. It also keeps the default in
/// the same place as the name, which is what makes "emit nothing when it was
/// not changed" a property of the table rather than nine separate `if`s.
pub struct Directive {
    /// The `.env` key.
    pub key: &'static str,
    /// The nginx directive. `gzip_types` takes a list; the rest take one value.
    pub name: &'static str,
    /// nginx's own default. A value equal to this emits nothing at all.
    pub default: &'static str,
    pub scope: Scope,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Scope {
    /// Inside `server { }`.
    Server,
    /// Inside the `location ~ \.php$` block — a timeout on waiting for PHP
    /// applies to nothing else, and at server level it would be inherited by
    /// blocks that never talk to FastCGI.
    Php,
}

/// What the app exposes, and nothing else.
///
/// Ports are missing on purpose: the container listens on 80 and Traefik
/// terminates TLS, so a port here would contradict the routing label that
/// points at it. So are modules and the server root — one is baked into the
/// image, the other is the container's own path.
pub const NGINX_DIRECTIVES: [Directive; 9] = [
    Directive {
        key: "SERVER_MAX_BODY_SIZE",
        name: "client_max_body_size",
        default: "1m",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_CLIENT_BODY_TIMEOUT",
        name: "client_body_timeout",
        default: "60",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_KEEPALIVE_TIMEOUT",
        name: "keepalive_timeout",
        default: "75",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_TCP_NODELAY",
        name: "tcp_nodelay",
        default: "on",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_GZIP",
        name: "gzip",
        default: "off",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_GZIP_COMP_LEVEL",
        name: "gzip_comp_level",
        default: "1",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_GZIP_TYPES",
        name: "gzip_types",
        default: "",
        scope: Scope::Server,
    },
    Directive {
        key: "SERVER_FASTCGI_CONNECT_TIMEOUT",
        name: "fastcgi_connect_timeout",
        default: "60",
        scope: Scope::Php,
    },
    Directive {
        key: "SERVER_FASTCGI_SEND_TIMEOUT",
        name: "fastcgi_send_timeout",
        default: "60",
        scope: Scope::Php,
    },
];

/// The directive with this `.env` key.
///
/// Callers that want one directive out of the table ask for it by key rather
/// than by position. The table is not sorted by anything a reader could rely
/// on, so a position is a claim about the order of a list whose most likely
/// edit — adding a directive — is exactly what breaks it: an insert would slide
/// `[0]` off `client_max_body_size` and Caddy would emit `max_size 60` from the
/// body timeout. That version compiles and no test covers it.
///
/// The panic is the point. Every caller passes a literal that appears in the
/// table above, so a `None` here means the key was renamed in one place and not
/// the other, and the two unit tests below fail rather than the generator
/// quietly dropping a directive a workspace had set.
pub fn directive(key: &str) -> &'static Directive {
    NGINX_DIRECTIVES
        .iter()
        .chain(std::iter::once(&FASTCGI_READ))
        .find(|d| d.key == key)
        .unwrap_or_else(|| panic!("no server directive is keyed {key}"))
}

/// The read timeout is separate only because it shipped first, under a name
/// without `READ` in it. Renaming it would move somebody's setting silently.
pub const FASTCGI_READ: Directive = Directive {
    key: "SERVER_FASTCGI_TIMEOUT",
    name: "fastcgi_read_timeout",
    default: "60",
    scope: Scope::Php,
};

/// The server settings a workspace has actually changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerSettings {
    values: std::collections::BTreeMap<String, String>,
}

impl ServerSettings {
    pub fn from_env(env: &crate::config::Env) -> Self {
        let mut values = std::collections::BTreeMap::new();
        for d in NGINX_DIRECTIVES
            .iter()
            .chain(std::iter::once(&FASTCGI_READ))
        {
            if let Some(v) = env.get(d.key) {
                values.insert(d.key.to_string(), v.to_string());
            }
        }
        Self { values }
    }

    /// Is this worth writing down?
    ///
    /// A setting left at the server's own default emits nothing, so a
    /// workspace nobody has configured generates exactly the bytes it did
    /// before any of this existed — which is what keeps an untouched checkout
    /// from reporting drift the first time it regenerates. `1M` and `1m` are
    /// the same limit spelled two ways.
    fn value_of(&self, d: &Directive) -> Option<&str> {
        let value = self.values.get(d.key)?.trim();
        (!value.is_empty() && !value.eq_ignore_ascii_case(d.default)).then_some(value)
    }

    /// The lines for one scope, already indented.
    fn lines(&self, scope: Scope, indent: &str) -> String {
        let mut out = String::new();
        for d in NGINX_DIRECTIVES
            .iter()
            .chain(std::iter::once(&FASTCGI_READ))
        {
            if d.scope != scope {
                continue;
            }
            if let Some(value) = self.value_of(d) {
                out.push_str(indent);
                out.push_str(d.name);
                out.push(' ');
                out.push_str(value);
                out.push_str(";\n");
            }
        }
        out
    }

    /// Caddy speaks none of nginx's grammar, so it gets the two settings that
    /// have an equivalent rather than a translation of all nine.
    fn caddy(&self) -> String {
        let mut out = String::new();
        if let Some(size) = self.value_of(directive("SERVER_MAX_BODY_SIZE")) {
            out.push_str(&format!(
                "\x20   request_body {{\n\x20       max_size {size}\n\x20   }}\n"
            ));
        }
        if self
            .value_of(directive("SERVER_GZIP"))
            .is_some_and(|v| v == "on")
        {
            out.push_str("\x20   encode gzip\n");
        }
        out
    }
}

/// One workspace's extra directives, read once per generate rather than once
/// per project — the files do not change while a generate is running, and a
/// stack with twenty projects would otherwise open them forty times.
#[derive(Debug, Clone, Default)]
pub struct ServerExtras {
    pub nginx: String,
    pub caddy: String,
    /// FrankenPHP writes a Caddyfile of its own, so it takes directives too.
    ///
    /// It was left out when this was built, and the omission was invisible: the
    /// settings pane greyed it out beside Apache and Swoole and explained the
    /// two of them, so the third looked like it had been considered. It had
    /// not. Apache and Swoole genuinely have no file — Apache is configured by
    /// `sed` inside its own Dockerfile and Swoole by an inline script — while
    /// FrankenPHP has `Caddyfile`, in the same place, for the same reason.
    ///
    /// A separate file from `caddy` rather than a shared one: the two grammars
    /// overlap but the servers do not. `php_fastcgi` belongs in the Caddy one
    /// and means nothing to FrankenPHP, which serves PHP itself.
    pub frankenphp: String,
}

impl ServerExtras {
    /// A copy with one server's block extended.
    ///
    /// The workspace's directives stay first and the appended ones follow, so a
    /// per-project switch adds to what somebody wrote rather than arguing with
    /// it — and the servers with no configuration file get nothing, which is
    /// the same boundary the fields above describe.
    pub fn with_appended(&self, server: &str, directives: &str) -> Self {
        let extend = |current: &str| {
            if current.trim().is_empty() {
                directives.to_string()
            } else {
                format!("{current}\n{directives}")
            }
        };

        let mut out = self.clone();
        match server {
            "nginx" => out.nginx = extend(&self.nginx),
            "caddy" => out.caddy = extend(&self.caddy),
            "frankenphp" => out.frankenphp = extend(&self.frankenphp),
            _ => {}
        }
        out
    }

    pub fn load(root: &std::path::Path, env: &crate::config::Env) -> Self {
        Self {
            nginx: server_extra(root, "nginx", env),
            caddy: server_extra(root, "caddy", env),
            frankenphp: server_extra(root, "frankenphp", env),
        }
    }
}

/// Where a workspace's extra server directives live.
pub fn server_config_path(root: &std::path::Path, server: &str) -> std::path::PathBuf {
    root.join("core/servers").join(format!("{server}.conf"))
}

/// The user's extra directives for one server, indented into place.
///
/// Comments and blank lines are dropped rather than copied through. That is
/// what lets the shipped file be nothing but an explanation of itself: a
/// workspace where nobody has written a directive emits the same bytes it did
/// before this existed, so an untouched checkout never shows up as drift.
///
/// Variables are substituted with the same engine the other templates use, so
/// a directive can refer to `{{ DEFAULT_TLD_SUFFIX }}` and mean it.
pub fn server_extra(root: &std::path::Path, server: &str, env: &crate::config::Env) -> String {
    let path = server_config_path(root, server);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return String::new();
    };

    let rendered = crate::template::render(&raw, &crate::template::variables(env, root));
    let body: Vec<&str> = rendered
        .lines()
        .filter(|line| {
            let t = line.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .collect();

    if body.is_empty() {
        return String::new();
    }

    // Four spaces, matching the generated block. A directive pasted at column
    // zero is still valid config; making it line up is the difference between
    // a file somebody will read again and one they will not.
    let mut out = String::from("\n");
    for line in body {
        out.push_str("    ");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The nginx vhost the Dockerfile `COPY`s — Bash's heredoc byte for byte,
/// including the two lines that end in four trailing spaces. Reproducing the
/// whitespace is not pedantry: the takeover check compares bytes, and a
/// "cleaned up" line here is a diff that blocks the handover.
pub fn render_nginx_conf(document_root: &str) -> String {
    render_nginx_conf_with(
        document_root,
        &ServerSettings::from_env(&crate::config::Env::default()),
        "",
    )
}

pub fn render_nginx_conf_with(document_root: &str, limits: &ServerSettings, extra: &str) -> String {
    // Appended to their own blocks rather than woven in, so the untouched file
    // stays byte-identical to what Bash wrote.
    let body = limits.lines(Scope::Server, "    ");
    let timeout = limits.lines(Scope::Php, "        ");

    format!(
        "server {{\n\
         \x20   listen 80;\n\
         \x20   server_name _;\n\
         \x20   \n\
         \x20   # Explicit log paths\n\
         \x20   access_log /var/log/nginx/access.log;\n\
         \x20   error_log /var/log/nginx/error.log;\n\
         \x20   \n\
         \x20   root /var/www/html/{document_root};\n\
         \x20   index index.php index.html;\n\
         {body}\
         \n\
         \x20   location / {{\n\
         \x20       try_files $uri $uri/ /index.php?$query_string;\n\
         \x20   }}\n\
         \n\
         \x20   location ~ \\.php$ {{\n\
         \x20       fastcgi_pass 127.0.0.1:9000;\n\
         \x20       fastcgi_index index.php;\n\
         \x20       fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;\n\
         \x20       include fastcgi_params;\n\
         {timeout}\
         \x20   }}\n\
         \n\
         \x20   location ~ /\\.ht {{\n\
         \x20       deny all;\n\
         \x20   }}\n\
         {extra}\
         }}\n"
    )
}

/// The supervisord config shared by nginx and caddy: PHP-FPM plus the web
/// server, foreground, everything to the container's stdout/stderr. The web
/// server block is the only variable part, exactly as in
/// `generate_supervisord_config`.
///
/// ## The one place byte parity is deliberately broken
///
/// Everything else here is held byte-for-byte against what the Bash generator
/// wrote, and the module header says why. This function is not, and the reason
/// is worth stating rather than discovering in a diff.
///
/// The Bash version wrote no `[unix_http_server]`, no `[rpcinterface:supervisor]`
/// and no `[supervisorctl]`. Without those three, supervisord opens no RPC
/// surface at all — so `supervisorctl status` inside the container answers
/// "refused connection", and the two processes it is supervising cannot be
/// seen, started or stopped by anything. Every nginx and caddy project has had
/// a supervisord in it the whole time and nothing has ever been able to talk
/// to it.
///
/// The socket is a **Unix socket inside the container**, mode 0700. Nothing is
/// published, no port is opened, and no password is set because there is
/// nobody outside the container to authenticate: reaching it means already
/// being able to run a process in there, which is the same line
/// [`crate::hooks`] draws around an `exec` step.
///
/// The cost is real and is paid once: a project built before this change has an
/// image whose config predates the socket, and it has to be rebuilt before the
/// Supervisor pane can reach it. The pane says so rather than reporting the
/// project as broken.
#[cfg(test)]
fn render_supervisord_conf(webserver: &str, command: &str) -> String {
    render_supervisord_conf_with(webserver, command, &[])
}

/// The web server's command line under supervisord, per server.
///
/// Named once, here, because two callers need it: the generated file, and
/// `supervisor_apply` pushing the same text into a running container. Two
/// spellings of `nginx -g 'daemon off;'` would be the config baked into the
/// image and the config the daemon was told to reload disagreeing.
fn supervised_server(server: Server) -> Option<(&'static str, &'static str)> {
    match server {
        Server::Nginx => Some(("nginx", "/usr/sbin/nginx -g 'daemon off;'")),
        Server::Caddy => Some(("caddy", "/usr/bin/caddy run --config /etc/caddy/Caddyfile")),
        _ => None,
    }
}

/// The whole `supervisord.conf` for a project, or `None` when its server does
/// not run under supervisord.
///
/// This is the one renderer for that file. `write_generated` writes what it
/// returns beside the Dockerfile, and the supervisor pane's *apply* pushes
/// what it returns into the running container — so what a rebuild bakes in
/// and what the daemon reloads now are the same bytes by construction, and
/// the `processes` block of the manifest reaches both.
pub fn supervisord_conf_for(manifest: &Manifest, default_server: &str) -> Option<String> {
    if manifest.runtime != "php" {
        return None;
    }
    let server = Server::parse(manifest.server_or(default_server))?;
    let (name, command) = supervised_server(server)?;
    Some(render_supervisord_conf_with(
        name,
        command,
        &manifest.processes,
    ))
}

/// [`render_supervisord_conf`] with the project's own processes appended —
/// see [`crate::processes::render`] for the block each one becomes.
fn render_supervisord_conf_with(
    webserver: &str,
    command: &str,
    processes: &[crate::processes::Process],
) -> String {
    let mut conf = render_supervisord_base(webserver, command);
    conf.push_str(&crate::processes::render(processes));
    conf
}

fn render_supervisord_base(webserver: &str, command: &str) -> String {
    format!(
        "[supervisord]\n\
         nodaemon=true\n\
         user=root\n\
         logfile=/var/log/supervisord.log\n\
         pidfile=/var/run/supervisord.pid\n\
         \n\
         [unix_http_server]\n\
         file=/var/run/supervisor.sock\n\
         chmod=0700\n\
         \n\
         [rpcinterface:supervisor]\n\
         supervisor.rpcinterface_factory = supervisor.rpcinterface:make_main_rpcinterface\n\
         \n\
         [supervisorctl]\n\
         serverurl=unix:///var/run/supervisor.sock\n\
         \n\
         [program:php-fpm]\n\
         command=/usr/local/sbin/php-fpm -F\n\
         autostart=true\n\
         autorestart=true\n\
         stdout_logfile=/dev/stdout\n\
         stdout_logfile_maxbytes=0\n\
         stderr_logfile=/dev/stderr\n\
         stderr_logfile_maxbytes=0\n\
         \n\
         [program:{webserver}]\n\
         command={command}\n\
         autostart=true\n\
         autorestart=true\n\
         stdout_logfile=/dev/stdout\n\
         stdout_logfile_maxbytes=0\n\
         stderr_logfile=/dev/stderr\n\
         stderr_logfile_maxbytes=0\n"
    )
}

/// Caddy behind PHP-FPM — like the nginx heredoc, its blank-looking lines
/// carry four trailing spaces.
pub fn render_caddyfile(document_root: &str) -> String {
    render_caddyfile_with(
        document_root,
        &ServerSettings::from_env(&crate::config::Env::default()),
        "",
    )
}

pub fn render_caddyfile_with(document_root: &str, limits: &ServerSettings, extra: &str) -> String {
    let body = limits.caddy();

    format!(
        ":80 {{\n\
         \x20   root * /var/www/html/{document_root}\n\
         \x20   \n\
         \x20   # Enable PHP-FPM (localhost - same container)\n\
         \x20   php_fastcgi 127.0.0.1:9000\n\
         \x20   \n\
         \x20   # Enable file server\n\
         \x20   file_server\n\
         {body}\
         \x20   \n\
         \x20   # Logging\n\
         \x20   log {{\n\
         \x20       output stdout\n\
         \x20       format console\n\
         \x20   }}\n\
         {extra}\
         }}\n"
    )
}

/// FrankenPHP's Caddyfile — `php_server`, no FPM, and (unlike the caddy one)
/// genuinely empty blank lines.
pub fn render_frankenphp_caddyfile(document_root: &str) -> String {
    render_frankenphp_caddyfile_with(document_root, "")
}

/// The same, with the workspace's extra directives appended to the site block.
///
/// `extra` is empty for any workspace that has not written directives — see
/// [`server_extra`] — so the bytes are unchanged for everyone who has not asked
/// for a change, and the byte-for-byte comparison against the Bash generator
/// still holds.
pub fn render_frankenphp_caddyfile_with(document_root: &str, extra: &str) -> String {
    format!(
        "{{\n\
         \x20   # FrankenPHP global options\n\
         \x20   frankenphp\n\
         \n\
         \x20   # Disable automatic HTTPS in development (Traefik handles TLS)\n\
         \x20   auto_https off\n\
         }}\n\
         \n\
         :80 {{\n\
         \x20   root * /var/www/html/{document_root}\n\
         \n\
         \x20   # FrankenPHP php_server directive (replaces php_fastcgi)\n\
         \x20   # No separate PHP-FPM process needed\n\
         \x20   php_server\n\
         \n\
         \x20   # Enable file server for static assets\n\
         \x20   file_server\n\
         \n\
         \x20   # Logging\n\
         \x20   log {{\n\
         \x20       output stdout\n\
         \x20       format console\n\
         \x20   }}\n\
         {extra}\
         }}\n"
    )
}

/// Every file the Bash generator writes beside a project's Dockerfile, as
/// `(filename, bytes)`.
///
/// Empty for apache and swoole — their configuration lives inside the
/// Dockerfile (`sed` on Apache's own files, an inline Swoole server script) —
/// and for node, which has no config files at all. That emptiness is data,
/// not a gap: a caller comparing the set against disk learns there is nothing
/// to compare, rather than skipping silently.
///
/// The three that do write a file — nginx, caddy, frankenphp — are exactly the
/// three that accept extra directives. That is not a coincidence to maintain by
/// hand: `a_server_that_writes_a_config_file_accepts_directives` asserts it.
pub fn render_project_config_files(
    manifest: &Manifest,
    default_server: &str,
) -> Vec<(&'static str, String)> {
    render_project_config_files_with(
        manifest,
        &ServerSettings::from_env(&crate::config::Env::default()),
        &ServerExtras::default(),
        default_server,
    )
}

pub fn render_project_config_files_with(
    manifest: &Manifest,
    limits: &ServerSettings,
    extra: &ServerExtras,
    default_server: &str,
) -> Vec<(&'static str, String)> {
    if manifest.runtime == "node" {
        return Vec::new();
    }
    let Some(server) = Server::parse(manifest.server_or(default_server)) else {
        return Vec::new();
    };
    let document_root = manifest.document_root.as_deref().unwrap_or("public");

    // The supervisord file is rendered by the same function the apply path
    // calls, so the two cannot drift; `expect` because the arms below are the
    // two servers that function answers for.
    let supervisord = || {
        supervisord_conf_for(manifest, default_server)
            .expect("nginx and caddy run under supervisord")
    };

    match server {
        Server::Nginx => vec![
            (
                "nginx.conf",
                render_nginx_conf_with(document_root, limits, &extra.nginx),
            ),
            ("supervisord.conf", supervisord()),
        ],
        Server::Caddy => vec![
            (
                "Caddyfile",
                render_caddyfile_with(document_root, limits, &extra.caddy),
            ),
            ("supervisord.conf", supervisord()),
        ],
        Server::FrankenPhp => vec![(
            "Caddyfile",
            render_frankenphp_caddyfile_with(document_root, &extra.frankenphp),
        )],
        // Three servers write nothing here, for the same reason: their
        // configuration is not a file this application copies in. Apache is
        // configured by `sed` in its own Dockerfile, Swoole by an inline PHP
        // script, and RoadRunner by a `.rr.yaml` the project owns — Octane
        // publishes one, and generating a second would be this application
        // arguing with the framework's own file.
        Server::Apache | Server::Swoole | Server::RoadRunner => Vec::new(),
    }
}

// ================================================================ compose

/// A project's entry in `generated/docker-compose.projects.yml`.
///
/// Two asymmetries are load-bearing and reproduced exactly:
///
///   - **Build context.** PHP projects use `./projects/<name>`, Node uses
///     `../projects/<name>`. Compose resolves both against the compose file's
///     own directory (`generated/`), so each points at wherever that runtime's
///     Dockerfile actually lands — see CONFLICTS.md C-19.
///   - **Trailing whitespace.** The nginx, apache and caddy heredocs leave
///     trailing spaces on their blank lines; frankenphp, swoole and node do
///     not. Meaningless to YAML, but reproducing it is what proves nothing
///     else drifted.
pub struct ComposeProject<'a> {
    pub name: &'a str,
    pub domain: &'a str,
    /// Extra hostnames from the manifest, in the order it lists them. Empty for
    /// every project that has not asked for any, which is why the rule this
    /// produces is unchanged for them.
    pub aliases: &'a [String],
    pub runtime_server: Option<Server>,
    /// Only Node projects have one; PHP projects proxy to port 80 (or 8000 for
    /// Swoole, which is its own HTTP server).
    pub node_port: Option<u16>,
    pub php_version: Option<&'a str>,
    /// Containers this repository declared, in the order it declared
    /// them. Empty for every project that has not asked for one, which is
    /// every project that existed before the field did.
    pub sidecars: &'a crate::sidecar::Declared,
    /// Other directories of this repository, each built with its own runtime.
    ///
    /// Empty for every single-runtime project, which is why the compose block
    /// this produces is byte for byte what it always was for one — the property
    /// `fixtures_differential.rs` freezes.
    pub components: &'a crate::component::Declared,
}

/// Traefik uses dots as separators in router names, so a project called
/// `parser.ajans` becomes `parser-ajans`.
pub fn traefik_name(project: &str) -> String {
    project.replace('.', "-")
}

/// The router rule for one project's hostnames.
///
/// With no aliases this is `Host(`shop.loc`)` and nothing else — byte for byte
/// what it has always been, which `fixtures_differential.rs` freezes and which
/// is why this is a separate function rather than a loop that happens to
/// produce the same string for one element.
///
/// A wildcard cannot go in `Host()`: Traefik matches that literally, so
/// ``Host(`*.shop.loc`)`` is a rule for a host whose first label is an
/// asterisk. `HostRegexp` is the matcher for it, and in Traefik v3 it takes a
/// plain Go regular expression — anchored here, because an unanchored
/// `.+[.]shop[.]loc` also matches `x.shop.loc.attacker.test`.
///
/// ## Why `[.]` and not `\.`
///
/// Because this string ends up inside a **double-quoted YAML scalar** — the
/// compose label — and `\.` is not a YAML escape sequence. The first version
/// emitted `\.` and `docker compose config` answered "found unknown escape
/// character": not a rule that failed to match, a compose file that would not
/// parse at all, taking every other project down with it. It was found by
/// running the output rather than reading it, which is what
/// `examples/router_rule.rs` is for.
///
/// Doubling the backslash would also work and is what a second escaping layer
/// always looks like right up until somebody reformats one of the layers.
/// `[.]` is the same character class to every regexp engine and passes through
/// YAML, Docker labels and Go untouched. `no_backslash_reaches_the_label` is
/// the gate that keeps a well-meaning tidy-up from putting one back.
pub fn traefik_rule(domain: &str, aliases: &[String]) -> String {
    let mut clauses = vec![format!("Host(`{domain}`)")];

    for alias in aliases {
        match alias.strip_prefix("*.") {
            Some(base) => clauses.push(format!(
                "HostRegexp(`^[a-zA-Z0-9-]+[.]{}$`)",
                base.replace('.', "[.]")
            )),
            None => clauses.push(format!("Host(`{alias}`)")),
        }
    }

    clauses.join(" || ")
}

fn traefik_labels(project: &str, domain: &str, aliases: &[String], port: u16) -> String {
    let name = traefik_name(project);
    let rule = traefik_rule(domain, aliases);
    format!(
        "    labels:\n\
         \x20     - \"traefik.enable=true\"\n\
         \x20     - \"traefik.http.routers.{name}.rule={rule}\"\n\
         \x20     - \"traefik.http.routers.{name}.entrypoints=websecure\"\n\
         \x20     - \"traefik.http.routers.{name}.tls=true\"\n\
         \x20     - \"traefik.http.services.{name}.loadbalancer.server.port={port}\"\n"
    )
}

/// Render one service block.
///
/// `host_root` is the absolute path of the StackVo checkout on the host — it
/// goes into the bind mounts verbatim, which is the one place the generated
/// output is machine-specific.
pub fn render_compose_service(
    project: &ComposeProject,
    host_root: &str,
    projects_root: &str,
) -> String {
    let name = project.name;

    // Blank lines carry trailing spaces for these three; see the doc comment.
    //
    // The PHP context stays relative: `./projects` resolves against the compose
    // file's own directory, which is `generated/`, so it points at the
    // Dockerfiles this app writes — app-owned, and unaffected by where the user
    // keeps their code. Node's `../projects` did point at the user's tree,
    // because its build needs the real source for `COPY . .`, so that one has
    // to become the chosen path. Absolute rather than relative: there is no
    // relative path from `generated/` to a directory on another volume.
    let (pad, context) = match project.runtime_server {
        None => ("", projects_root),
        Some(Server::Nginx) | Some(Server::Apache) | Some(Server::Caddy) => ("    ", "./projects"),
        _ => ("", "./projects"),
    };

    // Apache tags its image with the PHP version; everything else uses latest.
    let tag = match (project.runtime_server, project.php_version) {
        (Some(Server::Apache), Some(v)) => v.to_string(),
        _ => "latest".to_string(),
    };

    // The image reference — and only that — is forced lower-case. Docker
    // refuses `stackvo-Aksoyca:latest` with "repository name must be
    // lowercase", which fails the build rather than the project, so a
    // directory that already has capitals stays buildable. New projects never
    // reach this branch: `workspace::canonical_name` settles the case before
    // the directory exists. Identical output for a lower-case name, which is
    // every name the differential fixtures carry.
    let image = format!("stackvo-{}", name.to_ascii_lowercase());

    let mut out = String::new();
    out.push_str(&format!(
        "  {name}:\n    profiles: [\"projects\", \"project-{name}\"]  # --projects for all, --profile project-{{name}} for this project only\n    build:\n      context: {context}/{name}\n      dockerfile: Dockerfile\n    image: {image}:{tag}\n    container_name: \"stackvo-{name}\"\n    restart: unless-stopped\n{pad}\n"
    ));

    match project.runtime_server {
        // Node has no source mount: the image is built from the source, and a
        // bind mount over /app would shadow the built output.
        None => {
            let port = project.node_port.unwrap_or(3000);
            out.push_str(&format!(
                "    environment:\n      HOST: 0.0.0.0\n      PORT: {port}\n\n"
            ));
            out.push_str("    networks:\n      - stackvo-net\n\n");
            out.push_str(&traefik_labels(name, project.domain, project.aliases, port));
        }
        Some(server) => {
            // Apache logs to /var/log/apache2; the rest take the whole /var/log.
            let log_target = if server == Server::Apache {
                "/var/log/apache2"
            } else {
                "/var/log"
            };

            out.push_str(&format!(
                "    volumes:\n      - {projects_root}/{name}:/var/www/html\n      - {host_root}/logs/projects/{name}:{log_target}\n{pad}\n"
            ));
            out.push_str(&format!("    networks:\n      - stackvo-net\n{pad}\n"));

            // Both Octane drivers are their own HTTP server on 8000; the rest
            // sit behind a web server on 80.
            let port = if matches!(server, Server::Swoole | Server::RoadRunner) {
                8000
            } else {
                80
            };
            out.push_str(&traefik_labels(name, project.domain, project.aliases, port));
        }
    }

    out
}

/// One declared container, as its own compose service.
///
/// Beside the project rather than inside it, and sharing the project's
/// **profile** — which is the whole of "it lives and dies with the project".
/// `--profile project-shop` brings both up; stopping shop stops both.
///
/// Everything a repository could have used to reach past its own project is
/// absent by construction rather than by filtering: there is no `ports:` key
/// written here at all, and the only mounts are Docker volumes whose names this
/// function derives. `sidecar::parse` refuses the declarations that would have
/// wanted them, so this renders what is left and needs no second opinion.
fn render_sidecar(project: &str, id: &str, sidecar: &crate::sidecar::Sidecar) -> String {
    use std::fmt::Write as _;

    let container = crate::sidecar::container_name(project, id);
    let mut out = String::new();

    // The service key is the container name, not the bare id: compose keys are
    // file-wide, and two projects each declaring `search` would otherwise be
    // one key written twice — the second silently replacing the first.
    let _ = write!(
        out,
        "  {container}:\n    profiles: [\"projects\", \"project-{project}\"]\n    image: {}\n    container_name: \"{container}\"\n    restart: unless-stopped\n",
        sidecar.image
    );

    if !sidecar.command.is_empty() {
        let argv: Vec<String> = sidecar
            .command
            .iter()
            .map(|a| format!("\"{}\"", a.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect();
        let _ = writeln!(out, "    command: [{}]", argv.join(", "));
    }

    if !sidecar.env.is_empty() {
        out.push_str("    environment:\n");
        for (key, value) in &sidecar.env {
            // Quoted always. An unquoted `yes`, `no` or `8108` is a boolean or
            // a number to YAML, and an environment variable that arrives as
            // `true` where the file said `yes` is a bug nobody looks for here.
            let _ = writeln!(
                out,
                "      {key}: \"{}\"",
                value.replace('\\', "\\\\").replace('"', "\\\"")
            );
        }
    }

    if !sidecar.volumes.is_empty() {
        out.push_str("    volumes:\n");
        for volume in &sidecar.volumes {
            let _ = writeln!(
                out,
                "      - {}:{}",
                crate::sidecar::volume_name(project, id, &volume.name),
                volume.path
            );
        }
    }

    out.push_str("    networks:\n      - stackvo-net\n");
    out
}

/// One component of this repository, as its own compose service.
///
/// The sidecar's shape with the two differences that make it a component:
/// it is **built** from a subdirectory of the project rather than pulled, and
/// it gets a **Traefik router** when it names a domain.
///
/// The build context is the chosen projects root plus the component's path,
/// absolute for the reason the node project's context is: there is no relative
/// path from `generated/` to a directory the user may keep on another volume.
/// Everything a repository could use to reach past its own project is absent by
/// construction — there is no `ports:` key written here at all, and
/// `component::parse` refuses the declarations that would have wanted one.
fn render_component(
    project: &str,
    id: &str,
    component: &crate::component::Component,
    projects_root: &str,
) -> String {
    use std::fmt::Write as _;

    let container = crate::component::container_name(project, id);
    let mut out = String::new();

    // The service key is the container name for the reason `render_sidecar`
    // gives: compose keys are file-wide, so two projects each declaring `api`
    // would be one key written twice.
    let _ = write!(
        out,
        "  {container}:\n    profiles: [\"projects\", \"project-{project}\"]\n    build:\n      context: {}\n      dockerfile: Dockerfile\n    image: stackvo-{}-{id}:latest\n    container_name: \"{container}\"\n    restart: unless-stopped\n",
        component.context(&format!("{projects_root}/{project}")),
        project.to_ascii_lowercase(),
    );

    // The same pair a node or lang project gets, and for the same reason: a
    // server bound to 127.0.0.1 inside a container is reachable from nothing.
    let _ = write!(
        out,
        "    environment:\n      HOST: 0.0.0.0\n      PORT: {}\n",
        component.port
    );

    out.push_str("    networks:\n      - stackvo-net\n");

    // Only when it named one. A worker with no domain is reachable from the
    // project's other containers and from nothing outside, which is what a
    // queue consumer wants — and inventing a URL for it would be putting a
    // hostname in the certificate that nothing ever asks for.
    if let Some(domain) = &component.domain {
        let router = crate::component::router_name(project, id);
        let _ = write!(
            out,
            "    labels:\n\
             \x20     - \"traefik.enable=true\"\n\
             \x20     - \"traefik.http.routers.{router}.rule=Host(`{domain}`)\"\n\
             \x20     - \"traefik.http.routers.{router}.entrypoints=websecure\"\n\
             \x20     - \"traefik.http.routers.{router}.tls=true\"\n\
             \x20     - \"traefik.http.services.{router}.loadbalancer.server.port={}\"\n",
            component.port
        );
    }

    out
}

/// Every Docker volume the declared containers need, in the order they appear.
///
/// Compose requires a named volume to be declared at the top level as well as
/// mounted, so a file that only mounted them would fail to start with a message
/// about a volume rather than about the project that asked for it.
fn sidecar_volumes(projects: &[&ComposeProject]) -> Vec<String> {
    let mut out = Vec::new();
    for project in projects {
        for (id, sidecar) in project.sidecars.iter() {
            for volume in &sidecar.volumes {
                out.push(crate::sidecar::volume_name(project.name, id, &volume.name));
            }
        }
    }
    out
}

/// Render the whole `docker-compose.projects.yml`.
///
/// Services are emitted in name order, which is what the Bash generator's
/// directory iteration produces.
///
/// Two roots, because they are two different people's directories: `host_root`
/// is the app's own, which holds the log trees it mounts, and `projects_root`
/// is wherever the user keeps their code. They were the same path until the
/// project tree became something you choose.
pub fn render_compose_projects(
    projects: &[ComposeProject],
    host_root: &str,
    projects_root: &str,
) -> String {
    // Bind mounts carry host paths into Docker, which on Windows means
    // `C:\Users\me` has to become `/c/Users/me`. Identity everywhere else.
    let host_root = crate::paths::to_docker_mount(host_root);
    let host_root = host_root.as_str();
    let projects_root = crate::paths::to_docker_mount(projects_root);
    let projects_root = projects_root.trim_end_matches('/');

    // Same null-versus-empty-mapping trap as the dynamic file, and this one is
    // reachable on a fresh install rather than only after somebody switches
    // everything off: a workspace with no projects yet rendered `services:`
    // with nothing under it, so the first press of "start everything" answered
    // "services must be a mapping".
    let mut out = String::from(if projects.is_empty() {
        "name: stackvo\n\nservices: {}\n"
    } else {
        "name: stackvo\n\nservices:\n"
    });

    let mut sorted: Vec<&ComposeProject> = projects.iter().collect();
    sorted.sort_by_key(|p| p.name);

    for project in &sorted {
        out.push('\n');
        out.push_str(&render_compose_service(project, host_root, projects_root));
        for (id, sidecar) in project.sidecars.iter() {
            out.push('\n');
            out.push_str(&render_sidecar(project.name, id, sidecar));
        }
        // After the sidecars, so a repository's own parts read together and a
        // workspace with neither is unchanged.
        for (id, component) in project.components.iter() {
            out.push('\n');
            out.push_str(&render_component(
                project.name,
                id,
                component,
                projects_root,
            ));
        }
    }

    out.push_str("\n\nnetworks:\n  stackvo-net:\n    external: true\n");

    // Only when something asked for one. An empty `volumes:` key is the same
    // null-versus-empty-mapping trap the `services:` key above already has a
    // comment about, and this file reaches it on every workspace that declares
    // no sidecar — which is every workspace today.
    let volumes = sidecar_volumes(&sorted);
    if !volumes.is_empty() {
        out.push_str("\nvolumes:\n");
        for name in volumes {
            out.push_str(&format!("  {name}:\n"));
        }
    }

    out
}

/// Build the compose input list from manifests.
pub fn compose_projects_from<'a>(
    manifests: &'a [(String, Manifest)],
    default_server: &'a str,
) -> Vec<ComposeProject<'a>> {
    manifests
        .iter()
        .filter_map(|(name, m)| {
            let domain = m.domain.as_deref()?;
            let aliases = m.aliases.as_slice();
            Some(if m.runtime == "node" {
                ComposeProject {
                    name,
                    domain,
                    aliases,
                    runtime_server: None,
                    node_port: m.node.as_ref().map(|n| n.port),
                    php_version: None,
                    sidecars: &m.sidecars,
                    components: &m.components,
                }
            } else if crate::manifest::LANG_RUNTIMES.contains(&m.runtime.as_str()) {
                // Structurally a node project as compose sees it: snapshot
                // container, HOST/PORT environment, Traefik to the app port.
                ComposeProject {
                    name,
                    domain,
                    aliases,
                    runtime_server: None,
                    node_port: m.lang.as_ref().map(|l| l.port),
                    php_version: None,
                    sidecars: &m.sidecars,
                    components: &m.components,
                }
            } else {
                ComposeProject {
                    name,
                    domain,
                    aliases,
                    runtime_server: Server::parse(m.server_or(default_server)),
                    node_port: None,
                    php_version: m.php.as_ref().map(|p| p.version.as_str()),
                    sidecars: &m.sidecars,
                    components: &m.components,
                }
            })
        })
        .collect()
}

// ================================================================ traefik

/// The five services that get a file-provider route, in the order they are
/// rendered. Each is routed to its `ui_port` in [`crate::config::SERVICE_PORTS`].
///
/// Everything else reaches Traefik through container labels in its own compose
/// template. These five do not, because their containers are declared without
/// labels — so if a service ever stops appearing at its domain, this list is
/// the first place to look.
const TRAEFIK_ROUTED: [&str; 5] = [
    "rabbitmq",
    // Both catchers, same UI port by Mailpit's own design — safe to list
    // together because a route is only rendered for an *enabled* service.
    // Mailpit is the default; MailHog stays for stacks that already run it.
    "mailhog", "mailpit", "kibana", "grafana",
];

/// The UI port Traefik forwards a routed service to.
fn traefik_port(service: &str) -> u16 {
    crate::config::service_ports(service)
        .and_then(|s| s.ui_port)
        .expect("every TRAEFIK_ROUTED service has a ui_port in config::SERVICE_PORTS")
}

/// Inputs for the Traefik files, read from `.env`.
pub struct TraefikOptions<'a> {
    pub tld_suffix: &'a str,
    pub network: &'a str,
    pub ssl_enabled: bool,
    pub redirect_to_https: bool,
    /// service id -> (enabled, subdomain override)
    pub services: Vec<(&'a str, bool, Option<&'a str>)>,
    /// Names the user pointed at something this app did not start.
    ///
    /// Already checked and normalised by [`crate::routes`], so the renderer
    /// does no validation of its own — a second opinion about what a target
    /// means is how the screen and the proxy come to disagree.
    pub routes: Vec<crate::routes::Checked>,
}

impl TraefikOptions<'_> {
    fn subdomain(&self, service: &str) -> String {
        self.services
            .iter()
            .find(|(id, _, _)| *id == service)
            .and_then(|(_, _, url)| *url)
            .unwrap_or(service)
            .to_string()
    }

    fn enabled(&self, service: &str) -> bool {
        self.services
            .iter()
            .any(|(id, on, _)| *id == service && *on)
    }
}

/// `generated/traefik/traefik.yml` — the static configuration.
pub fn render_traefik_config(opts: &TraefikOptions) -> String {
    let mut out = format!(
        "api:\n  dashboard: true\n  insecure: false\n\nproviders:\n  docker:\n    endpoint: \"unix:///var/run/docker.sock\"\n    exposedByDefault: false\n    network: {}\n  file:\n    directory: \"/etc/traefik/dynamic\"\n    watch: true\n\nentryPoints:\n  web:\n    address: \":80\"\n",
        opts.network
    );

    if opts.ssl_enabled {
        if opts.redirect_to_https {
            out.push_str(
                "    http:\n      redirections:\n        entryPoint:\n          to: websecure\n          scheme: https\n",
            );
        }
        out.push_str("  websecure:\n    address: \":443\"\n");
    }

    out
}

/// `generated/traefik/dynamic/routes.yml` — routers, services and TLS.
pub fn render_traefik_routes(opts: &TraefikOptions) -> String {
    let tld = opts.tld_suffix;

    let mut out = format!(
        "http:\n  routers:\n    traefik:\n      rule: \"Host(`traefik.{tld}`)\"\n      entryPoints:\n        - websecure\n      service: api@internal\n      tls: {{}}\n"
    );

    // The bare suffix. Everything was already in place for it — the wildcard
    // certificate carries `<suffix>` as its own SAN, the hosts entry is one of
    // the two the app blocks on — except a router, so `https://stackvo.loc/`
    // reached Traefik and got a 404. Nothing on the machine said why.
    //
    // Pointed at the dashboard because that is what exists to point at: the
    // containerised web UI that used to live here was retired in Sprint 19 and
    // the stack serves no static content of its own. Two names for one page is
    // a smaller surprise than a name that resolves, presents a valid
    // certificate and then says not found.
    out.push_str(&format!(
        "    root:\n      rule: \"Host(`{tld}`)\"\n      entryPoints:\n        - websecure\n      service: api@internal\n      tls: {{}}\n"
    ));

    for service in TRAEFIK_ROUTED {
        if !opts.enabled(service) {
            continue;
        }
        let host = opts.subdomain(service);
        out.push_str(&format!(
            "    {service}:\n      rule: \"Host(`{host}.{tld}`)\"\n      entryPoints:\n        - websecure\n      service: {service}\n      tls: {{}}\n"
        ));
    }

    // The user's routes join the same two maps, between the generated routers
    // and the generated services. Emitted here rather than appended at the end
    // because `routes.yml` has exactly one `routers:` and one `services:` map,
    // and a second of either is valid YAML in which the second silently wins.
    let (user_routers, user_services) = crate::routes::render(&opts.routes);
    out.push_str(&user_routers);

    out.push_str("\n  services:\n");
    for service in TRAEFIK_ROUTED {
        if !opts.enabled(service) {
            continue;
        }
        let port = traefik_port(service);
        out.push_str(&format!(
            "    {service}:\n      loadBalancer:\n        servers:\n          - url: \"http://stackvo-{service}:{port}\"\n"
        ));
    }

    out.push_str(&user_services);

    if opts.ssl_enabled {
        out.push_str(
            "\n# TLS Configuration - Force use of core/certs certificates\ntls:\n  stores:\n    default:\n      defaultCertificate:\n        certFile: /certs/stackvo-wildcard.crt\n        keyFile: /certs/stackvo-wildcard.key\n  certificates:\n    - certFile: /certs/stackvo-wildcard.crt\n      keyFile: /certs/stackvo-wildcard.key\n  options:\n    default:\n      minVersion: VersionTLS12\n      sniStrict: false\n",
        );
    }

    out
}

/// Every router points at the `websecure` entry point unconditionally, but
/// `websecure` only exists when SSL is on — so with `SSL_ENABLE=false` the
/// generated pair is internally inconsistent and nothing is reachable.
///
/// Returned as a diagnostic rather than fixed: changing it would alter what the
/// Bash generator produces, and the differential tests exist to prove this port
/// does not do that. See CONFLICTS.md C-20.
pub fn traefik_routing_warning(opts: &TraefikOptions) -> Option<String> {
    (!opts.ssl_enabled).then(|| {
        "SSL_ENABLE is false, so no `websecure` entry point is generated — but every router still \
         targets it. No service domain will resolve until SSL is enabled."
            .to_string()
    })
}

// ------------------------------------------------- the whole generated tree

// The composition layer: which files a workspace produces, whether the ones on
// disk still match, and writing them. Everything above renders ONE file; this
// renders the set.
//
// It lived in `commands.rs` until it was read against `ARCHITECTURE.md`'s band
// rule, and it never belonged there — not one function here takes an
// `AppHandle` or a `State`, and `verify_generator`'s own doc comment said so
// out loud: "free of Tauri `State` so the `diagnose` example runs exactly the
// same comparison the app does". The cost was not tidiness. `mcp.rs`, `cli.rs`
// and `examples/diagnose.rs` all had to reach UP into the command layer to get
// at it, which is the dependency arrow the band diagram draws pointing the
// other way.

/// One generated file, rendered in memory and not yet on disk.
pub struct GenFile {
    /// Human-facing label — `parser.ajans/Dockerfile`, `configs/mysql.cnf`.
    pub label: String,
    /// Absolute target path.
    pub path: std::path::PathBuf,
    /// `projects` or `services` — which generate scope owns it, mirroring the
    /// Bash orchestrator's two subcommands.
    pub scope: &'static str,
    pub content: String,
}

/// Render everything the generator owns, in memory.
///
/// The single source both `verify_generator` (compare against disk) and
/// `write_generated` (write to disk) consume — one enumeration, so the set
/// that is verified and the set that is written cannot drift apart.
///
/// Project render failures come back as `(label, error)` pairs rather than
/// failing the whole call: one broken manifest must neither hide the other
/// projects nor abort a stack-wide regenerate, which is also what the Bash
/// generator did.
/// What a render produced: the files, and the manifests that were skipped
/// paired with the reason. The second half is not an error channel — a broken
/// manifest is reported alongside the projects that rendered fine.
pub type Rendered = (Vec<GenFile>, Vec<(String, String)>);

/// The services half, rendered from `.env` and the compiled-in templates.
///
/// Lifted out of `render_generated` unchanged when the instance table became a
/// second source. Kept whole rather than merged with the new path: they share
/// an output and nothing else, and a single function with a branch through the
/// middle of it would be a function nobody could read either half of.
/// Where the services half of a render comes from — and there is only one.
///
/// The package system is what closed the second one. This used to be a switch: no
/// `instances.json` meant render from `.env` and the templates compiled into the
/// binary, an `instances.json` meant render from the table and the package tree.
/// Both branches existed so that every workspace in existence could keep working
/// while the second one was built.
///
/// The first branch is gone. What made keeping it untenable was not
/// the code — it was that the two branches knew about **different catalogues**:
/// `.env` knew the twenty-five services that had a template inside the binary,
/// the table knows whatever the package tree holds. Adding Solr and ClickHouse
/// as packages made that concrete rather than theoretical — a project declaring
/// `services: ["solr"]` got a correct declaration met with a wrong warning, and
/// the warning could not be fixed without putting a templateless entry into the
/// `.env` catalogue, where it would have offered a switch that renders nothing.
///
/// A workspace that owes a migration is met by `MigrationGate` before it ever
/// reaches a render, and reaching here still owing one is a bug in the gate —
/// so it says so with a name. What it does *not* do is read a missing table as
/// that bug: a workspace that has installed nothing has no table either, and
/// there the empty stack is the correct answer rather than a symptom.
pub fn service_source(root: &std::path::Path) -> crate::error::Result<crate::instances::Table> {
    // The question is "has this workspace a migration owed", not "is there a
    // file" — and it is asked through the predicate the gate is driven by, so
    // the two cannot answer differently. They did: a first launch has no table
    // and nothing in `.env` to migrate, so `MigrationGate` waved it through and
    // this refused it, and the bootstrap's very first step failed with a
    // sentence about a `.env` the workspace had never had.
    if crate::handover::pending(root) {
        // `Conflict` rather than a new code: the workspace's state and this
        // version's renderer disagree, which is what that code already means,
        // and a new variant is a contract change for a message.
        return Err(Error::new(
            Code::Conflict,
            "this workspace still keeps its services in .env, and this version renders them \
             from instances.json",
        )
        .with_hint(crate::hints::MIGRATE_THE_WORKSPACE));
    }
    // Absent is empty (`Table::load`), and empty is a stack of the proxy and
    // the certificate authority with nothing behind them — which is what a
    // workspace that has installed no service from the Market yet *is*.
    crate::instances::Table::load(root)
}

pub fn render_generated(root: &std::path::Path) -> crate::error::Result<Rendered> {
    let env = Env::load(root)?;
    refuse_unresolved_secrets(&env)?;

    let mut files: Vec<GenFile> = Vec::new();
    let mut errors: Vec<(String, String)> = Vec::new();

    // ---- per-project files ----
    let manifests = render_project_files(root, &env, &mut files, &mut errors);

    // ---- the projects compose file ----
    files.push(projects_compose_file(
        root,
        &manifests,
        &env.default_server(),
    )?);

    // ---- the base compose (stackvo.yml) ----
    let vars = crate::template::variables(&env, root);
    files.extend(base_compose_file(root, &vars));

    // ---- services: configs and the dynamic compose ----
    render_service_files(root, &vars, &mut files)?;

    // ---- traefik ----
    files.extend(traefik_files(root, &env));

    // ---- the registry mirror ----
    apply_registry_mirror(&mut files);

    Ok((files, errors))
}

/// Before anything is rendered, because the failure is silent otherwise.
///
/// A key whose keystore entry did not answer is *absent* from the map, so
/// `{{ SERVICE_MYSQL_ROOT_PASSWORD | default('root') }}` renders `root` and
/// a database comes up on a password the user last set years ago and does
/// not know is in force. Every other consumer of `Env` can live with a
/// missing key; this one writes it into a file that starts a container.
fn refuse_unresolved_secrets(env: &Env) -> crate::error::Result<()> {
    let unresolved = env.unresolved_secrets();
    if !unresolved.is_empty() {
        return Err(Error::new(
            Code::PermissionDenied,
            format!(
                "the keystore did not produce a value for {}",
                unresolved.join(", ")
            ),
        )
        .with_hint(crate::hints::UNLOCK_THE_KEYSTORE)
        .with_details(serde_json::json!({ "keys": unresolved })));
    }
    Ok(())
}

/// What every project render in one run shares, read from `.env` once.
struct ProjectRender<'a> {
    root: &'a std::path::Path,
    opts: ToolchainOptions,
    limits: ServerSettings,
    extras: ServerExtras,
    /// The workspace's answer for a project that did not choose a server. It
    /// was `"nginx"` in five places here, so `SUPPORTED_SERVERS_DEFAULT=caddy`
    /// moved the wizard and nothing else — see `config::DEFAULT_SERVER`.
    default_server: String,
}

impl<'a> ProjectRender<'a> {
    fn new(root: &'a std::path::Path, env: &Env) -> Self {
        Self {
            root,
            opts: ToolchainOptions {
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
            },
            limits: ServerSettings::from_env(env),
            extras: ServerExtras::load(root, env),
            default_server: env.default_server(),
        }
    }
}

/// Every project's own files, and the manifests they were rendered from.
fn render_project_files(
    root: &std::path::Path,
    env: &Env,
    files: &mut Vec<GenFile>,
    errors: &mut Vec<(String, String)>,
) -> Vec<(String, crate::manifest::Manifest)> {
    let ctx = ProjectRender::new(root, env);

    // Once, not per project: every project that shares on the LAN shares on the
    // same address, and asking the routing table in a loop would be asking the
    // same question once per manifest.
    let lan_address = crate::lan::address();

    let mut manifests: Vec<(String, crate::manifest::Manifest)> = Vec::new();
    if let Some(entries) =
        crate::workspace::projects_root(root).and_then(|p| std::fs::read_dir(p).ok())
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') || !path.join("stackvo.json").is_file() {
                continue;
            }
            let Ok(mut m) = crate::manifest::read(&path.join("stackvo.json"), name) else {
                continue;
            };
            add_lan_alias(&mut m, name, lan_address);

            render_project_dockerfile(&ctx, &path, name, &m, files, errors);
            render_component_files(&path, name, &m, files, errors);
            render_server_files(&ctx, name, &m, files);
            manifests.push((name.to_string(), m));
        }
    }
    manifests
}

/// LAN sharing is an extra hostname and nothing more, so it joins the list the
/// manifest already has rather than growing a second path through the
/// renderer. Added here rather than in `manifest::read`, because `read`
/// answers what is on disk and this name is not: it is computed from the
/// address this machine has right now, and a manifest that reported it would
/// be reporting something that expires with a DHCP lease.
fn add_lan_alias(
    m: &mut crate::manifest::Manifest,
    name: &str,
    lan_address: Option<std::net::Ipv4Addr>,
) {
    if m.lan_share {
        if let Some(ip) = lan_address {
            m.aliases.push(crate::lan::domain_for(name, ip));
        }
    }
}

/// The project's Dockerfile and, beside it where the runtime needs one, its
/// `.dockerignore`.
fn render_project_dockerfile(
    ctx: &ProjectRender<'_>,
    path: &std::path::Path,
    name: &str,
    m: &crate::manifest::Manifest,
    files: &mut Vec<GenFile>,
    errors: &mut Vec<(String, String)>,
) {
    // Node writes into the project source dir, PHP into generated/ (C-19).
    // C-19, generalised: every snapshot runtime builds from the
    // project source dir, so that is where its Dockerfile lives.
    let dockerfile_path = if m.runtime != "php" {
        path.join("Dockerfile")
    } else {
        ctx.root
            .join("generated/projects")
            .join(name)
            .join("Dockerfile")
    };

    match render_from_manifest(m, &ctx.opts, false, &ctx.default_server) {
        Ok(content) => files.push(GenFile {
            label: format!("{name}/Dockerfile"),
            path: dockerfile_path,
            scope: "projects",
            content,
        }),
        Err(e) => errors.push((format!("{name}/Dockerfile"), e.message)),
    }

    // A node build context must never swallow host node_modules, so
    // this is rewritten beside the Dockerfile on every run.
    let dockerignore = match m.runtime.as_str() {
        "node" => Some(NODE_DOCKERIGNORE),
        other => lang_dockerignore(other),
    };
    if let Some(content) = dockerignore {
        files.push(GenFile {
            label: format!("{name}/.dockerignore"),
            path: path.join(".dockerignore"),
            scope: "projects",
            content: content.to_string(),
        });
    }
}

/// The repository's other runtimes.
///
/// One Dockerfile and one `.dockerignore` per component, written into the
/// component's own directory — which is where its build context is, the same
/// rule C-19 settled for a snapshot runtime. Nothing here runs for a project
/// with no components, which is every project that existed before the field.
fn render_component_files(
    path: &std::path::Path,
    name: &str,
    m: &crate::manifest::Manifest,
    files: &mut Vec<GenFile>,
    errors: &mut Vec<(String, String)>,
) {
    for (id, component) in m.components.iter() {
        let dir = path.join(&component.path);
        let rendered = if component.runtime == "node" {
            Ok(render_node_dockerfile(
                &format!("{name}/{id}"),
                &component.as_node(),
            ))
        } else {
            render_lang_dockerfile(
                &component.runtime,
                &format!("{name}/{id}"),
                &component.as_lang(),
            )
        };

        match rendered {
            Ok(content) => files.push(GenFile {
                label: format!("{name}/{}/Dockerfile", component.path),
                path: dir.join("Dockerfile"),
                scope: "projects",
                content,
            }),
            Err(e) => errors.push((format!("{name}/{id}/Dockerfile"), e.message)),
        }

        let ignore = match component.runtime.as_str() {
            "node" => Some(NODE_DOCKERIGNORE),
            other => lang_dockerignore(other),
        };
        if let Some(content) = ignore {
            files.push(GenFile {
                label: format!("{name}/{}/.dockerignore", component.path),
                path: dir.join(".dockerignore"),
                scope: "projects",
                content: content.to_string(),
            });
        }
    }
}

/// nginx.conf / supervisord.conf / Caddyfile per server; apache, swoole and
/// node correctly contribute nothing here.
///
/// The workspace's own directives, plus this project's directory-listing
/// switch appended to them. Appended rather than merged: the workspace file is
/// the user's and comes first, and a switch that silently overrode a directive
/// somebody wrote by hand would be a setting arguing with a file.
fn render_server_files(
    ctx: &ProjectRender<'_>,
    name: &str,
    m: &crate::manifest::Manifest,
    files: &mut Vec<GenFile>,
) {
    let server = m.server_or(&ctx.default_server);
    let extras = match crate::site::listing_directives(server) {
        Some(directives) if crate::site::read(ctx.root, name).directory_listing => {
            ctx.extras.with_appended(server, directives)
        }
        _ => ctx.extras.clone(),
    };

    for (file, content) in
        render_project_config_files_with(m, &ctx.limits, &extras, &ctx.default_server)
    {
        files.push(GenFile {
            label: format!("{name}/{file}"),
            path: ctx.root.join("generated/projects").join(name).join(file),
            scope: "projects",
            content,
        });
    }
}

/// `docker-compose.projects.yml`.
fn projects_compose_file(
    root: &std::path::Path,
    manifests: &[(String, crate::manifest::Manifest)],
    default_server: &str,
) -> crate::error::Result<GenFile> {
    let projects = compose_projects_from(manifests, default_server);
    Ok(GenFile {
        label: "docker-compose.projects.yml".into(),
        path: root.join("generated/docker-compose.projects.yml"),
        scope: "projects",
        content: render_compose_projects(
            &projects,
            &root.display().to_string(),
            &crate::workspace::require_projects_root(root)?
                .display()
                .to_string(),
        ),
    })
}

/// The base compose, `stackvo.yml`.
///
/// Traefik and the network — `generate_base_compose` renders
/// `core/compose/base.yml` through the same substitution engine the service
/// templates use. This was the one file the Sprint 15 "verify covers
/// everything" claim missed; enumerated here, the claim is true.
fn base_compose_file(
    root: &std::path::Path,
    vars: &std::collections::BTreeMap<String, String>,
) -> Option<GenFile> {
    let text = crate::skeleton::read_template(root, "core/compose/base.yml")?;
    Some(GenFile {
        label: "stackvo.yml".into(),
        path: root.join("generated/stackvo.yml"),
        scope: "services",
        content: crate::template::render(&text, vars),
    })
}

/// The services' config files and `docker-compose.dynamic.yml`.
///
/// One source. See `service_source` for what happened to the other.
fn render_service_files(
    root: &std::path::Path,
    vars: &std::collections::BTreeMap<String, String>,
    files: &mut Vec<GenFile>,
) -> crate::error::Result<()> {
    let table = service_source(root)?;
    let tree = crate::market::catalogue(root)?;
    let network =
        crate::config::docker_network_of(vars.get("DOCKER_DEFAULT_NETWORK").map(String::as_str));
    let tld = crate::config::tld_suffix_of(vars.get("DEFAULT_TLD_SUFFIX").map(String::as_str));

    // The keystore, read through the same helper `.env` values go
    // through — one answer to "what is this secret", not two.
    let secrets = |reference: &str| {
        crate::secrets::entry_of(reference)
            .and_then(|entry| crate::secrets::read(entry).ok().flatten())
    };

    let rendered = crate::render::dynamic_compose(root, &table, &tree, &network, &tld, &secrets)?;

    for config in rendered.configs {
        files.push(GenFile {
            label: format!(
                "configs/{}",
                crate::paths::to_label(
                    &config
                        .path
                        .strip_prefix(root.join("generated/configs"))
                        .unwrap_or(&config.path)
                        .display()
                        .to_string()
                )
            ),
            path: config.path,
            scope: "services",
            content: config.contents,
        });
    }
    files.push(GenFile {
        label: "docker-compose.dynamic.yml".into(),
        path: root.join("generated/docker-compose.dynamic.yml"),
        scope: "services",
        content: rendered.compose,
    });
    Ok(())
}

/// `traefik.yml` and the file-provider routes.
fn traefik_files(root: &std::path::Path, env: &Env) -> [GenFile; 2] {
    let catalog = env_schema().service_catalog();
    let services: Vec<(&str, bool, Option<&str>)> = catalog
        .iter()
        .map(|(id, _)| (id.as_str(), env.service_enabled(id), env.service_url(id)))
        .collect();

    // A route that no longer normalises — a target edited by hand into
    // something invalid — is dropped from the render rather than failing it.
    // The whole stack refusing to regenerate because of one optional route is a
    // worse outcome than that route being absent, and `routes_list` is where
    // somebody sees why.
    let suffix = env.tld_suffix();
    let network = env.docker_network();
    let user_routes: Vec<crate::routes::Checked> = crate::routes::read(root)
        .iter()
        .filter_map(|route| route.normalise(&suffix).ok())
        .collect();

    let traefik = TraefikOptions {
        tld_suffix: &suffix,
        network: &network,
        ssl_enabled: env.bool("SSL_ENABLE"),
        redirect_to_https: env.bool("REDIRECT_TO_HTTPS"),
        services,
        routes: user_routes,
    };

    [
        GenFile {
            label: "traefik/traefik.yml".into(),
            path: root.join("generated/traefik/traefik.yml"),
            scope: "services",
            content: render_traefik_config(&traefik),
        },
        GenFile {
            label: "traefik/dynamic/routes.yml".into(),
            path: root.join("generated/traefik/dynamic/routes.yml"),
            scope: "services",
            content: render_traefik_routes(&traefik),
        },
    ]
}

/// The registry mirror.
///
/// Last, and over the rendered text rather than inside each renderer. Every
/// image reference in the workspace passes through this function on its way
/// to disk, so one pass here covers the project Dockerfiles, both compose
/// files and every service template at once — and a renderer added next
/// year is covered without anybody remembering to do it.
///
/// `crate::policy` carries the three references this deliberately leaves
/// alone, each of which would otherwise break a build.
fn apply_registry_mirror(files: &mut [GenFile]) {
    if let Some(prefix) = crate::policy::current().registry_prefix() {
        for file in files {
            if crate::policy::rewrites(&file.label) {
                file.content = crate::policy::rewrite(&file.content, prefix);
            }
        }
    }
}

/// The routing warning, computed the same way the render does — kept separate
/// so both the verify report and the write report can carry it.
fn generator_warnings(root: &std::path::Path) -> Vec<String> {
    let Ok(env) = Env::load(root) else {
        return Vec::new();
    };
    let catalog = env_schema().service_catalog();
    let services: Vec<(&str, bool, Option<&str>)> = catalog
        .iter()
        .map(|(id, _)| (id.as_str(), env.service_enabled(id), env.service_url(id)))
        .collect();
    let suffix = env.tld_suffix();
    let network = env.docker_network();
    let traefik = TraefikOptions {
        tld_suffix: &suffix,
        network: &network,
        ssl_enabled: env.bool("SSL_ENABLE"),
        redirect_to_https: env.bool("REDIRECT_TO_HTTPS"),
        services,
        // The warning this asks for is about entry points, not about routes.
        routes: Vec::new(),
    };
    traefik_routing_warning(&traefik)
        .map(|w| vec![w])
        .unwrap_or_default()
}

/// The command's logic, free of Tauri `State` so the `diagnose` example runs
/// exactly the same comparison the app does.
pub fn verify_generator(root: &std::path::Path) -> crate::error::Result<serde_json::Value> {
    let (rendered, errors) = render_generated(root)?;

    let mut files: Vec<serde_json::Value> = Vec::new();
    for f in &rendered {
        let theirs = std::fs::read_to_string(&f.path).ok();
        let (status, at) = match &theirs {
            None => ("missing", None),
            Some(t) if *t == f.content => ("match", None),
            Some(t) => (
                "differ",
                f.content
                    .lines()
                    .zip(t.lines())
                    .position(|(a, b)| a != b)
                    .map(|i| i as u64 + 1),
            ),
        };
        files.push(serde_json::json!({
            "file": f.label,
            "path": f.path.display().to_string(),
            "status": status,
            "firstDifferenceLine": at,
        }));
    }
    for (label, error) in &errors {
        files.push(serde_json::json!({
            "file": label,
            "status": "error",
            "error": error,
        }));
    }

    let matched = files.iter().filter(|f| f["status"] == "match").count();
    let differed = files.iter().filter(|f| f["status"] == "differ").count();

    Ok(serde_json::json!({
        "files": files,
        "matched": matched,
        "differed": differed,
        // Named for the question it answers now. It was `readyToTakeOver` —
        // the gate for a port replacing the generator it was compared against —
        // and kept that name for months after there was nothing left to take
        // over from.
        "inSync": differed == 0,
        // Surfaced here because the desktop app can say the routing is broken;
        // StackVo itself never does. See CONFLICTS.md C-20.
        "warnings": generator_warnings(root),
    }))
}

/// Does this generate scope include files of this kind?
///
/// The narrowing scopes are exactly `projects` and `services`; **anything
/// else means everything** — which is the Bash orchestrator's `case` falling
/// through to "generate all", and the semantics its callers still rely on:
/// `service_enable` passes `projects_and_services`, and the takeover
/// initially read that as "matches nothing", wrote zero files, and reported
/// success — an enabled service whose container could never come up, because
/// it was never written into the compose file being `up`'d.
fn scope_includes(scope: &str, file_scope: &str) -> bool {
    match scope {
        "projects" | "services" => scope == file_scope,
        _ => true,
    }
}

/// Write the generated files — the Rust generator as the generator, not the
/// understudy.
///
/// Writes are **in place** (truncate-and-write, exactly the shell's `>`),
/// never staged-and-renamed: Traefik's file provider was measured to ignore an
/// atomic rename outright — see the `cert_apply` note — and the generated
/// tree is precisely the directory it watches.
///
/// `on_file` is called once per file written, which is what the operation
/// console shows as progress.
/// Every managed project's directory and manifest, for the callers that walk
/// them. Broken ones are skipped: a project that cannot be read has nothing to
/// write a context for, and it is already reported by `list_projects`.
fn project_manifests(
    root: &std::path::Path,
) -> Vec<(String, std::path::PathBuf, manifest::Manifest)> {
    let Ok(projects_dir) = workspace::require_projects_root(root) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&projects_dir) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || !path.join("stackvo.json").is_file() {
            continue;
        }
        if let Ok(manifest) = manifest::read(&path.join("stackvo.json"), name) {
            out.push((name.to_string(), path, manifest));
        }
    }
    out
}

/// Remove the empty directory Docker leaves where a generated file belongs.
///
/// A container that bind-mounts a file whose source is missing gets a
/// directory made in its place — Docker's doing, not compose's. It happens
/// whenever the workspace has been deleted while an old `stackvo-*` container
/// with `restart: unless-stopped` is still around: the daemon restarts it, and
/// `generated/traefik/traefik.yml` comes back as a directory that the write
/// below fails on with "Is a directory".
///
/// Only an empty directory is removed. One with something in it was not left
/// by Docker, and the write is allowed to fail on it rather than lose it.
fn clear_bind_mount_placeholder(path: &std::path::Path) -> std::io::Result<()> {
    let is_dir = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    if !is_dir {
        return Ok(());
    }
    match std::fs::read_dir(path)?.next() {
        None => std::fs::remove_dir(path),
        Some(_) => Ok(()),
    }
}

pub fn write_generated(
    root: &std::path::Path,
    scope: &str,
    mut on_file: impl FnMut(&str),
) -> crate::error::Result<serde_json::Value> {
    let (rendered, errors) = render_generated(root)?;

    // Made before anything is written into them. The log trees matter beyond
    // the writes below: the generated compose mounts them, and compose does not
    // create host directories for bind mounts.
    for dir in [
        "generated/projects",
        "generated/configs",
        "generated/traefik/dynamic",
        "logs/projects",
        "logs/services",
    ] {
        std::fs::create_dir_all(root.join(dir))
            .map_err(|e| Error::io(format!("creating {dir}"), e))?;
    }

    let mut written: Vec<String> = Vec::new();
    for f in rendered {
        if !scope_includes(scope, f.scope) {
            continue;
        }
        if let Some(parent) = f.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;
        }
        clear_bind_mount_placeholder(&f.path)
            .map_err(|e| Error::io(format!("clearing {}", f.path.display()), e))?;
        crate::atomic::write(&f.path, &f.content)?;
        on_file(&f.label);
        written.push(f.label);
    }

    // The agent context, written into each project's own directory
    // rather than into `generated/`. It is not a file the stack reads — the
    // reader is an assistant working inside the container, which sees the
    // project tree and not this app's.
    //
    // Best-effort, per project. A directory that has been deleted, or one the
    // app cannot write to, must not stop the stack being regenerated: this is
    // a convenience for a reader that may not exist, and the compose files are
    // the thing somebody is waiting for.
    if scope_includes(scope, "projects") {
        for (name, dir, manifest) in project_manifests(root) {
            if let Ok(context) = crate::agentctx::build(root, &manifest) {
                if crate::agentctx::write(&dir, &context).is_ok() {
                    written.push(format!(
                        "{name}/{}/{}",
                        crate::agentctx::DIR,
                        crate::agentctx::FILE
                    ));
                }
            }
        }
    }

    Ok(serde_json::json!({
        "engine": "rust",
        "scope": scope,
        "written": written.len(),
        "files": written,
        "skipped": errors
            .iter()
            .map(|(label, error)| serde_json::json!({ "file": label, "error": error }))
            .collect::<Vec<_>>(),
        "warnings": generator_warnings(root),
    }))
}

#[cfg(test)]
mod tests {
    // The tests below came with the code above, out of `commands.rs`. A test
    // for a private function has to live in its module, and these two were
    // reaching for `scope_includes` and `service_source` from a band that no
    // longer holds either.

    /// The first launch, which used to have nowhere to go.
    ///
    /// A workspace that has just been created has no `instances.json` and no
    /// service in `.env` to migrate. `MigrationGate` reads the second half and
    /// lets it past; `service_source` read only the first and refused, so the
    /// bootstrap's opening step — "compose dosyaları yazılıyor" — failed with a
    /// sentence about a `.env` this workspace had never had, and there was no
    /// screen anywhere that could produce the table it was asking for.
    ///
    /// The catalogue is absent here on purpose: that is a machine that has
    /// fetched the registry and installed no package yet, which is every first
    /// launch and is the exact shape the two predicates disagreed on.
    #[test]
    fn a_workspace_with_nothing_to_migrate_renders_an_empty_stack() {
        let root = std::env::temp_dir().join(format!(
            "stackvo-fresh-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        assert!(
            !crate::handover::pending(&root),
            "a fresh workspace owes no migration"
        );

        let table = service_source(&root).expect("a fresh workspace can be rendered");
        assert!(table.instances.is_empty(), "{:?}", table.instances);

        // And the guard is still a guard: give the same workspace a table and
        // it is read rather than invented.
        crate::instances::Table::default().save(&root).unwrap();
        assert!(service_source(&root).is_ok());

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The directory Docker makes for a missing bind-mount source.
    ///
    /// Seen on a reinstall: the old Traefik container was restarted before the
    /// first generate, `generated/traefik/traefik.yml` came back as an empty
    /// directory, and the bootstrap stopped at its first step.
    #[test]
    fn an_empty_directory_in_place_of_a_generated_file_is_cleared() {
        let root = std::env::temp_dir().join(format!(
            "stackvo-placeholder-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);

        let empty = root.join("traefik.yml");
        std::fs::create_dir_all(&empty).unwrap();
        clear_bind_mount_placeholder(&empty).unwrap();
        assert!(!empty.exists(), "the empty directory is removed");
        std::fs::write(&empty, "entryPoints: {}\n").unwrap();

        // A file is left alone, and so is a directory with something in it.
        clear_bind_mount_placeholder(&empty).unwrap();
        assert!(empty.is_file());

        let full = root.join("dynamic");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("keep.yml"), "").unwrap();
        clear_bind_mount_placeholder(&full).unwrap();
        assert!(full.join("keep.yml").is_file());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_generate_scope_its_callers_pass_writes_something() {
        // `projects` and `services` narrow; everything else is "all" — the
        // Bash case-fallthrough its callers still rely on. The regression this
        // pins: `service_enable` passes `projects_and_services`, and an exact
        // match wrote zero files and reported success, so the just-enabled
        // service was missing from the very compose file being `up`'d.
        for scope in ["all", "projects_and_services", "anything-future"] {
            assert!(scope_includes(scope, "projects"), "{scope}");
            assert!(scope_includes(scope, "services"), "{scope}");
        }
        assert!(scope_includes("projects", "projects"));
        assert!(!scope_includes("projects", "services"));
        assert!(scope_includes("services", "services"));
        assert!(!scope_includes("services", "projects"));
    }

    use super::*;

    /// Every routed service has a UI port to route to — `traefik_port` would
    /// otherwise panic in the middle of a render.
    #[test]
    fn every_traefik_routed_service_has_a_catalogue_ui_port() {
        let ports: Vec<u16> = TRAEFIK_ROUTED.iter().map(|s| traefik_port(s)).collect();
        assert_eq!(ports, [15672, 8025, 8025, 5601, 3000]);
    }

    // ------------------------------------------------ extra hostnames

    /// A project with no aliases renders the rule it has always rendered.
    ///
    /// Not a nicety: `fixtures_differential.rs` compares the whole projects
    /// compose file against output frozen from the Bash generator, so a rule
    /// that merely *means* the same thing fails the build — correctly.
    #[test]
    fn a_project_without_aliases_produces_exactly_the_old_rule() {
        assert_eq!(traefik_rule("shop.loc", &[]), "Host(`shop.loc`)");
    }

    #[test]
    fn extra_hostnames_are_alternatives_in_one_rule() {
        assert_eq!(
            traefik_rule("shop.loc", &["api.shop.loc".into(), "cdn.shop.loc".into()]),
            "Host(`shop.loc`) || Host(`api.shop.loc`) || Host(`cdn.shop.loc`)"
        );
    }

    /// `Host()` matches literally, so `Host(`*.shop.loc`)` is a rule for a
    /// hostname whose first label is an asterisk — it would load without
    /// complaint and match nothing anybody could type.
    #[test]
    fn a_wildcard_becomes_a_regexp_rather_than_a_literal_host() {
        let rule = traefik_rule("shop.loc", &["*.shop.loc".into()]);
        assert_eq!(
            rule,
            "Host(`shop.loc`) || HostRegexp(`^[a-zA-Z0-9-]+[.]shop[.]loc$`)"
        );
        assert!(!rule.contains("Host(`*"));
    }

    /// The rule is written into a double-quoted YAML scalar, where `\.` is not
    /// a valid escape. The first version emitted one and `docker compose
    /// config` refused the whole file — every project down, because one of them
    /// declared a wildcard.
    #[test]
    fn no_backslash_reaches_the_label() {
        let rule = traefik_rule("shop.loc", &["*.a.shop.loc".into(), "api.shop.loc".into()]);
        assert!(!rule.contains('\\'), "{rule}");
        assert!(
            traefik_labels("shop", "shop.loc", &["*.shop.loc".into()], 80)
                .find('\\')
                .is_none()
        );
    }

    /// Two properties of that pattern, both of which are security rather than
    /// tidiness: unanchored, `.+\.shop\.loc` also matches
    /// `x.shop.loc.attacker.test`; with unescaped dots, `shop.loc` also matches
    /// `shopXloc`.
    ///
    /// Asserted on the pattern text and not by matching it here. Traefik
    /// compiles this with Go's regexp engine, and a second engine agreeing
    /// would be evidence about that engine — the rule is exercised against a
    /// real Traefik in the verification recorded with this change.
    #[test]
    fn the_wildcard_pattern_is_anchored_and_its_dots_are_escaped() {
        let rule = traefik_rule("shop.loc", &["*.shop.loc".into()]);
        let pattern = rule
            .split("HostRegexp(`")
            .nth(1)
            .unwrap()
            .trim_end_matches("`)");

        assert!(pattern.starts_with('^'), "{pattern}");
        assert!(pattern.ends_with('$'), "{pattern}");
        // Every dot in the host part is a character class: a bare one is a
        // wildcard of its own, and `shop.loc` would also match `shopXloc`.
        assert!(!pattern.contains("shop.loc"), "{pattern}");
        assert!(pattern.contains("shop[.]loc"), "{pattern}");
        // One label deep, and never zero: `[a-zA-Z0-9-]+` cannot span a dot,
        // which is what keeps `a.b.shop.loc` and the bare domain out.
        assert!(pattern.contains("[a-zA-Z0-9-]+"), "{pattern}");
    }

    fn exts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// An empty install plan and a bare toolchain, so a Dockerfile test reads
    /// the server's own block and nothing else.
    fn bare_plan() -> Plan {
        Plan {
            apt_packages: Vec::new(),
            configure: Vec::new(),
            docker_ext: Vec::new(),
            pecl: Vec::new(),
            pecl_requested: Vec::new(),
            skipped: Vec::new(),
        }
    }

    fn bare_opts() -> ToolchainOptions {
        ToolchainOptions {
            tools: Vec::new(),
            apt_packages: Vec::new(),
            composer_version: "latest".into(),
            nodejs_version: "20".into(),
        }
    }

    // ------------------------------------------------- RoadRunner

    /// Octane has exactly two drivers and this application shipped one.
    ///
    /// For a project that uses Octane that is not "a missing feature", it is a
    /// coin toss the project can lose: half of them chose the half that was not
    /// here. The shape is Swoole's — CLI image, own HTTP server on 8000, no FPM
    /// — and the difference is what makes it worth the second generator.
    #[test]
    fn roadrunner_is_the_other_octane_driver_and_shares_swooles_shape() {
        assert_eq!(Server::parse("roadrunner"), Some(Server::RoadRunner));
        assert_eq!(Server::parse("RoadRunner"), None, "ids are lower-case");

        let dockerfile = render_php_dockerfile(
            Server::RoadRunner,
            "shop",
            "8.4",
            "public",
            &bare_plan(),
            &bare_opts(),
        );

        // The CLI image, for the reason the header states: it *is* the server.
        assert!(dockerfile.contains("FROM php:8.4-cli"), "{dockerfile}");
        assert!(dockerfile.contains("# Server: RoadRunner"), "{dockerfile}");
        assert!(
            dockerfile.contains("RoadRunner IS the HTTP server"),
            "{dockerfile}"
        );
        assert!(dockerfile.contains("EXPOSE 8000"), "{dockerfile}");

        // No FPM and no web server package — the two things a CLI-image server
        // must not have, and the way this would go wrong by being copied from
        // the nginx branch.
        assert!(!dockerfile.contains("php-fpm.d/www.conf"), "{dockerfile}");
        assert!(!dockerfile.contains("supervisord"), "{dockerfile}");
    }

    /// The difference from Swoole, which is the whole reason both exist:
    /// Swoole is a PHP extension that has to be compiled in, RoadRunner is a Go
    /// binary that speaks to PHP over a pipe. Nothing about the PHP build
    /// changes for it.
    #[test]
    fn roadrunner_compiles_nothing_into_php() {
        let mut swoole_plan = bare_plan();
        apply_swoole_requirements(&mut swoole_plan, "8.4");
        assert!(
            swoole_plan.pecl.iter().any(|(e, _)| e == "swoole"),
            "the comparison is only meaningful if Swoole still needs its extension"
        );

        let dockerfile = render_php_dockerfile(
            Server::RoadRunner,
            "shop",
            "8.4",
            "public",
            &bare_plan(),
            &bare_opts(),
        );

        assert!(!dockerfile.contains("pecl install"), "{dockerfile}");
        assert!(dockerfile.contains("/usr/local/bin/rr"), "{dockerfile}");
        assert!(
            dockerfile.contains("download-latest.sh"),
            "the binary is resolved for the image's architecture rather than pinned to one"
        );
    }

    /// Octane when there is an `artisan`, PHP's own server when there is not.
    ///
    /// The fallback matters more than Swoole's: without Octane, RoadRunner
    /// needs a `.rr.yaml` and a PSR-7 worker this application cannot write for
    /// somebody, so a non-Laravel project would get a container that exits.
    /// Swoole can fall back to a twelve-line script because the extension *is*
    /// an HTTP server.
    #[test]
    fn roadrunner_starts_octane_when_there_is_one_and_serves_the_site_when_there_is_not() {
        let dockerfile = render_php_dockerfile(
            Server::RoadRunner,
            "shop",
            "8.4",
            "web",
            &bare_plan(),
            &bare_opts(),
        );

        assert!(
            dockerfile.contains("octane:start --server=roadrunner --host=0.0.0.0 --port=8000"),
            "{dockerfile}"
        );
        assert!(dockerfile.contains("if [ -f artisan ]"), "{dockerfile}");
        assert!(
            dockerfile.contains("php -S 0.0.0.0:8000 -t /var/www/html/web"),
            "the fallback ignores the project's document root: {dockerfile}"
        );
    }

    /// Traefik has to be told 8000, or the site is a 502 that reads as a broken
    /// build. Both Octane drivers, one rule.
    #[test]
    fn traefik_is_pointed_at_8000_for_both_octane_drivers() {
        for server in ["swoole", "roadrunner"] {
            let manifests = vec![(server.to_string(), php_manifest(server))];
            let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
            let yaml = render_compose_projects(&projects, "/root", "/root/projects");

            assert!(
                yaml.contains("loadbalancer.server.port=8000"),
                "{server} was not routed to 8000:\n{yaml}"
            );
        }

        // And a server that is not one of the two still goes to 80.
        let manifests = vec![("shop".to_string(), php_manifest("nginx"))];
        let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
        let yaml = render_compose_projects(&projects, "/root", "/root/projects");
        assert!(yaml.contains("loadbalancer.server.port=80"), "{yaml}");
    }

    /// RoadRunner writes no configuration file, and the reason is not that it
    /// needs none: Octane publishes a `.rr.yaml` the project owns, and
    /// generating a second would be this application arguing with the
    /// framework's own file.
    #[test]
    fn roadrunner_generates_no_config_file_of_its_own() {
        let files =
            render_project_config_files(&php_manifest("roadrunner"), crate::config::DEFAULT_SERVER);
        assert!(files.is_empty(), "{files:?}");

        // Not because every server writes nothing — nginx writes two.
        let nginx =
            render_project_config_files(&php_manifest("nginx"), crate::config::DEFAULT_SERVER);
        assert_eq!(nginx.len(), 2);
    }

    fn php_manifest(server: &str) -> Manifest {
        Manifest {
            name: "shop".into(),
            domain: Some("shop.loc".into()),
            runtime: "php".into(),
            server: Some(server.into()),
            document_root: Some("public".into()),
            aliases: vec![],
            lan_share: false,
            services: vec![],
            php: Some(crate::manifest::PhpConfig {
                version: "8.4".into(),
                xdebug: false,
                extensions: vec![],
            }),
            node: None,
            lang: None,
            valid: true,
            errors: vec![],
            warnings: vec![],
            hooks: Default::default(),
            schedule: Vec::new(),
            processes: Vec::new(),
            commands: Default::default(),
            sidecars: Default::default(),
            components: Default::default(),
            providers: Vec::new(),
            local: Vec::new(),
        }
    }

    /// The default emits nothing, which is what keeps an untouched workspace
    /// from reporting drift the first time it regenerates.
    /// The shipped file is nothing but an explanation of itself, and has to
    /// stay that way byte-wise: a workspace nobody has edited must generate
    /// what it generated before this extension point existed.
    /// Every knob the settings expose, left alone, changes no bytes — the
    /// property the whole table is built to have.
    #[test]
    fn no_directive_emits_anything_at_its_own_default() {
        let mut lines = String::new();
        for d in NGINX_DIRECTIVES
            .iter()
            .chain(std::iter::once(&FASTCGI_READ))
        {
            lines.push_str(&format!("{}={}\n", d.key, d.default));
        }
        let settings = ServerSettings::from_env(&crate::config::Env::parse(&lines));
        assert_eq!(
            render_nginx_conf_with("public", &settings, ""),
            render_nginx_conf("public")
        );
        assert_eq!(
            render_caddyfile_with("public", &settings, ""),
            render_caddyfile("public")
        );
    }

    #[test]
    fn each_directive_lands_in_the_block_nginx_reads_it_from() {
        let settings = ServerSettings::from_env(&crate::config::Env::parse(
            "SERVER_MAX_BODY_SIZE=256M\n\
             SERVER_KEEPALIVE_TIMEOUT=30\n\
             SERVER_GZIP=on\n\
             SERVER_GZIP_TYPES=text/css application/javascript\n\
             SERVER_FASTCGI_CONNECT_TIMEOUT=10\n\
             SERVER_FASTCGI_SEND_TIMEOUT=120\n\
             SERVER_FASTCGI_TIMEOUT=300\n",
        ));
        let conf = render_nginx_conf_with("public", &settings, "");
        let (server_part, php_part) = conf.split_once("location ~ \\.php$").expect("php location");

        for directive in [
            "client_max_body_size 256M;",
            "keepalive_timeout 30;",
            "gzip on;",
        ] {
            assert!(server_part.contains(directive), "missing {directive}");
        }
        assert!(server_part.contains("gzip_types text/css application/javascript;"));

        // Timeouts belong to the PHP block: at server level they would be
        // inherited by locations that never wait on FastCGI.
        for directive in [
            "fastcgi_connect_timeout 10;",
            "fastcgi_send_timeout 120;",
            "fastcgi_read_timeout 300;",
        ] {
            assert!(php_part.contains(directive), "missing {directive}");
            assert!(
                !server_part.contains(directive),
                "{directive} leaked to server level"
            );
        }

        // Caddy takes the two it has an equivalent for, in its own grammar.
        let caddy = render_caddyfile_with("public", &settings, "");
        assert!(caddy.contains("max_size 256M"));
        assert!(caddy.contains("encode gzip"));
        assert!(
            !caddy.contains("keepalive_timeout"),
            "nginx grammar leaked into a Caddyfile"
        );
    }

    /// Caddy's two directives used to be `NGINX_DIRECTIVES[0]` and `[4]`. The
    /// table is sorted by nothing, so those positions were a claim about an
    /// order no reader could check, and the most likely edit to this file —
    /// adding a directive — would have moved `max_size` onto whatever landed at
    /// the front. That version compiled, and the assertion above would still
    /// have passed, because it only ever set one server-scope value Caddy
    /// looks at.
    ///
    /// This one sets the body *timeout* to a value that would be visibly wrong
    /// in a `max_size`, so a lookup that drifted off its key fails here instead
    /// of at somebody's request.
    #[test]
    fn caddy_takes_its_two_directives_by_key_rather_than_by_position() {
        assert_eq!(
            directive("SERVER_MAX_BODY_SIZE").name,
            "client_max_body_size"
        );
        assert_eq!(directive("SERVER_GZIP").name, "gzip");

        let settings = ServerSettings::from_env(&crate::config::Env::parse(
            "SERVER_MAX_BODY_SIZE=256M\n\
             SERVER_CLIENT_BODY_TIMEOUT=99\n\
             SERVER_TCP_NODELAY=off\n\
             SERVER_GZIP=on\n",
        ));
        let caddy = render_caddyfile_with("public", &settings, "");
        assert!(caddy.contains("max_size 256M"), "{caddy}");
        assert!(
            !caddy.contains("max_size 99") && !caddy.contains("max_size off"),
            "the body-size lookup drifted onto another directive: {caddy}"
        );
        assert!(caddy.contains("encode gzip"), "{caddy}");
    }

    /// Every key in the table resolves back to its own row. A rename in one
    /// place and not the other turns `directive()` into a panic, and this is
    /// where that shows up rather than in a generate.
    #[test]
    fn every_directive_is_reachable_by_its_own_key() {
        for d in NGINX_DIRECTIVES
            .iter()
            .chain(std::iter::once(&FASTCGI_READ))
        {
            assert_eq!(directive(d.key).name, d.name, "{} drifted", d.key);
        }
    }

    /// The table carries a second copy of nine defaults that `config::SETTINGS`
    /// already holds, and `value_of` emits nothing when a value equals the
    /// default. So a drift between the two copies is not an error: it is a
    /// directive silently written that should have been left out, or left out
    /// that should have been written. Nothing compared them until this test.
    #[test]
    fn the_shipped_default_of_every_directive_matches_the_settings_table() {
        for d in NGINX_DIRECTIVES
            .iter()
            .chain(std::iter::once(&FASTCGI_READ))
        {
            let settings = crate::config::SETTINGS
                .iter()
                .find(|(k, _)| *k == d.key)
                .map(|(_, v)| *v);
            assert_eq!(
                settings,
                Some(d.default),
                "{} defaults to {:?} here and {:?} in config::SETTINGS",
                d.key,
                d.default,
                settings
            );
        }
    }

    #[test]
    fn a_server_snippet_of_comments_adds_nothing() {
        let dir = std::env::temp_dir().join("stackvo-server-extra-comments");
        std::fs::create_dir_all(dir.join("core/servers")).unwrap();
        std::fs::write(
            dir.join("core/servers/nginx.conf"),
            "# just an explanation\n#\n#   client_body_timeout 120s;\n\n",
        )
        .unwrap();

        let env = crate::config::Env::default();
        assert_eq!(server_extra(&dir, "nginx", &env), "");
        // And a server with no file at all is the same answer, not an error.
        assert_eq!(server_extra(&dir, "caddy", &env), "");

        let extras = ServerExtras::load(&dir, &env);
        assert_eq!(
            render_nginx_conf_with("public", &ServerSettings::from_env(&env), &extras.nginx),
            render_nginx_conf("public")
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_server_snippet_reaches_the_config_with_its_variables_resolved() {
        let dir = std::env::temp_dir().join("stackvo-server-extra-live");
        std::fs::create_dir_all(dir.join("core/servers")).unwrap();
        std::fs::write(
            dir.join("core/servers/nginx.conf"),
            "# a comment that must not survive\nclient_body_timeout 120s;\nadd_header X-Stack \"{{ DEFAULT_TLD_SUFFIX }}\";\n",
        )
        .unwrap();

        let env = crate::config::Env::parse("DEFAULT_TLD_SUFFIX=dev.test\n");
        let extra = server_extra(&dir, "nginx", &env);
        assert!(
            !extra.contains("must not survive"),
            "comments were copied through"
        );
        assert!(
            extra.contains("add_header X-Stack \"dev.test\";"),
            "variable not resolved: {extra}"
        );

        let conf = render_nginx_conf_with("public", &ServerSettings::from_env(&env), &extra);
        // Inside the server block, not after it.
        let (body, tail) = conf.rsplit_once("}\n").expect("closing brace");
        assert!(body.contains("client_body_timeout 120s;"));
        assert!(tail.is_empty());
        // Indented to line up with the directives it sits beside.
        assert!(conf.contains("\n    client_body_timeout 120s;\n"));

        std::fs::remove_dir_all(&dir).ok();
    }

    /// And the assertion the whole design of the field rests on: a node
    /// project that named no package manager produces the bytes it always did.
    ///
    /// `fixtures_differential.rs` compares the generated tree against output
    /// frozen from the Bash generator, so this is not a style preference — a
    /// `corepack` line appearing by default would be a different image for
    /// every project that never asked for one, and the differential is what
    /// would catch it. This catches it one layer earlier and says why.
    #[test]
    fn corepack_appears_only_when_a_package_manager_is_named() {
        let mut node = crate::manifest::NodeConfig {
            version: "22".into(),
            install: "npm install".into(),
            build: None,
            start: "npm start".into(),
            port: 3000,
            package_manager: None,
        };

        let plain = render_node_dockerfile("web", &node);
        assert!(
            !plain.contains("corepack"),
            "a project that asked for nothing got a corepack line: {plain}"
        );

        node.package_manager = Some("pnpm".into());
        let pinned = render_node_dockerfile("web", &node);
        assert!(pinned.contains("RUN corepack enable pnpm"), "{pinned}");

        // Before the source copy, so the layer that reaches the network is
        // cached across every edit to the project.
        assert!(
            pinned.find("corepack").unwrap() < pinned.find("COPY . .").unwrap(),
            "{pinned}"
        );
    }

    #[test]
    fn each_lang_dockerfile_is_the_node_templates_sibling() {
        // The expected tag is built from the default rather than restated. It
        // used to be spelled out — `FROM python:3.13-slim` — which made this a
        // fourth copy of a version already written in `lang_defaults`,
        // `config::SETTINGS` and `env.schema.json`, and it duly disagreed with
        // the first two. What this test is actually about is the shape of the
        // template, so the version comes from the same place the renderer reads
        // it and `manifest`'s own tests hold the agreement between the tables.
        for (runtime, must_contain) in [
            ("python", "RUN pip install"),
            ("go", "RUN go build -o /app/server ."),
            ("ruby", "RUN bundle install"),
            ("rust", "RUN cargo build --release"),
            ("bun", "RUN bun install"),
            ("deno", "RUN deno install"),
        ] {
            let lang = crate::manifest::lang_defaults(runtime).unwrap();
            let image_line = format!(
                "FROM {}",
                lang_base_image(runtime, &lang.version).expect("a base image")
            );
            let text = render_lang_dockerfile(runtime, "svc", &lang).unwrap();
            assert!(text.contains(&image_line), "{runtime}: {text}");
            assert!(text.contains(must_contain), "{runtime}: {text}");
            // The Traefik contract every snapshot runtime shares.
            assert!(text.contains("ENV HOST=0.0.0.0"));
            assert!(text.contains(&format!("EXPOSE {}", lang.port)));
            assert!(text.contains("CMD [\"sh\", \"-c\","));
        }

        // Interpreted runtimes have no build step, compiled ones no install —
        // and the template must not print an empty RUN for the absent one.
        let python = render_lang_dockerfile(
            "python",
            "svc",
            &crate::manifest::lang_defaults("python").unwrap(),
        )
        .unwrap();
        assert!(!python.contains("# Build for production"));
        let go =
            render_lang_dockerfile("go", "svc", &crate::manifest::lang_defaults("go").unwrap())
                .unwrap();
        assert!(!go.contains("# Install dependencies"));
    }

    #[test]
    fn a_lang_project_takes_the_node_shaped_compose_service() {
        let mut m = php_manifest("nginx");
        m.runtime = "go".into();
        m.server = None;
        m.php = None;
        m.lang = crate::manifest::lang_defaults("go");

        let manifests = vec![("svc".to_string(), m)];
        let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].runtime_server, None);
        assert_eq!(projects[0].node_port, Some(8080));

        // And the rendered block publishes the app port to Traefik.
        let service = render_compose_service(&projects[0], "/x", "/code");
        assert!(service.contains("loadbalancer.server.port=8080"));
        assert!(service.contains("PORT: 8080"));

        // A Node image is built from the source, so its context has to be the
        // directory the user actually keeps it in — not a path under the app's
        // own root, which is where `../projects` pointed when there was one
        // root and would still point now that there are two.
        assert!(
            service.contains("context: /code/"),
            "the node build context did not follow the project tree: {service}"
        );
    }

    #[test]
    fn an_adopted_directory_with_capitals_still_yields_a_legal_image_reference() {
        // Docker refuses `stackvo-Aksoyca:latest` outright — "repository name
        // must be lowercase" — which fails the build, not the manifest. New
        // projects are canonicalised before the directory exists; an adopted
        // folder keeps its name, so only the image reference gives way.
        let mut m = php_manifest("nginx");
        m.name = "Aksoyca".into();
        m.domain = Some("aksoyca.loc".into());

        let manifests = vec![("Aksoyca".to_string(), m)];
        let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
        let service = render_compose_service(&projects[0], "/x", "/code");

        assert!(
            service.contains("image: stackvo-aksoyca:latest"),
            "{service}"
        );
        // Everything Docker allows a capital in keeps the directory's spelling,
        // because that is what the container is found by.
        assert!(
            service.contains("container_name: \"stackvo-Aksoyca\""),
            "{service}"
        );
        assert!(service.contains("context: ./projects/Aksoyca"), "{service}");
    }

    #[test]
    fn nginx_conf_reproduces_the_heredoc_trailing_spaces_included() {
        let conf = render_nginx_conf("public");
        // The two lines Bash's heredoc leaves with four trailing spaces. A
        // cleaned-up version is a byte diff that blocks the takeover.
        assert!(conf.contains("    server_name _;\n    \n"));
        assert!(conf.contains("error_log /var/log/nginx/error.log;\n    \n"));
        assert!(conf.contains("    root /var/www/html/public;\n"));
        assert!(conf.ends_with("}\n"));

        // The document root is the only substitution — mirror of the sed.
        assert!(render_nginx_conf("web/dist").contains("root /var/www/html/web/dist;"));
    }

    #[test]
    fn supervisord_ends_without_a_trailing_blank_line() {
        let conf = render_supervisord_conf("nginx", "/usr/sbin/nginx -g 'daemon off;'");
        assert!(conf.contains("[program:nginx]\ncommand=/usr/sbin/nginx -g 'daemon off;'\n"));
        // Bash's final heredoc has no blank line after the last key.
        assert!(conf.ends_with("stderr_logfile_maxbytes=0\n"));
        assert!(!conf.ends_with("\n\n"));
    }

    /// The three sections that make the daemon reachable, and the reason this
    /// file is the one that no longer matches Bash byte for byte.
    ///
    /// Asserted rather than left to the parity fixture because the absence was
    /// invisible: supervisord starts happily without them, supervises its two
    /// programs, and simply has no interface. Nothing failed — there was just
    /// nothing to talk to.
    #[test]
    fn supervisord_opens_a_socket_so_something_can_ask_it_what_it_is_running() {
        let conf = render_supervisord_conf("nginx", "/usr/sbin/nginx -g 'daemon off;'");

        assert!(conf.contains("[unix_http_server]\nfile=/var/run/supervisor.sock\nchmod=0700\n"));
        assert!(conf.contains(
            "[rpcinterface:supervisor]\n\
             supervisor.rpcinterface_factory = supervisor.rpcinterface:make_main_rpcinterface\n"
        ));
        assert!(conf.contains("[supervisorctl]\nserverurl=unix:///var/run/supervisor.sock\n"));

        // Inside the container and nowhere else. An inet server here would be
        // a port on every project, unauthenticated, for a convenience.
        assert!(!conf.contains("inet_http_server"), "nothing is published");
        assert!(!conf.contains("port="), "no port is opened");

        // And the programs still come after, unchanged.
        assert!(conf.contains("[program:php-fpm]\ncommand=/usr/local/sbin/php-fpm -F\n"));
    }

    /// The bug this closes: a process added inside the container was gone at
    /// the next rebuild, because the generated file knew nothing about it.
    /// Declared in the manifest, it is in the generated file — and therefore
    /// in every rebuild — and the file still ends the way the parity test
    /// above requires.
    #[test]
    fn a_declared_process_is_in_the_generated_supervisord_conf() {
        let mut m = php_manifest("nginx");
        let (processes, problems) = crate::processes::parse(&serde_json::json!({
            "processes": {
                "queue": {
                    "exec": ["php", "artisan", "queue:work", "rabbitmq", "--queue=a,b", "--sleep=3"],
                    "replicas": 2,
                    "stopWait": 30
                },
                "scheduler": { "exec": ["php", "artisan", "schedule:work"] }
            }
        }));
        assert!(problems.is_empty(), "{problems:?}");
        m.processes = processes;

        let files = render_project_config_files(&m, crate::config::DEFAULT_SERVER);
        let conf = &files
            .iter()
            .find(|(name, _)| *name == "supervisord.conf")
            .unwrap()
            .1;

        // The image's own two first, untouched.
        assert!(conf.contains("[program:php-fpm]\ncommand=/usr/local/sbin/php-fpm -F\n"));
        assert!(conf.contains("[program:nginx]\ncommand=/usr/sbin/nginx -g 'daemon off;'\n"));
        // Then the project's, after a blank line, in the manifest's order.
        let nginx_at = conf.find("[program:nginx]").unwrap();
        let queue_at = conf.find("[program:queue]").unwrap();
        let scheduler_at = conf.find("[program:scheduler]").unwrap();
        assert!(nginx_at < queue_at && queue_at < scheduler_at, "{conf}");
        assert!(conf.contains(
            "\n[program:queue]\ncommand=php artisan queue:work rabbitmq --queue=a,b --sleep=3\n"
        ), "{conf}");
        assert!(conf.contains("stopwaitsecs=30\n"));
        assert!(conf.contains("numprocs=2\nprocess_name=%(program_name)s_%(process_num)02d\n"));
        // Its own file, tailable; the image's two still on stdout.
        assert!(conf.contains("stdout_logfile=/var/log/supervisor-queue_%(process_num)02d.log\n"));
        assert!(conf.contains("stdout_logfile=/var/log/supervisor-scheduler.log\n"));
        assert!(conf.contains("[program:php-fpm]\ncommand=/usr/local/sbin/php-fpm -F\nautostart=true\nautorestart=true\nstdout_logfile=/dev/stdout\n"));
        assert!(!conf.ends_with("\n\n"));

        // Caddy gets exactly the same block under its own server.
        m.server = Some("caddy".into());
        let caddy = supervisord_conf_for(&m, crate::config::DEFAULT_SERVER).unwrap();
        assert!(caddy.contains("[program:caddy]\n"));
        assert!(caddy.contains("[program:queue]\n"));

        // And the apply path is the same renderer: no supervisord, no config.
        for server in ["apache", "frankenphp", "swoole", "roadrunner"] {
            m.server = Some(server.into());
            assert!(
                supervisord_conf_for(&m, crate::config::DEFAULT_SERVER).is_none(),
                "{server}"
            );
        }
        m.server = Some("nginx".into());
        m.runtime = "node".into();
        assert!(supervisord_conf_for(&m, crate::config::DEFAULT_SERVER).is_none());
    }

    /// No processes declared: byte for byte what the file was before the field
    /// existed, so nobody's image changes for a manifest that did not change.
    #[test]
    fn no_declared_process_leaves_the_supervisord_conf_as_it_was() {
        let m = php_manifest("nginx");
        let with_field = supervisord_conf_for(&m, crate::config::DEFAULT_SERVER).unwrap();
        assert_eq!(
            with_field,
            render_supervisord_conf("nginx", "/usr/sbin/nginx -g 'daemon off;'")
        );
    }

    #[test]
    fn each_server_yields_exactly_the_files_bash_writes_beside_its_dockerfile() {
        let names = |server: &str| -> Vec<&'static str> {
            render_project_config_files(&php_manifest(server), crate::config::DEFAULT_SERVER)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        assert_eq!(names("nginx"), vec!["nginx.conf", "supervisord.conf"]);
        assert_eq!(names("caddy"), vec!["Caddyfile", "supervisord.conf"]);
        assert_eq!(names("frankenphp"), vec!["Caddyfile"]);
        // Apache and swoole configure inside the Dockerfile; node has nothing.
        assert_eq!(names("apache"), Vec::<&str>::new());
        assert_eq!(names("swoole"), Vec::<&str>::new());

        let mut node = php_manifest("nginx");
        node.runtime = "node".into();
        assert!(render_project_config_files(&node, crate::config::DEFAULT_SERVER).is_empty());
    }

    /// The rule the settings pane shows as ticks and dashes, asserted here so
    /// the two cannot drift.
    ///
    /// FrankenPHP is why this exists. It writes a `Caddyfile` exactly as caddy
    /// does, and directives were wired up for nginx and caddy only — so the
    /// pane greyed it out next to Apache and Swoole and explained *those two*,
    /// which made a plain omission look like a considered decision.
    #[test]
    fn a_server_that_writes_a_config_file_accepts_directives() {
        // A directive nobody could mistake for something the renderer emits.
        const MARK: &str = "\n    header X-Probe \"1\"\n";

        for server in ["nginx", "caddy", "frankenphp"] {
            let extras = ServerExtras {
                nginx: MARK.into(),
                caddy: MARK.into(),
                frankenphp: MARK.into(),
            };
            let files = render_project_config_files_with(
                &php_manifest(server),
                &ServerSettings::from_env(&crate::config::Env::default()),
                &extras,
                crate::config::DEFAULT_SERVER,
            );
            assert!(
                !files.is_empty(),
                "{server} writes a config file, so it has somewhere to put directives"
            );
            assert!(
                files.iter().any(|(_, body)| body.contains(MARK)),
                "{server} writes a config file but dropped the directives"
            );
        }

        // And the two that write nothing cannot take them, which is why the
        // pane says so rather than offering a box that does nothing.
        for server in ["apache", "swoole"] {
            assert!(
                render_project_config_files(&php_manifest(server), crate::config::DEFAULT_SERVER)
                    .is_empty(),
                "{server} grew a config file — it can take directives now"
            );
        }
    }

    /// The byte-for-byte contract, for the branch just added: a workspace that
    /// has written no directives must produce exactly what it produced before
    /// FrankenPHP could take any.
    #[test]
    fn frankenphp_without_directives_is_unchanged() {
        assert_eq!(
            render_frankenphp_caddyfile_with("public", ""),
            render_frankenphp_caddyfile("public")
        );
    }

    #[test]
    fn the_two_caddyfiles_differ_the_way_the_two_heredocs_do() {
        let caddy = render_caddyfile("public");
        let franken = render_frankenphp_caddyfile("public");

        // caddy proxies to FPM and its blank lines carry four trailing
        // spaces; frankenphp serves PHP itself and its blank lines are empty.
        assert!(caddy.contains("php_fastcgi 127.0.0.1:9000"));
        assert!(caddy.contains("root * /var/www/html/public\n    \n"));
        // The directive line, not the comment that merely mentions the other.
        assert!(!franken.contains("php_fastcgi 127.0.0.1"));
        assert!(franken.contains("    php_server\n"));
        assert!(franken.contains("auto_https off"));
        assert!(franken.contains("root * /var/www/html/public\n\n"));

        // The placeholder never survives into output — the substitution is
        // total, as the sed's /g was.
        for text in [&caddy, &franken] {
            assert!(!text.contains("DOCUMENT_ROOT_PLACEHOLDER"));
        }
    }

    #[test]
    fn builtins_contribute_neither_install_lines_nor_packages() {
        // `dom` maps to libxml2-dev in the matrix, but project.sh `continue`s
        // before collecting packages, so the real Dockerfiles have no
        // libxml2-dev. Matching that is the whole point.
        let plan = resolve("8.4", &exts(&["dom", "xml", "curl"]), false).unwrap();
        assert_eq!(plan.docker_ext, vec!["curl"]);
        assert_eq!(plan.apt_packages, vec!["libcurl4-openssl-dev"]);
        assert!(!plan.apt_packages.iter().any(|p| p == "libxml2-dev"));
    }

    #[test]
    fn apt_packages_are_sorted_and_deduplicated() {
        // pdo_pgsql and pgsql both pull libpq-dev.
        let plan = resolve(
            "8.4",
            &exts(&["zip", "mbstring", "pdo_pgsql", "pgsql"]),
            false,
        )
        .unwrap();
        assert_eq!(
            plan.apt_packages,
            vec!["libonig-dev", "libpq-dev", "libzip-dev"]
        );
    }

    #[test]
    fn extension_batches_follow_the_dependency_order() {
        let plan = resolve(
            "8.4",
            &exts(&["mbstring", "pdo", "curl", "pdo_mysql", "pdo_pgsql", "zip"]),
            false,
        )
        .unwrap();
        let block = extension_install_block(&plan);

        let lines: Vec<&str> = block.lines().filter(|l| l.starts_with("RUN")).collect();
        assert_eq!(lines[0], "RUN docker-php-ext-install pdo");
        assert_eq!(lines[1], "RUN docker-php-ext-install pdo_mysql pdo_pgsql");
        assert_eq!(lines[2], "RUN docker-php-ext-install mbstring curl zip");
    }

    #[test]
    fn pecl_dependencies_are_installed_before_their_dependents() {
        let plan = resolve("8.4", &exts(&["redis", "xdebug"]), false).unwrap();
        let names: Vec<&str> = plan.pecl.iter().map(|(e, _)| e.as_str()).collect();
        // redis pulls igbinary, which must land first.
        assert_eq!(names, vec!["igbinary", "redis", "xdebug"]);
    }

    #[test]
    fn pecl_versions_are_pinned_per_php_release() {
        let on_84 = resolve("8.4", &exts(&["redis"]), false).unwrap();
        assert_eq!(on_84.pecl[1].1.as_deref(), Some("6.3.0"));

        let on_81 = resolve("8.1", &exts(&["redis"]), false).unwrap();
        assert_eq!(on_81.pecl[1].1.as_deref(), Some("6.0.2"));

        // igbinary rides in as redis's dependency; on 8.5 it must be the
        // release that no longer includes the header 8.5 removed.
        let on_85 = resolve("8.5", &exts(&["redis"]), false).unwrap();
        assert_eq!(on_85.pecl[0].0, "igbinary");
        assert_eq!(on_85.pecl[0].1.as_deref(), Some("3.2.17RC1"));
        assert_eq!(on_84.pecl[0].1.as_deref(), Some("3.2.16"));

        // xdebug 3.4.0 refuses 8.5 at `pecl install`; 8.5 needs 3.5.x.
        let xdebug_85 = resolve("8.5", &exts(&["xdebug"]), false).unwrap();
        let pin = xdebug_85.pecl.iter().find(|(e, _)| e == "xdebug").unwrap();
        assert_eq!(pin.1.as_deref(), Some("3.5.3"));

        // memcached 3.3.0 includes the header 8.5 removed; swoole 6.1.6
        // caps PHP at 8.4.99. Both need a newer release on 8.5 only.
        let on_85 = resolve("8.5", &exts(&["memcached", "swoole"]), false).unwrap();
        let on_84 = resolve("8.4", &exts(&["memcached", "swoole"]), false).unwrap();
        let pin =
            |plan: &Plan, ext: &str| plan.pecl.iter().find(|(e, _)| e == ext).unwrap().1.clone();
        assert_eq!(pin(&on_85, "memcached").as_deref(), Some("3.4.0"));
        assert_eq!(pin(&on_84, "memcached").as_deref(), Some("3.3.0"));
        assert_eq!(pin(&on_85, "swoole").as_deref(), Some("6.2.6"));
        assert_eq!(pin(&on_84, "swoole").as_deref(), Some("6.1.6"));
    }

    #[test]
    fn opcache_is_built_in_from_php_85_and_installed_before_it() {
        // php:8.5-fpm already lists Zend OPcache; docker-php-ext-install
        // opcache there fails at install-modules and takes the batch with it.
        let on_85 = resolve("8.5", &exts(&["opcache", "intl"]), true).unwrap();
        assert!(on_85.docker_ext.iter().all(|e| e != "opcache"));
        assert!(on_85.docker_ext.iter().any(|e| e == "intl"));
        assert!(on_85
            .skipped
            .iter()
            .any(|(e, why)| e == "opcache" && why == "built-in since PHP 8.5"));

        let on_84 = resolve("8.4", &exts(&["opcache"]), true).unwrap();
        assert!(on_84.docker_ext.iter().any(|e| e == "opcache"));
    }

    #[test]
    fn compat_mode_drops_imap_silently_and_strict_mode_refuses() {
        let compat = resolve("8.4", &exts(&["imap", "curl"]), false).unwrap();
        assert!(compat.docker_ext.iter().all(|e| e != "imap"));
        assert!(compat
            .skipped
            .iter()
            .any(|(e, r)| e == "imap" && r.contains("8.2")));

        // The v1 behaviour change: the same input is an error when strict.
        assert!(resolve("8.4", &exts(&["imap"]), true).is_err());
    }

    #[test]
    fn unknown_extensions_reach_docker_in_compat_mode_but_fail_strict() {
        // The Bash `*)` catch-all returns no packages, so a typo is passed
        // through to docker-php-ext-install and fails there.
        let compat = resolve("8.4", &exts(&["mbstirng"]), false).unwrap();
        assert!(compat.docker_ext.contains(&"mbstirng".to_string()));
        assert!(resolve("8.4", &exts(&["mbstirng"]), true).is_err());
    }

    // ------------------------------------------------ declared sidecars

    /// Build a manifest with the given `sidecars` block, through the real
    /// parser — so this test cannot pass against a shape `sidecar::parse` would
    /// have refused.
    fn with_sidecars(name: &str, block: &str) -> Manifest {
        let raw = format!(
            r#"{{"name":"{name}","domain":"{name}.loc","runtime":"php",
                 "sidecars":{block},"php":{{"version":"8.4"}}}}"#
        );
        let json: serde_json::Value = serde_json::from_str(&raw).expect("the fixture is JSON");
        crate::manifest::normalize(&json, &raw, name)
    }

    #[test]
    fn a_declared_container_is_rendered_beside_its_project_and_shares_its_profile() {
        let m = with_sidecars(
            "shop",
            r#"{"search":{"image":"typesense/typesense:27.1",
                          "command":["--data-dir","/data"],
                          "env":{"TYPESENSE_API_KEY":"dev"},
                          "volumes":[{"name":"data","path":"/data"}]}}"#,
        );
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);

        let manifests = vec![("shop".to_string(), m)];
        let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
        let out = render_compose_projects(&projects, "/app", "/code");

        // The service key is the container name, not the bare id: two projects
        // each declaring `search` would otherwise be one key written twice.
        assert!(out.contains("  stackvo-shop-search:\n"), "{out}");
        assert!(out.contains("image: typesense/typesense:27.1"), "{out}");
        assert!(out.contains(r#"command: ["--data-dir", "/data"]"#), "{out}");

        // The profile is the project's own. This is the whole of "it lives and
        // dies with the project" — no extra machinery, the mechanism the
        // project blocks already use.
        assert!(
            out.contains(r#"profiles: ["projects", "project-shop"]"#),
            "{out}"
        );

        // Quoted, because an unquoted `dev` is fine and an unquoted `yes` is a
        // boolean — and the failure would be an environment variable that
        // arrives as `true`.
        assert!(out.contains(r#"TYPESENSE_API_KEY: "dev""#), "{out}");

        // The volume is mounted under a derived name and declared at the top
        // level, which compose requires and which a mount-only render would
        // fail on with a message about a volume rather than about the project.
        assert!(out.contains("- stackvo-shop-search-data:/data"), "{out}");
        assert!(
            out.contains("\nvolumes:\n  stackvo-shop-search-data:\n"),
            "{out}"
        );

        // And no host port reaches the file, ever.
        assert!(!out.contains("ports:"), "{out}");

        // **The same network as the project's own service**, which is what
        // makes the container name a hostname the application can resolve.
        // `SidecarsPane` tells the reader "the application reaches it at
        // stackvo-shop-search"; that sentence is true only while this holds,
        // and nothing else in this file would notice it stopping.
        assert!(
            out.contains("    networks:\n      - stackvo-net\n"),
            "{out}"
        );
        // The project's own service block names the same one, so the two are
        // asserted against each other rather than against a literal twice.
        assert_eq!(
            out.matches("      - stackvo-net\n").count(),
            out.matches("    networks:\n").count(),
            "every block in this file must be on the one network:\n{out}"
        );

        // The compose key and the container name are one string, so the name
        // resolves whichever of the two Docker's DNS is asked for.
        assert!(out.contains("  stackvo-shop-search:\n"), "{out}");
        assert!(
            out.contains(r#"container_name: "stackvo-shop-search""#),
            "{out}"
        );
    }

    /// The property the whole design rests on: two clones cannot collide.
    #[test]
    fn two_clones_of_one_repository_get_two_containers_and_two_volumes() {
        let block = r#"{"search":{"image":"a/b:1","volumes":[{"name":"data","path":"/data"}]}}"#;
        let manifests = vec![
            ("shop".to_string(), with_sidecars("shop", block)),
            ("shop2".to_string(), with_sidecars("shop2", block)),
        ];
        let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
        let out = render_compose_projects(&projects, "/app", "/code");

        for name in [
            "stackvo-shop-search",
            "stackvo-shop2-search",
            "stackvo-shop-search-data",
            "stackvo-shop2-search-data",
        ] {
            assert!(out.contains(name), "{name} missing from:\n{out}");
        }

        // Every compose key appears once. A duplicate would be YAML the second
        // copy silently wins, which is how one project would end up running the
        // other's container.
        for key in ["  stackvo-shop-search:", "  stackvo-shop2-search:"] {
            assert_eq!(
                out.matches(key).count(),
                1,
                "{key} is written twice:\n{out}"
            );
        }
    }

    #[test]
    fn a_workspace_that_declares_nothing_renders_exactly_what_it_did_before() {
        // The regression that matters most: every existing project has no
        // `sidecars` block, and an empty `volumes:` key is the same
        // null-versus-empty-mapping failure the `services:` key already carries
        // a comment about.
        let raw = r#"{"name":"shop","domain":"shop.loc","runtime":"php","php":{"version":"8.4"}}"#;
        let json: serde_json::Value = serde_json::from_str(raw).expect("the fixture is JSON");
        let m = crate::manifest::normalize(&json, raw, "shop");
        let manifests = vec![("shop".to_string(), m)];
        let projects = compose_projects_from(&manifests, crate::config::DEFAULT_SERVER);
        let out = render_compose_projects(&projects, "/app", "/code");

        assert!(!out.contains("volumes:\n\n"), "{out}");
        assert!(
            !out.contains("\nvolumes:\n"),
            "an empty volumes key was written:\n{out}"
        );
        assert!(out.trim_end().ends_with("external: true"), "{out}");
    }
}
