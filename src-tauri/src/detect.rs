//! What is this folder, and how should StackVo run it?
//!
//! The gap this closes is narrow and concrete: `project_create` refuses when
//! the directory already exists, so a folder someone cloned into `projects/`
//! could not be adopted at all. On the checkout this was written against, 11 of
//! 21 directories under `projects/` were in exactly that state — real code,
//! sitting unmanaged, because writing `stackvo.json` by hand is the only way in.
//!
//! Lerd auto-detects nine frameworks and Laragon's "Quick app" carries its whole
//! onboarding story; both are the same idea from the other end.
//!
//! ## Evidence, not a verdict
//!
//! Every detection carries the files it was based on and a confidence. That is
//! not decoration. Inferring a document root wrong produces a project that
//! builds, starts, and serves a 404 — a failure with no error attached to it —
//! and the user's only defence is being able to see that the guess came from
//! `index.php` in the root rather than from an `artisan` file that is not there.
//!
//! ## Why the inference is pure
//!
//! `fingerprint` touches the disk; `infer` does not. Everything worth arguing
//! about — does a `composer.json` naming `laravel/framework` outrank an
//! `index.php` in the root, what happens when a repository holds both a PHP API
//! and a Vite front end — is a decision over a struct, tested without a fixture
//! tree on disk.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// The marker files a project directory does or does not have.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    pub artisan: bool,
    pub composer_json: bool,
    pub package_json: bool,
    pub bin_console: bool,
    pub wp_config: bool,
    pub wp_includes: bool,
    pub index_php_root: bool,
    pub index_php_public: bool,
    pub public_dir: bool,
    pub web_dir: bool,
    pub html_dir: bool,
    /// Package names seen in `composer.json` require blocks.
    pub composer_requires: Vec<String>,
    /// The `name` field of `composer.json`, if it has one.
    ///
    /// `composer create-project` copies the package's own manifest into the
    /// directory it fills, so a distribution installed that way keeps its own
    /// name in the checkout. That is the only honest marker some of them have:
    /// PrestaShop's requires are `prestashop/*` modules that a partial install
    /// may not have finished writing, while the name is there from the first
    /// file.
    pub composer_name: Option<String>,
    /// Package names seen in `package.json` dependencies.
    pub node_dependencies: Vec<String>,
    /// The `php` constraint from composer.json, verbatim.
    pub php_constraint: Option<String>,
    /// `.nvmrc`, or `engines.node`.
    pub node_constraint: Option<String>,
    /// A `dev`/`start` script exists in package.json.
    pub node_scripts: Vec<String>,
    /// `go.mod` — a marker only a Go module has.
    pub go_mod: bool,
    /// The `go` directive of `go.mod`, as `major.minor` — the minimum
    /// toolchain the module asks for (`go 1.25.0` reads as `1.25`). A floor,
    /// not a choice: newer Go compiles it, so it only ever raises the version
    /// a project is put on and never lowers it. See [`Detected::runtime_floor`].
    pub go_directive: Option<String>,
    /// `Cargo.toml` — only Rust.
    pub cargo_toml: bool,
    /// The keys of `Cargo.toml`'s `[dependencies]` table — the one place a
    /// Rust project names the framework it is built on. `loco-rs` is Loco.
    pub cargo_deps: Vec<String>,
    /// `craft` at the root — Masonite's command runner, and nothing else puts
    /// a file of that name there. The Django of its `manage.py`.
    pub craft: bool,
    /// `Gemfile` — only Ruby.
    pub gemfile: bool,
    /// `vendor/bin/pint` — Pint installed, not merely Laravel present.
    ///
    /// The three below are markers for a **package** rather than a framework,
    /// and they follow the rest of this struct's rule rather than bending it: a
    /// command is offered when the file it needs is there. `artisan` would have
    /// been the lazy marker for all three and it is the wrong one — every
    /// Laravel project has `artisan` and most have none of these, so the button
    /// would produce `Command … is not defined` in an operation console, which
    /// reads as a broken app rather than as a package nobody installed.
    pub pint: bool,
    /// `vendor/laravel/wayfinder`.
    pub wayfinder: bool,
    /// `vendor/laravel/boost`.
    pub boost: bool,
    /// `bin/rails` — Rails, and not merely Ruby.
    ///
    /// A `Gemfile` is Sinatra, Jekyll and a Ruby script with two dependencies
    /// as often as it is Rails, so it is the wrong thing to offer `rails
    /// db:migrate` on. Rails' own `rails new` writes this binstub and nothing
    /// else does — the same relationship `bin/console` has with Symfony.
    pub bin_rails: bool,
    /// `manage.py` — Django, and nothing else, puts this at the root.
    pub manage_py: bool,
    /// `requirements.txt` or `pyproject.toml` — Python, with less certainty
    /// than the Django marker: other ecosystems' repos occasionally carry one
    /// for tooling.
    pub python_deps: bool,
    /// `deno.json`, `deno.jsonc` or `deno.lock`.
    ///
    /// Deno's own manifest, and a repository carrying one has committed to
    /// Deno resolving its imports — which `node` cannot do, so this is a
    /// certainty rather than a preference between two runtimes that would both
    /// work.
    pub deno_config: bool,
    /// `bun.lock`, `bun.lockb` or `bunfig.toml`.
    ///
    /// Weaker than Deno's marker and deliberately so: a Bun project's
    /// `package.json` is a Node project's `package.json`, and the only thing
    /// separating them is which tool wrote the lockfile. A repository with both
    /// a Bun lockfile and an npm one has been installed both ways, and there is
    /// no honest way to say which the author meant.
    pub bun_lock: bool,
    /// `package-lock.json`, `yarn.lock` or `pnpm-lock.yaml` — an npm-family
    /// lockfile, which is what makes a Bun marker ambiguous rather than
    /// decisive.
    pub npm_lock: bool,
}

/// How sure the inference is, said plainly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    /// A framework marker only that framework has.
    Certain,
    /// A shape that is almost always what it looks like.
    Likely,
    /// Defaults, because nothing recognisable was there.
    Guess,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    pub framework: Option<&'static str>,
    pub runtime: &'static str,
    /// The web server this folder was found to want, when something said so.
    ///
    /// `None` at every one of the four places below, and that is the point: a
    /// folder of PHP files says nothing about which server should run it, so
    /// there is nothing to detect. It was `"nginx"` here, which read as a
    /// finding and was a default — spelled in a module that cannot see the
    /// workspace's `SUPPORTED_SERVERS_DEFAULT`.
    ///
    /// `imports.rs` is what makes it a real field: DDEV's `webserver_type` is
    /// evidence, and `Some("apache")` is a thing this folder actually said.
    /// With the literal here, `detected_spec` could not tell the two apart and
    /// resolved the setting *first* — so a DDEV project configured for Apache
    /// was imported as whatever the setting named, and the evidence it had
    /// recorded was ignored. Every other field in that function reads the other
    /// way round: what the folder declares wins, and the setting answers for a
    /// folder that declares nothing.
    pub server: Option<&'static str>,
    pub document_root: Option<String>,
    pub php_version: Option<String>,
    pub node_version: Option<String>,
    /// The least the folder's runtime may be, where something states it:
    /// the `go` directive of `go.mod`, or a framework's own documented
    /// requirement (AdonisJS asks for Node 24, Masonite 5 for Python 3.10).
    /// Unlike the two above it is read strictly as a floor — `detected_spec`
    /// puts the project on the higher of the workspace's setting and this,
    /// and never lower. Rust is never floored: its image floats on a major
    /// tag, which is newer than any floor a crate could state.
    pub runtime_floor: Option<String>,
    /// A start command the framework needs instead of the runtime's default,
    /// for the lang runtimes (node has [`Self::node_start`]). Masonite is
    /// started by its own `craft serve`, Loco by its binary's `start`
    /// subcommand; `python main.py` and `cargo run --release` would run
    /// nothing or print a usage line.
    pub lang_start: Option<String>,
    pub node_port: Option<u16>,
    pub node_start: Option<String>,
    pub confidence: Confidence,
    /// The files this was read from, so the guess can be checked.
    pub evidence: Vec<String>,
}

// ------------------------------------------------------------- pure logic

fn has(list: &[String], needle: &str) -> bool {
    list.iter().any(|item| item == needle)
}

/// The first `major.minor` in a version constraint like `^8.2` or `>=8.1 <9.0`.
///
/// Constraint syntax is not parsed properly on purpose: the answer only has to
/// pick a supported PHP line, and a resolver would be a dependency plus a
/// source of disagreement with Composer's own.
pub fn first_version(constraint: &str) -> Option<String> {
    let bytes: Vec<char> = constraint.chars().collect();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == '.') {
                i += 1;
            }
            let raw: String = bytes[start..i].iter().collect();
            let mut parts = raw.split('.').filter(|p| !p.is_empty());
            let major = parts.next()?;
            // A bare major (`8`, from `^8`) is not a version StackVo can pin.
            let minor = parts.next()?;
            return Some(format!("{major}.{minor}"));
        }
        i += 1;
    }
    None
}

/// The document root, from whichever convention the directory follows.
fn document_root(print: &Fingerprint) -> Option<String> {
    if print.index_php_public || print.public_dir {
        return Some("public".into());
    }
    if print.web_dir {
        return Some("web".into());
    }
    if print.html_dir {
        return Some("html".into());
    }
    // Serving from the project root is what WordPress and most legacy PHP do.
    // Named explicitly rather than left to the `public` default, which would
    // produce a project that builds, starts and serves nothing.
    if print.index_php_root {
        return Some(".".into());
    }
    None
}

/// Every framework name [`infer`] can return.
///
/// Written down rather than derived, because the rules that produce these are
/// three shapes — a marker file, a composer require, a node dependency — and no
/// one of them can be enumerated into the others. What keeps the list honest is
/// [`tests::every_framework_name_is_reachable_from_some_real_project_shape`],
/// which drives `infer` with a fingerprint per name: a rule that has been made
/// unreachable by one placed above it fails here rather than going quiet.
///
/// The scaffold catalogue is bound to this list by
/// `tests/scaffold_coverage.rs`, so a template with nothing to detect it — or a
/// detection with no way to create the thing it detects — has to be declared as
/// a gap rather than simply being one.
pub const FRAMEWORKS: [&str; 23] = [
    "statamic",
    "prestashop",
    "laravel",
    "wordpress",
    "symfony",
    "drupal",
    "magento",
    "cakephp",
    "codeigniter",
    "slim",
    "yii",
    "typo3",
    "laminas",
    "next",
    "nuxt",
    "remix",
    "sveltekit",
    "astro",
    "nestjs",
    "adonisjs",
    "vite",
    // The lang runtimes' frameworks: a name here means a start command the
    // runtime's default would get wrong, not a document root.
    "masonite",
    "loco",
];

/// Read a fingerprint and say what should run it.
///
/// Order is load-bearing. A Laravel repository has a `package.json` for its
/// front-end assets and a Next.js one may carry a `composer.json` for tooling;
/// deciding on "whichever manifest we noticed first" flips with directory
/// order. Framework markers are checked before generic ones, and PHP before
/// Node, because a PHP framework's Node dependencies are a build step whereas a
/// Node app's PHP dependencies are not a web server.
pub fn infer(print: &Fingerprint) -> Detected {
    let php_version = print.php_constraint.as_deref().and_then(first_version);
    let node_version = node_version_of(print);

    php_distribution(print, &php_version)
        .or_else(|| php_framework_by_marker(print, &php_version))
        .or_else(|| lang_runtime(print))
        .or_else(|| php_framework_by_package(print, &php_version))
        .or_else(|| node_framework(print, &node_version))
        .or_else(|| generic_shape(print, &php_version, &node_version))
        .unwrap_or_else(nothing_recognisable)
}

/// The Node version a project asks for, as the generator wants it.
fn node_version_of(print: &Fingerprint) -> Option<String> {
    print.node_constraint.as_deref().and_then(|c| {
        // `.nvmrc` is often a bare major (`22`), which is what the generator
        // wants, so a major on its own is kept rather than rejected.
        let digits: String = c
            .trim()
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        (!digits.is_empty()).then(|| digits.trim_end_matches('.').to_string())
    })
}

/// A PHP answer.
fn php_detected(
    php_version: &Option<String>,
    framework: Option<&'static str>,
    doc: &str,
    confidence: Confidence,
    evidence: Vec<String>,
) -> Detected {
    Detected {
        framework,
        runtime: "php",
        server: None,
        document_root: Some(doc.to_string()),
        php_version: php_version.clone(),
        node_version: None,
        runtime_floor: None,
        lang_start: None,
        node_port: None,
        node_start: None,
        confidence,
        evidence,
    }
}

/// A lang runtime, with the three things a framework on top of one can add:
/// its name, the command that starts it, and the least its runtime may be.
/// The plain runtimes pass `None` for all three; a Go module's floor is
/// read off its own `go.mod` whichever way it was reached.
fn lang_detected(
    print: &Fingerprint,
    framework: Option<&'static str>,
    runtime: &'static str,
    start: Option<&str>,
    floor: Option<&str>,
    confidence: Confidence,
    evidence: &str,
) -> Detected {
    Detected {
        framework,
        runtime,
        server: None, // a lang runtime has no web server to choose
        document_root: None,
        php_version: None,
        node_version: None,
        runtime_floor: floor.map(str::to_string).or_else(|| {
            // Only a Go module has a directive to read, and only the Go
            // runtime can act on it; the other runtimes' floors are not
            // written anywhere this reads.
            (runtime == "go")
                .then(|| print.go_directive.clone())
                .flatten()
        }),
        lang_start: start.map(str::to_string),
        node_port: None,
        node_start: None,
        confidence,
        evidence: vec![evidence.to_string()],
    }
}

/// A Node answer.
fn node_detected(
    node_version: &Option<String>,
    framework: Option<&'static str>,
    port: u16,
    start: &str,
    confidence: Confidence,
    evidence: Vec<String>,
) -> Detected {
    Detected {
        framework,
        runtime: "node",
        server: None,
        document_root: None,
        php_version: None,
        node_version: node_version.clone(),
        runtime_floor: None,
        lang_start: None,
        node_port: Some(port),
        node_start: Some(start.to_string()),
        confidence,
        evidence,
    }
}

/// Distributions built on another framework.
fn php_distribution(print: &Fingerprint, php_version: &Option<String>) -> Option<Detected> {
    // These are asked *before* the framework they are built on, because they
    // carry its markers too. Statamic ships Laravel's `artisan`; PrestaShop
    // ships Symfony's `bin/console` and requires `symfony/*`. Measured: the
    // `statamic/cms` rule further down was unreachable — every real Statamic
    // site has an `artisan`, so the Laravel rule answered first and the
    // Statamic rule could only have fired on a repository that is not a
    // Statamic site. PrestaShop was answering as Symfony for the same reason.
    //
    // A more specific answer is not a nicety here. The document root differs
    // (`.` for PrestaShop, `public` for Symfony) and getting it wrong produces
    // a project that builds, starts, and serves a 404 — the failure with no
    // error attached that this whole module exists to avoid.
    for (package, name, root) in [("statamic/cms", "statamic", "public")] {
        if has(&print.composer_requires, package) {
            return Some(php_detected(
                php_version,
                Some(name),
                root,
                Confidence::Certain,
                vec!["composer.json".into()],
            ));
        }
    }

    // By the name rather than by a require: see `Fingerprint::composer_name`.
    for (package, name, root) in [("prestashop/prestashop", "prestashop", ".")] {
        if print.composer_name.as_deref() == Some(package) {
            return Some(php_detected(
                php_version,
                Some(name),
                root,
                Confidence::Certain,
                vec!["composer.json".into()],
            ));
        }
    }

    None
}

/// PHP frameworks, by a marker only they have.
fn php_framework_by_marker(print: &Fingerprint, php_version: &Option<String>) -> Option<Detected> {
    if print.artisan {
        return Some(php_detected(
            php_version,
            Some("laravel"),
            "public",
            Confidence::Certain,
            vec!["artisan".into()],
        ));
    }

    if print.wp_config || print.wp_includes {
        let mut evidence = Vec::new();
        if print.wp_config {
            evidence.push("wp-config.php".into());
        }
        if print.wp_includes {
            evidence.push("wp-includes/".into());
        }
        // WordPress serves from the directory it is installed in.
        return Some(php_detected(
            php_version,
            Some("wordpress"),
            ".",
            Confidence::Certain,
            evidence,
        ));
    }

    if print.bin_console
        && print
            .composer_requires
            .iter()
            .any(|r| r.starts_with("symfony/"))
    {
        return Some(php_detected(
            php_version,
            Some("symfony"),
            "public",
            Confidence::Certain,
            vec!["bin/console".into(), "composer.json".into()],
        ));
    }

    None
}

/// The lang runtimes, by markers only they have.
///
/// Placed after the PHP framework markers (which are absolute) and before
/// the generic composer/package heuristics, because a Go or Rust repository
/// never carries `artisan` but often carries a `package.json` for tooling —
/// scored generically, it would adopt as a node project that cannot start.
fn lang_runtime(print: &Fingerprint) -> Option<Detected> {
    // Deno first among the JavaScript runtimes, and before Go for the same
    // reason the whole block sits where it does: `deno.json` is Deno's import
    // map and nothing else reads it, so a repository carrying one has already
    // committed. Node would not resolve its imports at all.
    if print.deno_config {
        return Some(lang_detected(
            print,
            None,
            "deno",
            None,
            None,
            Confidence::Certain,
            "deno.json / deno.lock",
        ));
    }
    // Bun only when nothing says npm. A Bun project's `package.json` is a Node
    // project's `package.json`; the lockfile is the only difference, and a
    // repository holding both has been installed both ways. Guessing Bun there
    // would pick a runtime on the strength of whichever install ran last —
    // so it falls through to the node heuristics below, which is the answer
    // that was right before Bun was an option.
    if print.bun_lock && !print.npm_lock {
        return Some(lang_detected(
            print,
            None,
            "bun",
            None,
            None,
            Confidence::Certain,
            "bun.lock / bunfig.toml",
        ));
    }
    if print.go_mod {
        return Some(lang_detected(
            print,
            None,
            "go",
            None,
            None,
            Confidence::Certain,
            "go.mod",
        ));
    }
    // Loco before the plain Cargo.toml rule it would otherwise fall into. Its
    // binary is a CLI — `cargo run --release` with no arguments prints usage
    // and exits — so the start command is the `start` subcommand, bound where
    // Traefik can reach it and on the port the Rust runtime is given. No
    // floor: the Rust image floats on `rust:1`, newer than any crate's MSRV.
    if print.cargo_toml && has(&print.cargo_deps, "loco-rs") {
        return Some(lang_detected(
            print,
            Some("loco"),
            "rust",
            Some("cargo run --release -- start --binding 0.0.0.0 --port 8080"),
            None,
            Confidence::Certain,
            "Cargo.toml (loco-rs)",
        ));
    }
    if print.cargo_toml {
        return Some(lang_detected(
            print,
            None,
            "rust",
            None,
            None,
            Confidence::Certain,
            "Cargo.toml",
        ));
    }
    if print.gemfile {
        return Some(lang_detected(
            print,
            None,
            "ruby",
            None,
            None,
            Confidence::Certain,
            "Gemfile",
        ));
    }
    if print.manage_py {
        return Some(lang_detected(
            print,
            None,
            "python",
            None,
            None,
            Confidence::Certain,
            "manage.py",
        ));
    }
    // Masonite's `craft` is to it what `manage.py` is to Django: the runner
    // only that framework puts at the root. `craft serve` is its server, on
    // 127.0.0.1:8000 unless told otherwise, so both are told. Masonite 5
    // documents Python 3.10 as its least.
    if print.craft {
        return Some(lang_detected(
            print,
            Some("masonite"),
            "python",
            Some("python craft serve -b 0.0.0.0 -p 8000"),
            Some("3.10"),
            Confidence::Certain,
            "craft",
        ));
    }
    // Weaker than the Django marker: a composer.json beside it means a PHP
    // repo that happens to ship a Python tool, and PHP wins below.
    if print.python_deps && !print.composer_json {
        return Some(lang_detected(
            print,
            None,
            "python",
            None,
            None,
            Confidence::Likely,
            "requirements.txt / pyproject.toml",
        ));
    }

    None
}

/// PHP frameworks, by the package they require.
fn php_framework_by_package(print: &Fingerprint, php_version: &Option<String>) -> Option<Detected> {
    // (package, framework, the root that framework serves from).
    //
    // The third column used to be a shared `public` fallback, which is only
    // right for five of these. Magento serves from `pub/` and CakePHP from
    // `webroot/`; neither directory is called `public`, so the fallback named
    // a path that is not in the checkout — and it was reached, because
    // `document_root` finds nothing in either tree to go on. What the
    // directory says still wins: a Drupal 7 install serving from its own root
    // is answered by the `index.php` that is there, not by the convention the
    // current major follows.
    for (package, name, root) in [
        ("drupal/core", "drupal", "web"),
        ("magento/product-community-edition", "magento", "pub"),
        ("cakephp/cakephp", "cakephp", "webroot"),
        ("codeigniter4/framework", "codeigniter", "public"),
        ("slim/slim", "slim", "public"),
        ("yiisoft/yii2", "yii", "web"),
        ("typo3/cms-core", "typo3", "public"),
        ("laminas/laminas-mvc", "laminas", "public"),
    ] {
        if has(&print.composer_requires, package) {
            let doc = document_root(print).unwrap_or_else(|| root.to_string());
            return Some(php_detected(
                php_version,
                Some(name),
                &doc,
                Confidence::Certain,
                vec!["composer.json".into()],
            ));
        }
    }

    None
}

/// Node frameworks.
fn node_framework(print: &Fingerprint, node_version: &Option<String>) -> Option<Detected> {
    if print.package_json && !print.composer_json {
        // (package, framework, port, the least Node it documents). AdonisJS
        // sits above `vite`, which its starter kits carry as a dev dependency
        // and which would otherwise answer first.
        for (package, name, port, floor) in [
            ("next", "next", 3000u16, None),
            ("nuxt", "nuxt", 3000, None),
            ("@remix-run/dev", "remix", 3000, None),
            ("@sveltejs/kit", "sveltekit", 5173, None),
            ("astro", "astro", 4321, None),
            ("@nestjs/core", "nestjs", 3000, None),
            ("@adonisjs/core", "adonisjs", 3333, Some("24")),
            ("vite", "vite", 5173, None),
        ] {
            if has(&print.node_dependencies, package) {
                // AdonisJS's `start` script is `node bin/server.js`, the
                // production entry that exists only after `node ace build`;
                // its dev server is `dev`, like the frameworks that have no
                // `start` at all. Everything else keeps the rule: a `start`
                // script is what the author meant by "run this".
                let start = if has(&print.node_scripts, "start") && name != "adonisjs" {
                    "npm run start"
                } else {
                    "npm run dev"
                };
                let mut out = node_detected(
                    node_version,
                    Some(name),
                    port,
                    start,
                    Confidence::Certain,
                    vec!["package.json".into()],
                );
                out.runtime_floor = floor.map(str::to_string);
                return Some(out);
            }
        }
    }

    None
}

/// Generic shapes: a PHP or Node project with no framework to name.
fn generic_shape(
    print: &Fingerprint,
    php_version: &Option<String>,
    node_version: &Option<String>,
) -> Option<Detected> {
    if print.composer_json || print.index_php_root || print.index_php_public || print.public_dir {
        let doc = document_root(print).unwrap_or_else(|| "public".into());
        let mut evidence = Vec::new();
        if print.composer_json {
            evidence.push("composer.json".into());
        }
        if print.index_php_public {
            evidence.push("public/index.php".into());
        } else if print.index_php_root {
            evidence.push("index.php".into());
        }
        return Some(php_detected(
            php_version,
            None,
            &doc,
            Confidence::Likely,
            evidence,
        ));
    }

    if print.package_json {
        let start = if has(&print.node_scripts, "start") {
            "npm run start"
        } else {
            "npm run dev"
        };
        return Some(node_detected(
            node_version,
            None,
            3000,
            start,
            Confidence::Likely,
            vec!["package.json".into()],
        ));
    }

    None
}

fn nothing_recognisable() -> Detected {
    // Nothing recognisable. Reported as a guess with no evidence, so the form
    // shows defaults the user is expected to correct rather than an answer.
    Detected {
        framework: None,
        runtime: "php",
        server: None,
        document_root: Some("public".into()),
        php_version: None,
        node_version: None,
        runtime_floor: None,
        lang_start: None,
        node_port: None,
        node_start: None,
        confidence: Confidence::Guess,
        evidence: Vec::new(),
    }
}

/// Is `a` an older version line than `b`, comparing dotted numeric parts
/// (`8.2` < `8.10`, `1.9` < `1.25`)? A string comparison says the opposite
/// of both, which is why this exists. Anything non-numeric compares as zero
/// and a missing part as zero, so `1.25` and `1.25.0` are equal.
pub fn version_lt(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim()
            .split('.')
            .map(|p| p.trim().parse::<u64>().unwrap_or(0))
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    let len = a.len().max(b.len());
    for i in 0..len {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x < y;
        }
    }
    false
}

/// The crate names under `[dependencies]` in a `Cargo.toml`, and nothing from
/// `[dev-dependencies]`: a framework is what the binary links, and a crate
/// that only the tests pull in is not what the project runs on.
pub fn cargo_dependencies(cargo_toml: &str) -> Vec<String> {
    cargo_toml
        .parse::<toml_edit::DocumentMut>()
        .ok()
        .and_then(|doc| {
            doc.get("dependencies")
                .and_then(|d| d.as_table())
                .map(|table| table.iter().map(|(k, _)| k.to_string()).collect())
        })
        .unwrap_or_default()
}

/// The `go` directive of a `go.mod`, as `major.minor`.
///
/// `go 1.25.0` is what `go mod init` writes since 1.21 and `go 1.23` what
/// older files carry; both are read as a two-part floor because that is what
/// the `golang` image tags are. A `toolchain` line is deliberately ignored —
/// it names what the author last built with, not what the module needs.
pub fn go_directive(go_mod: &str) -> Option<String> {
    go_mod
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("go ").map(str::trim))
        .and_then(first_version)
}

// ------------------------------------------------------------------- I/O

#[derive(Deserialize)]
struct ComposerJson {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    require: std::collections::BTreeMap<String, String>,
    #[serde(default, rename = "require-dev")]
    require_dev: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct PackageJson {
    #[serde(default)]
    dependencies: std::collections::BTreeMap<String, String>,
    #[serde(default, rename = "devDependencies")]
    dev_dependencies: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    scripts: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    engines: std::collections::BTreeMap<String, String>,
}

// -------------------------------------------------- services from the .env

/// One reason a service was inferred: the `.env` key that said so.
///
/// The **key**, never the value. This function reads somebody's project `.env`,
/// which is where their production-shaped credentials sit, and the answer is
/// shown on screen and travels into a manifest. A value in here would be a
/// password in a UI nobody expected to hold one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHint {
    pub service: String,
    pub key: String,
}

/// A project's own `.env`, as `KEY=VALUE` pairs.
///
/// Not [`crate::config::Env::parse`], deliberately: that one merges StackVo's
/// own embedded defaults over the file, which is right for the workspace `.env`
/// and completely wrong here — it would report `SERVICE_MYSQL_ENABLE` as
/// something a Laravel project had asked for.
fn env_pairs(text: &str) -> Vec<(String, String)> {
    crate::config::assignments(text)
        .map(|(k, v)| {
            (
                k.to_ascii_uppercase(),
                v.trim_matches(['"', '\'']).to_ascii_lowercase(),
            )
        })
        .collect()
}

/// Does this host name point somewhere other than the machine itself?
///
/// The distinction that makes `REDIS_HOST` evidence or noise. Laravel's own
/// `.env.example` ships `REDIS_HOST=127.0.0.1` in **every** project, whether or
/// not Redis is used, so treating the key's presence as a declaration would put
/// Redis in the manifest of every Laravel application ever cloned. A host that
/// names something else was typed by somebody.
fn names_another_host(value: &str) -> bool {
    !value.is_empty() && !matches!(value, "127.0.0.1" | "localhost" | "::1" | "0.0.0.0")
}

/// The services a project's `.env` implies, with the key that implied each.
///
/// Modelled on Herd's `herd init`, which reads the project's `.env` and guesses
/// — and the guesses are only useful if they are conservative. Two kinds of
/// evidence count:
///
/// * a **driver** key whose value names a service (`DB_CONNECTION=pgsql`,
///   `SCOUT_DRIVER=meilisearch`). Somebody chose that value;
/// * a **host** key pointing at something that is not this machine
///   (`REDIS_HOST=redis`), because the boilerplate default is localhost.
///
/// Everything produced is checked against the catalog before it is returned, so
/// a rule cannot invent an id that has no template — the failure CONFLICTS.md
/// C-09 records, arrived at from a new direction.
pub fn services_from_env(text: &str) -> Vec<ServiceHint> {
    // (key, value → service). A value of "" matches any non-empty value.
    const DRIVERS: &[(&str, &[(&str, &str)])] = &[
        (
            "DB_CONNECTION",
            &[
                ("mysql", "mysql"),
                ("mariadb", "mariadb"),
                ("pgsql", "postgres"),
                ("postgres", "postgres"),
                ("postgresql", "postgres"),
                ("mongodb", "mongo"),
                // Laravel's driver name for SQL Server, and the reason the
                // catalogue grew one: the PHP extension list has offered
                // `sqlsrv` and `pdo_sqlsrv` since the beginning with nothing
                // in the catalogue to connect them to. A project that had
                // already chosen it was read as declaring no database at all.
                ("sqlsrv", "mssql"),
            ],
        ),
        (
            "CACHE_STORE",
            &[("redis", "redis"), ("memcached", "memcached")],
        ),
        (
            "CACHE_DRIVER",
            &[("redis", "redis"), ("memcached", "memcached")],
        ),
        (
            "SESSION_DRIVER",
            &[("redis", "redis"), ("memcached", "memcached")],
        ),
        (
            "QUEUE_CONNECTION",
            &[
                ("redis", "redis"),
                ("rabbitmq", "rabbitmq"),
                // One of the five drivers Laravel ships with. This key was
                // already being read and this value was the one it could not
                // match — the rule existed, the service did not.
                ("beanstalkd", "beanstalkd"),
            ],
        ),
        (
            "SCOUT_DRIVER",
            &[
                ("meilisearch", "meilisearch"),
                ("typesense", "typesense"),
                ("elasticsearch", "elasticsearch"),
                ("elastic", "elasticsearch"),
            ],
        ),
        // s3 is the API, not the implementation: MinIO is what serves it here.
        ("FILESYSTEM_DISK", &[("s3", "minio"), ("minio", "minio")]),
        ("FILESYSTEM_DRIVER", &[("s3", "minio"), ("minio", "minio")]),
    ];

    // (key, service) — counted only when the value names another host.
    const HOSTS: &[(&str, &str)] = &[
        ("REDIS_HOST", "redis"),
        ("MEMCACHED_HOST", "memcached"),
        ("RABBITMQ_HOST", "rabbitmq"),
        ("ELASTICSEARCH_HOST", "elasticsearch"),
        ("MEILISEARCH_HOST", "meilisearch"),
        ("TYPESENSE_HOST", "typesense"),
        ("AWS_ENDPOINT", "minio"),
        ("MONGODB_URI", "mongo"),
    ];

    let pairs = env_pairs(text);
    let mut out: Vec<ServiceHint> = Vec::new();

    let add = |service: &str, key: &str, out: &mut Vec<ServiceHint>| {
        // Catalogue first, vocabulary second — a hint for a service this
        // machine can actually install is a hint worth making.
        if !crate::market::is_known_service(service) {
            return;
        }
        if out.iter().any(|h| h.service == service) {
            return;
        }
        out.push(ServiceHint {
            service: service.to_string(),
            key: key.to_string(),
        });
    };

    for (key, value) in &pairs {
        for (driver, mapping) in DRIVERS {
            if key != driver {
                continue;
            }
            for (needle, service) in *mapping {
                if value == needle {
                    add(service, key, &mut out);
                }
            }
        }

        for (host, service) in HOSTS {
            if key == host && names_another_host(value) {
                add(service, key, &mut out);
            }
        }
    }

    // The mail catcher is its own rule: `MAIL_MAILER=smtp` is true of every
    // project that sends mail and says nothing about *what* receives it, so the
    // host is what decides — and it decides between two services that both
    // exist in the catalog.
    for (key, value) in &pairs {
        if key != "MAIL_HOST" {
            continue;
        }
        if value.contains("mailpit") {
            add("mailpit", key, &mut out);
        } else if value.contains("mailhog") {
            add("mailhog", key, &mut out);
        }
    }

    out.sort_by(|a, b| a.service.cmp(&b.service));
    out
}

/// The same, read off disk. `.env` first, then `.env.example` — a fresh clone
/// has only the second, and it is exactly the file that describes what the
/// project expects rather than what one developer happens to have configured.
pub fn services_of(dir: &Path) -> Vec<ServiceHint> {
    for name in [".env", ".env.example"] {
        if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
            let found = services_from_env(&text);
            if !found.is_empty() {
                return found;
            }
        }
    }
    Vec::new()
}

/// Read the markers off disk. Anything unreadable is simply absent — a
/// malformed `composer.json` should narrow the answer, not fail the scan.
pub fn fingerprint(dir: &Path) -> Fingerprint {
    let mut print = Fingerprint {
        artisan: dir.join("artisan").is_file(),
        composer_json: dir.join("composer.json").is_file(),
        package_json: dir.join("package.json").is_file(),
        bin_console: dir.join("bin").join("console").is_file(),
        wp_config: dir.join("wp-config.php").is_file()
            || dir.join("wp-config-sample.php").is_file(),
        wp_includes: dir.join("wp-includes").is_dir(),
        index_php_root: dir.join("index.php").is_file(),
        index_php_public: dir.join("public").join("index.php").is_file(),
        public_dir: dir.join("public").is_dir(),
        web_dir: dir.join("web").is_dir(),
        html_dir: dir.join("html").is_dir(),
        go_mod: dir.join("go.mod").is_file(),
        cargo_toml: dir.join("Cargo.toml").is_file(),
        craft: dir.join("craft").is_file(),
        gemfile: dir.join("Gemfile").is_file(),
        bin_rails: dir.join("bin").join("rails").is_file(),
        manage_py: dir.join("manage.py").is_file(),
        python_deps: dir.join("requirements.txt").is_file() || dir.join("pyproject.toml").is_file(),
        deno_config: dir.join("deno.json").is_file()
            || dir.join("deno.jsonc").is_file()
            || dir.join("deno.lock").is_file(),
        // `bun.lockb` is the binary lockfile Bun wrote before 1.2; `bun.lock`
        // is the text one it writes now. Both are still on disk in the wild.
        bun_lock: dir.join("bun.lock").is_file()
            || dir.join("bun.lockb").is_file()
            || dir.join("bunfig.toml").is_file(),
        // Packages rather than frameworks, for `quickcmd`'s four checking rows.
        // Read as the path the package installs into rather than out of
        // `composer.lock`, because this struct is a set of file markers and a
        // lock file reader here would be a second answer to a question
        // `deps.rs` already answers.
        pint: dir.join("vendor/bin/pint").is_file(),
        wayfinder: dir.join("vendor/laravel/wayfinder").is_dir(),
        boost: dir.join("vendor/laravel/boost").is_dir(),
        npm_lock: dir.join("package-lock.json").is_file()
            || dir.join("yarn.lock").is_file()
            || dir.join("pnpm-lock.yaml").is_file(),
        ..Default::default()
    };

    if let Ok(text) = std::fs::read_to_string(dir.join("composer.json")) {
        if let Ok(composer) = serde_json::from_str::<ComposerJson>(&text) {
            print.composer_name = composer.name;
            print.php_constraint = composer.require.get("php").cloned();
            print.composer_requires = composer
                .require
                .keys()
                .chain(composer.require_dev.keys())
                .cloned()
                .collect();
        }
    }

    if let Ok(text) = std::fs::read_to_string(dir.join("package.json")) {
        if let Ok(package) = serde_json::from_str::<PackageJson>(&text) {
            print.node_dependencies = package
                .dependencies
                .keys()
                .chain(package.dev_dependencies.keys())
                .cloned()
                .collect();
            print.node_scripts = package.scripts.keys().cloned().collect();
            print.node_constraint = package.engines.get("node").cloned();
        }
    }

    if print.go_mod {
        if let Ok(text) = std::fs::read_to_string(dir.join("go.mod")) {
            print.go_directive = go_directive(&text);
        }
    }

    // Only the dependency names; a malformed manifest narrows the answer to
    // "a Rust project" rather than failing the scan, like composer.json.
    if print.cargo_toml {
        if let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) {
            print.cargo_deps = cargo_dependencies(&text);
        }
    }

    // `.nvmrc` wins: it is the file a developer edits to change the version,
    // whereas `engines` is usually a floor nobody revisits.
    if let Ok(text) = std::fs::read_to_string(dir.join(".nvmrc")) {
        let trimmed = text.trim().to_string();
        if !trimmed.is_empty() {
            print.node_constraint = Some(trimmed);
        }
    }

    print
}

pub fn detect(dir: &Path) -> Detected {
    infer(&fingerprint(dir))
}

/// A directory under `projects/` that StackVo is not managing yet.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adoptable {
    pub name: String,
    pub path: String,
    pub detected: Detected,
    /// False for a directory with nothing in it — there is nothing to adopt.
    pub has_files: bool,
    /// A `docker-compose.yml` beside the project, if it has one.
    ///
    /// Reported here so the list can offer to read it, and *only* reported —
    /// resolving it costs a `docker compose config` per project, which is not
    /// something to spend on a page that loads on every visit.
    pub compose_file: Option<String>,
}

/// The names Compose itself looks for, in its own precedence order.
const COMPOSE_NAMES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// The compose file a directory has, if any.
pub fn compose_file(dir: &Path) -> Option<std::path::PathBuf> {
    COMPOSE_NAMES
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Does this directory hold anything worth adopting?
///
/// Dotfiles do not count as contents. On the checkout this was written
/// against, an empty directory held one `.DS_Store` and would otherwise have
/// been offered for adoption as if it had code in it.
///
/// Public because `project_adopt_many` asks the same question: the single
/// adoption is a folder somebody picked out by name, the batch is everything
/// under the parked directory, and an empty one there is not a choice anybody
/// made. A second copy of the dotfile rule would be a second thing to be wrong
/// about.
pub fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .any(|e| !e.file_name().to_string_lossy().starts_with('.'))
        })
        .unwrap_or(false)
}

/// Every directory under `projects/` with no `stackvo.json`.
pub fn adoptable(root: &Path) -> Vec<Adoptable> {
    let mut out = Vec::new();
    let Some(projects) = crate::workspace::projects_root(root) else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return out;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // Dotfiles are not projects; `.DS_Store` directories and `.git` show up
        // here on a real machine.
        if name.starts_with('.') || path.join("stackvo.json").is_file() {
            continue;
        }

        let has_files = has_files(&path);

        out.push(Adoptable {
            name: name.to_string(),
            path: path.display().to_string(),
            detected: detect(&path),
            has_files,
            compose_file: compose_file(&path).map(|p| p.display().to_string()),
        });
    }

    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Turn a detection into a manifest the schema accepts.
/// Turn a detected folder into a manifest.
///
/// ## Why this takes an `Env`
///
/// It did not, and that was not a decision — it was the reason three settings
/// were ignored. A folder adopted here got `"8.4"` for PHP and `"nginx"` for the
/// server no matter what **Settings → Defaults** said, while the same person
/// creating the same project from the wizard got what they had chosen. Two
/// routes to "a new project", two answers, and nothing on either screen
/// explaining the difference. The signature was the whole cause: with no `Env`
/// there was nothing to read, so a literal was the only thing left to write.
///
/// All three call sites already hold `root`, so this cost them a load each.
///
/// `detected.server` is gone from here for the same reason and one more: it is
/// `"nginx"` at every one of the four places `detect.rs` sets it, so it was
/// never a detection — it was this setting, spelled somewhere it could not be
/// changed.
///
/// ## The domain, and a note that was out of date
///
/// `env.schema.json` said of `DEFAULT_TLD_SUFFIX`: *"Project domains do NOT use
/// it — those are written literally into stackvo.json"*. That was true once and
/// has not been since `formToSpec` started taking the suffix as an argument;
/// `src/lib/manifest.js` records why, and says the literal `.loc` it replaced
/// "is not what the stack is configured with", so a project created without a
/// typed domain "got an address that nothing served".
///
/// The wizard was fixed. This was not, and the two drifted apart into different
/// *hostnames* rather than different defaults: the wizard produced
/// `shop.stackvo.loc` and adoption produced `shop.loc`. Only one of those has a
/// router, a certificate and a hosts entry. Reading the suffix here is what
/// makes the two routes agree, and `certs::suffix` is the reader the rest of
/// the app already uses — including the certificate that has to cover whatever
/// this writes.
/// The hostname a project gets when nobody typed one.
///
/// `<name>.<suffix>` for a plain name: `shop` under `stackvo.loc` is
/// `shop.stackvo.loc`, and the wizard's first suggestion is the same string
/// (`defaultDomain` in `src/lib/manifest.js` is this function's twin — the two
/// routes to a project must keep producing one answer).
///
/// A dotted name is already a hostname missing only its TLD. A park that Herd,
/// Valet or a hand-written vhost served names its folders after their sites —
/// `api.showtv`, `localnews.parser` — and hanging the whole suffix under one of
/// those gave `api.showtv.stackvo.loc`: a fourth label nobody chose, under a
/// wildcard that reaches exactly one (`*.stackvo.loc` covers `api.stackvo.loc`
/// and not `api.showtv.stackvo.loc`, see `certs::san_covers`), beside siblings
/// the same person had created by hand as `api.showtv.loc`. "Adopt all" over
/// such a park wrote fourteen of them in one press. So a dotted name keeps the
/// labels it has and takes only the suffix's last one: `api.showtv.loc`.
pub(crate) fn default_domain(name: &str, suffix: &str) -> String {
    if name.contains('.') {
        let tld = suffix.rsplit('.').next().unwrap_or(suffix);
        format!("{name}.{tld}")
    } else {
        format!("{name}.{suffix}")
    }
}

pub(crate) fn detected_spec(
    name: &str,
    detected: &Detected,
    env: &crate::config::Env,
    suffix: &str,
) -> serde_json::Value {
    let mut spec = serde_json::json!({
        "name": name,
        "domain": default_domain(name, suffix),
        "runtime": detected.runtime,
    });

    if detected.runtime == "node" {
        // What the folder says beats the setting — a `package.json` naming a
        // version is a declaration, and the setting is only the answer for a
        // folder that made none. A floor the framework documents (AdonisJS:
        // Node 24) raises that answer and never lowers it.
        let version = detected.node_version.clone().unwrap_or_else(|| {
            let setting = env
                .get("SUPPORTED_LANGUAGES_NODEJS_DEFAULT")
                .map(str::to_string)
                .unwrap_or_else(|| "24".into());
            match detected.runtime_floor.as_deref() {
                Some(floor) if version_lt(&setting, floor) => floor.to_string(),
                _ => setting,
            }
        });
        spec["node"] = serde_json::json!({
            "version": version,
            "install": "npm install",
            "start": detected.node_start.clone().unwrap_or_else(|| "npm run dev".into()),
            "port": detected.node_port.unwrap_or(3000),
        });
    } else if let Some(defaults) = crate::manifest::lang_defaults(detected.runtime) {
        // The ecosystem defaults, written out so the adopted manifest is
        // explicit about what it will run rather than relying on the reader
        // knowing them.
        //
        // The version is the setting's default — unless the module's own
        // `go` directive asks for more, in which case the directive wins. The
        // other way round from PHP, where a `composer.json` constraint is
        // read *as* the version: a `go` directive is a floor by definition
        // and newer Go compiles older modules, so the higher of the two is
        // always right. Goravel 1.18 writes `go 1.25.0`; a workspace whose
        // setting still says 1.23 would otherwise build it on a toolchain
        // that has to download the one it needs on every image build.
        //
        // "The setting" is the workspace's, read the same way the PHP and node
        // branches read theirs: `lang_defaults` quotes the *compiled* table,
        // and a `.env` that moved `SUPPORTED_LANGUAGES_GO_DEFAULT` is a
        // decision this must not read past. Only the three runtimes whose
        // table default is their real default take it from here; Rust, Bun
        // and Deno keep the literals `lang_defaults` explains beside them.
        let key = match detected.runtime {
            "python" => Some("SUPPORTED_LANGUAGES_PYTHON_DEFAULT"),
            "go" => Some("SUPPORTED_LANGUAGES_GO_DEFAULT"),
            "ruby" => Some("SUPPORTED_LANGUAGES_RUBY_DEFAULT"),
            _ => None,
        };
        let setting = key
            .and_then(|key| env.get(key))
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim().to_string())
            .unwrap_or(defaults.version);
        let version = match detected.runtime_floor.as_deref() {
            Some(floor) if version_lt(&setting, floor) => floor.to_string(),
            _ => setting,
        };
        let mut block = serde_json::Map::new();
        block.insert("version".into(), serde_json::json!(version));
        if let Some(install) = defaults.install {
            block.insert("install".into(), serde_json::json!(install));
        }
        if let Some(build) = defaults.build {
            block.insert("build".into(), serde_json::json!(build));
        }
        // A framework's own start command over the ecosystem's: Masonite is
        // served by `craft`, Loco by its binary's `start` subcommand, and the
        // defaults would run nothing (no `main.py`) or print usage.
        let start = detected.lang_start.clone().unwrap_or(defaults.start);
        block.insert("start".into(), serde_json::json!(start));
        block.insert("port".into(), serde_json::json!(defaults.port));
        spec[detected.runtime] = serde_json::Value::Object(block);
    } else {
        // Detection first, the setting second — the same order as the version
        // fields below, and the opposite of what this used to do. `detected.server`
        // is `None` unless something actually said so (DDEV's `webserver_type`
        // is the one that does), and reading the setting first meant importing
        // a DDEV project configured for Apache as whatever the setting named,
        // with the evidence recorded and ignored.
        spec["server"] = serde_json::json!(detected
            .server
            .map(str::to_string)
            .unwrap_or_else(|| env.default_server()));
        spec["document_root"] = serde_json::json!(detected
            .document_root
            .clone()
            .unwrap_or_else(|| "public".into()));
        spec["php"] = serde_json::json!({
            // Same order as node above: a version the folder declares wins, and
            // the setting answers for one that declares nothing.
            "version": detected
                .php_version
                .clone()
                .or_else(|| env.get("SUPPORTED_LANGUAGES_PHP_DEFAULT").map(str::to_string))
                .unwrap_or_else(|| "8.4".into()),
        });
    }

    spec
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `package.json` whose only interesting fact is one dependency.
    fn node_print(package: &str) -> Fingerprint {
        Fingerprint {
            package_json: true,
            node_dependencies: s(&[package]),
            node_scripts: s(&["dev", "build"]),
            ..Default::default()
        }
    }

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_lang_runtimes_are_recognised_by_their_exclusive_markers() {
        for (field, runtime) in [
            ("go_mod", "go"),
            ("cargo_toml", "rust"),
            ("gemfile", "ruby"),
            ("manage_py", "python"),
        ] {
            let mut print = Fingerprint {
                // A package.json for tooling must not drag the repo to node.
                package_json: true,
                node_dependencies: s(&["esbuild"]),
                ..Default::default()
            };
            match field {
                "go_mod" => print.go_mod = true,
                "cargo_toml" => print.cargo_toml = true,
                "gemfile" => print.gemfile = true,
                _ => print.manage_py = true,
            }
            let d = infer(&print);
            assert_eq!(d.runtime, runtime, "{field}");
            assert_eq!(d.confidence, Confidence::Certain);
        }
    }

    /// Deno's marker is exclusive; Bun's is not, and the difference is the
    /// whole of what these two cover.
    ///
    /// A repository with `deno.json` has committed — nothing else reads it, and
    /// Node would not resolve its imports at all. A repository with a Bun
    /// lockfile has a `package.json` that is indistinguishable from a Node
    /// project's, so the lockfile is the only evidence, and it stops being
    /// evidence the moment an npm-family lockfile sits beside it.
    #[test]
    fn deno_is_certain_from_its_own_manifest() {
        let print = Fingerprint {
            deno_config: true,
            // Deno 2 reads package.json too, so its presence proves nothing.
            package_json: true,
            node_dependencies: s(&["oak"]),
            ..Default::default()
        };
        let d = infer(&print);
        assert_eq!(d.runtime, "deno");
        assert_eq!(d.confidence, Confidence::Certain);
    }

    #[test]
    fn bun_wins_on_its_lockfile_and_yields_when_npm_also_installed() {
        let bun_only = Fingerprint {
            bun_lock: true,
            package_json: true,
            node_scripts: s(&["start"]),
            ..Default::default()
        };
        assert_eq!(infer(&bun_only).runtime, "bun");

        // Installed both ways. Picking Bun here would be picking a runtime on
        // the strength of whichever install happened to run last, so it falls
        // through to the node heuristics — the answer that was right before Bun
        // was an option.
        let both = Fingerprint {
            bun_lock: true,
            npm_lock: true,
            package_json: true,
            node_scripts: s(&["start"]),
            ..Default::default()
        };
        assert_eq!(infer(&both).runtime, "node");
    }

    #[test]
    fn a_requirements_txt_beside_a_composer_json_stays_php() {
        // A PHP repo shipping a Python tool is a PHP repo; the weaker Python
        // marker only wins when nothing PHP-shaped is present.
        let php_repo = Fingerprint {
            python_deps: true,
            composer_json: true,
            index_php_public: true,
            public_dir: true,
            ..Default::default()
        };
        assert_eq!(infer(&php_repo).runtime, "php");

        let python_repo = Fingerprint {
            python_deps: true,
            ..Default::default()
        };
        let d = infer(&python_repo);
        assert_eq!(d.runtime, "python");
        assert_eq!(d.confidence, Confidence::Likely);
    }

    #[test]
    fn an_artisan_file_outranks_every_lang_marker() {
        // Laravel repos can carry a Gemfile (fastlane) or requirements.txt;
        // the framework marker is absolute.
        let print = Fingerprint {
            artisan: true,
            gemfile: true,
            python_deps: true,
            ..Default::default()
        };
        assert_eq!(infer(&print).runtime, "php");
    }

    #[test]
    fn laravel_is_recognised_by_its_artisan_file() {
        let print = Fingerprint {
            artisan: true,
            composer_json: true,
            package_json: true,
            public_dir: true,
            index_php_public: true,
            composer_requires: s(&["laravel/framework", "php"]),
            php_constraint: Some("^8.2".into()),
            ..Default::default()
        };

        let out = infer(&print);
        assert_eq!(out.framework, Some("laravel"));
        assert_eq!(out.runtime, "php");
        assert_eq!(out.document_root.as_deref(), Some("public"));
        assert_eq!(out.php_version.as_deref(), Some("8.2"));
        assert_eq!(out.confidence, Confidence::Certain);
        assert_eq!(out.evidence, s(&["artisan"]));
    }

    /// The ordering bug this guards: a Laravel repository has a `package.json`
    /// for its front-end assets. Deciding on whichever manifest is noticed
    /// first turns a PHP application into a Node one, and the result builds.
    #[test]
    fn a_php_frameworks_front_end_assets_do_not_make_it_a_node_project() {
        let print = Fingerprint {
            artisan: true,
            composer_json: true,
            package_json: true,
            node_dependencies: s(&["vite", "axios"]),
            ..Default::default()
        };
        assert_eq!(infer(&print).runtime, "php");
    }

    /// WordPress serves from the directory it is installed in. Leaving this to
    /// the `public` default produces a project that builds, starts, and serves
    /// nothing — with no error anywhere to say why.
    #[test]
    fn wordpress_serves_from_the_project_root() {
        let print = Fingerprint {
            wp_config: true,
            wp_includes: true,
            index_php_root: true,
            ..Default::default()
        };

        let out = infer(&print);
        assert_eq!(out.framework, Some("wordpress"));
        assert_eq!(out.document_root.as_deref(), Some("."));
        assert!(out.evidence.contains(&"wp-config.php".to_string()));
    }

    /// A stock WordPress download ships `wp-config-sample.php` and no
    /// `wp-config.php` until it is installed, which is exactly when someone is
    /// setting the site up in StackVo.
    #[test]
    fn an_uninstalled_wordpress_is_still_wordpress() {
        let print = Fingerprint {
            wp_includes: true,
            ..Default::default()
        };
        assert_eq!(infer(&print).framework, Some("wordpress"));
    }

    #[test]
    fn symfony_needs_both_the_console_and_a_symfony_package() {
        let symfony = Fingerprint {
            bin_console: true,
            composer_json: true,
            composer_requires: s(&["symfony/framework-bundle"]),
            index_php_public: true,
            ..Default::default()
        };
        assert_eq!(infer(&symfony).framework, Some("symfony"));

        // `bin/console` alone is a convention plenty of projects borrow.
        let borrowed = Fingerprint {
            bin_console: true,
            composer_json: true,
            composer_requires: s(&["monolog/monolog"]),
            ..Default::default()
        };
        assert_eq!(infer(&borrowed).framework, None);
        assert_eq!(infer(&borrowed).runtime, "php");
    }

    #[test]
    fn node_frameworks_carry_their_own_dev_server_port() {
        for (package, name, port) in [
            ("next", "next", 3000u16),
            ("@sveltejs/kit", "sveltekit", 5173),
            ("astro", "astro", 4321),
        ] {
            let print = Fingerprint {
                package_json: true,
                node_dependencies: s(&[package]),
                node_scripts: s(&["dev", "build"]),
                ..Default::default()
            };
            let out = infer(&print);
            assert_eq!(out.framework, Some(name));
            assert_eq!(out.runtime, "node");
            assert_eq!(out.node_port, Some(port));
            assert_eq!(out.node_start.as_deref(), Some("npm run dev"));
        }
    }

    #[test]
    fn a_start_script_is_preferred_over_dev_when_present() {
        let print = Fingerprint {
            package_json: true,
            node_dependencies: s(&["next"]),
            node_scripts: s(&["dev", "start"]),
            ..Default::default()
        };
        assert_eq!(infer(&print).node_start.as_deref(), Some("npm run start"));
    }

    #[test]
    fn plain_php_in_the_root_is_served_from_the_root() {
        let print = Fingerprint {
            index_php_root: true,
            ..Default::default()
        };
        let out = infer(&print);
        assert_eq!(out.runtime, "php");
        assert_eq!(out.document_root.as_deref(), Some("."));
        assert_eq!(out.confidence, Confidence::Likely);
    }

    #[test]
    fn a_public_index_wins_over_a_root_one() {
        let print = Fingerprint {
            index_php_root: true,
            index_php_public: true,
            public_dir: true,
            ..Default::default()
        };
        assert_eq!(infer(&print).document_root.as_deref(), Some("public"));
    }

    /// An empty folder gets defaults and says so. Reporting `Likely` here would
    /// present a guess as an answer in the one case where there is no evidence
    /// at all.
    #[test]
    fn nothing_recognisable_is_reported_as_a_guess() {
        let out = infer(&Fingerprint::default());
        assert_eq!(out.confidence, Confidence::Guess);
        assert!(out.evidence.is_empty());
        assert_eq!(out.runtime, "php");
        assert_eq!(out.document_root.as_deref(), Some("public"));
    }

    #[test]
    fn php_constraints_yield_a_major_minor_or_nothing() {
        assert_eq!(first_version("^8.2").as_deref(), Some("8.2"));
        assert_eq!(first_version(">=8.1 <9.0").as_deref(), Some("8.1"));
        assert_eq!(first_version("~8.3.0").as_deref(), Some("8.3"));
        // A bare major is not a version StackVo can pin to an image.
        assert_eq!(first_version("^8"), None);
        assert_eq!(first_version("*"), None);
        assert_eq!(first_version(""), None);
    }

    #[test]
    fn versions_compare_numerically_not_lexically() {
        assert!(version_lt("8.2", "8.10"));
        assert!(version_lt("1.9", "1.25"));
        assert!(version_lt("1.23", "1.25"));
        assert!(!version_lt("1.27", "1.25"));
        assert!(!version_lt("1.25", "1.25.0"));
        assert!(!version_lt("1.25.0", "1.25"));
        assert!(!version_lt("8.4", "8.2"));
    }

    #[test]
    fn the_go_directive_is_read_as_a_two_part_floor() {
        // What `go mod init` writes today, what older files carry, and what
        // must be ignored: a toolchain line names a build, not a need.
        assert_eq!(
            go_directive("module goravel\n\ngo 1.25.0\n\ntoolchain go1.27.2\n").as_deref(),
            Some("1.25")
        );
        assert_eq!(
            go_directive("module app\n\ngo 1.23\n").as_deref(),
            Some("1.23")
        );
        assert_eq!(go_directive("module app\n"), None);
        // `godebug` and friends start with `go` too and are not the directive.
        assert_eq!(go_directive("module app\n\ngodebug x=1\n"), None);
    }

    #[test]
    fn a_go_module_carries_its_directive_and_nothing_else_does() {
        let print = Fingerprint {
            go_mod: true,
            go_directive: Some("1.25".into()),
            ..Default::default()
        };
        assert_eq!(infer(&print).runtime_floor.as_deref(), Some("1.25"));

        // The same field on a non-Go fingerprint is noise and stays unread.
        let print = Fingerprint {
            cargo_toml: true,
            go_directive: Some("1.25".into()),
            ..Default::default()
        };
        assert_eq!(infer(&print).runtime_floor, None);
    }

    /// The three frameworks on lang runtimes, each with the one thing the
    /// runtime's default would get wrong about it.
    #[test]
    fn frameworks_on_lang_runtimes_bring_their_start_command_and_floor() {
        // Loco: the binary is a CLI, so `cargo run --release` alone prints
        // usage. Bound to all interfaces on the Rust runtime's port.
        let loco = Fingerprint {
            cargo_toml: true,
            cargo_deps: s(&["loco-rs", "tokio", "serde"]),
            ..Default::default()
        };
        let out = infer(&loco);
        assert_eq!(out.framework, Some("loco"));
        assert_eq!(out.runtime, "rust");
        assert_eq!(
            out.lang_start.as_deref(),
            Some("cargo run --release -- start --binding 0.0.0.0 --port 8080")
        );
        assert_eq!(out.runtime_floor, None, "rust floats on its major tag");

        // Any other crate is still just a Rust project.
        let rocket = Fingerprint {
            cargo_toml: true,
            cargo_deps: s(&["rocket"]),
            ..Default::default()
        };
        assert_eq!(infer(&rocket).framework, None);
        assert_eq!(infer(&rocket).lang_start, None);

        // Masonite: `craft serve`, told to bind and which port; Python 3.10.
        let masonite = Fingerprint {
            craft: true,
            python_deps: true,
            ..Default::default()
        };
        let out = infer(&masonite);
        assert_eq!(out.framework, Some("masonite"));
        assert_eq!(out.runtime, "python");
        assert_eq!(
            out.lang_start.as_deref(),
            Some("python craft serve -b 0.0.0.0 -p 8000")
        );
        assert_eq!(out.runtime_floor.as_deref(), Some("3.10"));

        // AdonisJS: the kit has a `start` script and it is the production
        // entry, so the dev server is still the answer; Node 24 at least.
        let mut adonis = node_print("@adonisjs/core");
        adonis.node_dependencies.push("vite".into());
        adonis.node_scripts.push("start".into());
        let out = infer(&adonis);
        assert_eq!(out.framework, Some("adonisjs"));
        assert_eq!(out.node_port, Some(3333));
        assert_eq!(out.node_start.as_deref(), Some("npm run dev"));
        assert_eq!(out.runtime_floor.as_deref(), Some("24"));
    }

    #[test]
    fn cargo_dependencies_are_read_from_the_dependencies_table_only() {
        let toml = r#"
[package]
name = "app"

[dependencies]
loco-rs = { version = "1" }
serde = "1"

[dev-dependencies]
insta = "1"
"#;
        assert_eq!(cargo_dependencies(toml), s(&["loco-rs", "serde"]));
        assert!(cargo_dependencies("not = toml = at all").is_empty());
    }

    #[test]
    fn a_bare_nvmrc_major_is_kept() {
        let print = Fingerprint {
            package_json: true,
            node_dependencies: s(&["next"]),
            node_constraint: Some("22".into()),
            ..Default::default()
        };
        assert_eq!(infer(&print).node_version.as_deref(), Some("22"));

        let with_v = Fingerprint {
            node_constraint: Some("v20.11.1".into()),
            package_json: true,
            ..Default::default()
        };
        assert_eq!(infer(&with_v).node_version.as_deref(), Some("20.11.1"));
    }

    // ------------------------------------------------ services from the .env

    fn ids(text: &str) -> Vec<String> {
        services_from_env(text)
            .into_iter()
            .map(|h| h.service)
            .collect()
    }

    /// The false positive the whole design is arranged around.
    ///
    /// Laravel ships `REDIS_HOST=127.0.0.1` in every `.env.example`, used or
    /// not. A rule keyed on the presence of the variable would put Redis in
    /// the manifest of every Laravel project ever cloned — and a declaration
    /// that is wrong everywhere is one nobody reads anywhere.
    #[test]
    fn the_boilerplate_a_framework_ships_is_not_a_declaration() {
        let laravel = "\
APP_NAME=Laravel
DB_CONNECTION=sqlite
REDIS_HOST=127.0.0.1
REDIS_PORT=6379
MEMCACHED_HOST=127.0.0.1
MAIL_MAILER=log
";
        assert!(ids(laravel).is_empty(), "{:?}", ids(laravel));
    }

    #[test]
    fn a_host_that_names_something_else_is_evidence() {
        let text = "REDIS_HOST=stackvo-redis\nMEMCACHED_HOST=cache.internal\n";
        assert_eq!(ids(text), ["memcached", "redis"]);

        // …and the key is what is reported, never the value: this function
        // reads a file full of passwords.
        let hints = services_from_env("REDIS_HOST=stackvo-redis\n");
        assert_eq!(hints[0].key, "REDIS_HOST");
        assert!(!format!("{hints:?}").contains("stackvo-redis"));
    }

    #[test]
    fn a_driver_value_names_the_service() {
        assert_eq!(ids("DB_CONNECTION=pgsql\n"), ["postgres"]);
        assert_eq!(ids("DB_CONNECTION=mysql\n"), ["mysql"]);
        assert_eq!(ids("SCOUT_DRIVER=meilisearch\n"), ["meilisearch"]);
        assert_eq!(ids("SCOUT_DRIVER=typesense\n"), ["typesense"]);
        // s3 is the API, MinIO is what serves it here.
        assert_eq!(ids("FILESYSTEM_DISK=s3\n"), ["minio"]);
        assert_eq!(ids("QUEUE_CONNECTION=rabbitmq\n"), ["rabbitmq"]);
    }

    /// The two values this reader could see and not name.
    ///
    /// Both were the same shape of gap and neither was a bug in this function:
    /// the rule was here, the service was not, and a value that resolves to a
    /// service the catalogue does not carry is dropped by
    /// `every_service_a_rule_can_produce_is_in_the_catalog`'s own reason —
    /// a rule must not invent an id nothing can install. So adopting a project
    /// that had already chosen SQL Server or Beanstalkd read as a project that
    /// had declared no database and no queue.
    #[test]
    fn the_two_drivers_the_catalogue_could_not_answer_are_answered() {
        // Laravel's driver name for SQL Server. The PHP image has offered
        // `sqlsrv` and `pdo_sqlsrv` all along.
        assert_eq!(ids("DB_CONNECTION=sqlsrv\n"), ["mssql"]);
        // One of the five queue drivers Laravel ships with.
        assert_eq!(ids("QUEUE_CONNECTION=beanstalkd\n"), ["beanstalkd"]);
    }

    /// Quoting, spacing, case and comments are all things a real `.env` has.
    #[test]
    fn the_reader_handles_a_file_a_person_wrote() {
        let text = "\
# the database
db_connection = \"pgsql\"

CACHE_STORE='redis'
REDIS_HOST=\"stackvo-redis\"
";
        assert_eq!(ids(text), ["postgres", "redis"]);
    }

    /// Two rules can name the same service; it must appear once, and the first
    /// key that proved it is the one worth showing.
    #[test]
    fn one_service_is_reported_once() {
        let hints = services_from_env("CACHE_STORE=redis\nREDIS_HOST=stackvo-redis\n");
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].key, "CACHE_STORE");
    }

    /// `MAIL_MAILER=smtp` is true of everything that sends mail and says
    /// nothing about what receives it; the host is what picks between two
    /// catchers that both exist.
    #[test]
    fn the_mail_catcher_is_decided_by_the_host_and_not_the_mailer() {
        assert!(ids("MAIL_MAILER=smtp\nMAIL_HOST=smtp.sendgrid.net\n").is_empty());
        assert_eq!(ids("MAIL_HOST=stackvo-mailpit\n"), ["mailpit"]);
        assert_eq!(ids("MAIL_HOST=mailhog\n"), ["mailhog"]);
    }

    /// A rule may only produce an id the catalog has a template for. Without
    /// this, a mapping added here would write `SERVICE_<JUNK>_ENABLE` into
    /// somebody's `.env` and bring up a compose profile matching nothing.
    #[test]
    fn every_service_a_rule_can_produce_is_in_the_catalog() {
        let schema = crate::contracts::env_schema();
        let text = "\
DB_CONNECTION=mongodb
CACHE_STORE=memcached
SESSION_DRIVER=redis
QUEUE_CONNECTION=rabbitmq
SCOUT_DRIVER=elasticsearch
FILESYSTEM_DISK=s3
MAIL_HOST=stackvo-mailpit
MONGODB_URI=mongodb://db:27017
TYPESENSE_HOST=search
";
        let found = services_from_env(text);
        assert!(found.len() >= 7, "{found:?}");
        for hint in found {
            assert!(
                schema.knows_service(&hint.service),
                "{} is not in the catalog",
                hint.service
            );
        }
    }
    /// Every name in [`FRAMEWORKS`] is reachable, and lands on the document
    /// root that framework actually serves from.
    ///
    /// The bug this was written for was already in the tree. `statamic/cms` sat
    /// in the composer-require table below the `artisan` rule — and every real
    /// Statamic site ships Laravel's `artisan`, so the rule could only ever
    /// have fired on a repository that was not a Statamic site. It read as
    /// support for Statamic and was support for nothing. PrestaShop had the
    /// same shape against Symfony's `bin/console`.
    ///
    /// A rule made unreachable by one above it is invisible to every other kind
    /// of test here: the fingerprints are hand-built, so a test written for one
    /// rule sets exactly the fields that rule needs and never collides with its
    /// neighbours. Only asking for *all* of them at once finds it.
    ///
    /// The document root is checked in the same pass because it is the other
    /// half of the same answer. Naming a directory the checkout does not have
    /// produces a project that builds, starts and serves a 404 — and Magento
    /// (`pub/`) and CakePHP (`webroot/`) were both getting `public/` from a
    /// fallback that was only right for the frameworks it had been written
    /// against.
    #[test]
    fn every_framework_name_is_reachable_from_some_real_project_shape() {
        // (framework, the shape of a checkout that is one, its document root).
        // `None` where the framework is not a PHP one and so has no root.
        let shapes: Vec<(&str, Fingerprint, Option<&str>)> = vec![
            (
                "statamic",
                Fingerprint {
                    artisan: true,
                    composer_json: true,
                    composer_requires: s(&["statamic/cms", "laravel/framework"]),
                    ..Default::default()
                },
                Some("public"),
            ),
            (
                "prestashop",
                Fingerprint {
                    composer_json: true,
                    composer_name: Some("prestashop/prestashop".into()),
                    bin_console: true,
                    index_php_root: true,
                    composer_requires: s(&["symfony/console"]),
                    ..Default::default()
                },
                Some("."),
            ),
            (
                "laravel",
                Fingerprint {
                    artisan: true,
                    ..Default::default()
                },
                Some("public"),
            ),
            (
                "wordpress",
                Fingerprint {
                    wp_includes: true,
                    ..Default::default()
                },
                Some("."),
            ),
            (
                "symfony",
                Fingerprint {
                    bin_console: true,
                    composer_json: true,
                    composer_requires: s(&["symfony/framework-bundle"]),
                    ..Default::default()
                },
                Some("public"),
            ),
            (
                "drupal",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["drupal/core"]),
                    web_dir: true,
                    ..Default::default()
                },
                Some("web"),
            ),
            (
                "magento",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["magento/product-community-edition"]),
                    ..Default::default()
                },
                Some("pub"),
            ),
            (
                "cakephp",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["cakephp/cakephp"]),
                    ..Default::default()
                },
                Some("webroot"),
            ),
            (
                "codeigniter",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["codeigniter4/framework"]),
                    public_dir: true,
                    ..Default::default()
                },
                Some("public"),
            ),
            (
                "slim",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["slim/slim"]),
                    public_dir: true,
                    ..Default::default()
                },
                Some("public"),
            ),
            (
                "yii",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["yiisoft/yii2"]),
                    web_dir: true,
                    ..Default::default()
                },
                Some("web"),
            ),
            (
                "typo3",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["typo3/cms-core"]),
                    public_dir: true,
                    ..Default::default()
                },
                Some("public"),
            ),
            (
                "laminas",
                Fingerprint {
                    composer_json: true,
                    composer_requires: s(&["laminas/laminas-mvc"]),
                    public_dir: true,
                    ..Default::default()
                },
                Some("public"),
            ),
            ("next", node_print("next"), None),
            ("nuxt", node_print("nuxt"), None),
            ("remix", node_print("@remix-run/dev"), None),
            ("sveltekit", node_print("@sveltejs/kit"), None),
            ("astro", node_print("astro"), None),
            ("nestjs", node_print("@nestjs/core"), None),
            ("vite", node_print("vite"), None),
            ("adonisjs", node_print("@adonisjs/core"), None),
            (
                "masonite",
                Fingerprint {
                    craft: true,
                    python_deps: true,
                    ..Default::default()
                },
                None,
            ),
            (
                "loco",
                Fingerprint {
                    cargo_toml: true,
                    cargo_deps: s(&["loco-rs"]),
                    ..Default::default()
                },
                None,
            ),
        ];

        for (name, print, root) in &shapes {
            let out = infer(print);
            assert_eq!(
                out.framework,
                Some(*name),
                "nothing reaches `{name}` — a rule above it answers first"
            );
            assert_eq!(
                out.document_root.as_deref(),
                *root,
                "{name} serves from the wrong directory"
            );
        }

        // Both directions, so neither list can grow past the other in silence.
        let covered: Vec<&str> = shapes.iter().map(|(name, _, _)| *name).collect();
        for name in FRAMEWORKS {
            assert!(
                covered.contains(&name),
                "`{name}` is in FRAMEWORKS with no shape here to reach it"
            );
        }
        for name in &covered {
            assert!(
                FRAMEWORKS.contains(name),
                "`{name}` is detectable but not in FRAMEWORKS, so nothing binds \
                 the scaffold catalogue to it"
            );
        }
    }

    /// A Statamic site is a Laravel site, and the more specific answer is the
    /// one worth having: the two agree about the runtime and the document root,
    /// so this is not caught by anything the generator does — only by asking.
    #[test]
    fn a_statamic_site_is_not_reported_as_the_laravel_underneath_it() {
        let print = Fingerprint {
            artisan: true,
            composer_json: true,
            package_json: true,
            composer_requires: s(&["statamic/cms", "laravel/framework", "php"]),
            php_constraint: Some("^8.3".into()),
            ..Default::default()
        };

        let out = infer(&print);
        assert_eq!(out.framework, Some("statamic"));
        assert_eq!(out.php_version.as_deref(), Some("8.3"));
    }

    /// PrestaShop ships `bin/console` and requires `symfony/*` — it is a
    /// Symfony application. Answering "symfony" would put the document root at
    /// `public/`, which PrestaShop does not have.
    #[test]
    fn prestashop_is_not_reported_as_the_symfony_underneath_it() {
        let print = Fingerprint {
            composer_json: true,
            composer_name: Some("prestashop/prestashop".into()),
            bin_console: true,
            index_php_root: true,
            public_dir: true,
            composer_requires: s(&["symfony/console", "symfony/framework-bundle"]),
            ..Default::default()
        };

        let out = infer(&print);
        assert_eq!(out.framework, Some("prestashop"));
        // Even with a `public/` in the tree, which PrestaShop ships as a
        // module asset directory rather than as a document root.
        assert_eq!(out.document_root.as_deref(), Some("."));
    }

    /// A fork keeps the name it was forked from, and that is the right answer:
    /// somebody's `shop/prestashop-custom` checkout is still PrestaShop.
    #[test]
    fn a_composer_name_from_somebody_else_is_not_a_distribution() {
        let print = Fingerprint {
            composer_json: true,
            composer_name: Some("acme/shop".into()),
            index_php_root: true,
            ..Default::default()
        };
        assert_eq!(infer(&print).framework, None);
    }
}
