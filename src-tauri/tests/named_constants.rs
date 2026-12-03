//! The three values that were written in fourteen places, held to one each.
//!
//! Not tidiness. Each of the three had **two derivations that disagreed**, and
//! the disagreement was measurable rather than theoretical:
//!
//!   * `DEFAULT_TLD_SUFFIX` — `certs::suffix` trimmed, lower-cased and treated
//!     an empty value as absent; ten call sites did a bare
//!     `unwrap_or("stackvo.loc")`. A `.env` carrying the key with nothing after
//!     it gave every project a domain ending in a bare dot while the
//!     certificate was still issued for `stackvo.loc`.
//!   * `DOCKER_DEFAULT_NETWORK` — the same shape, five sites.
//!   * `SUPPORTED_SERVERS_DEFAULT` — read in production in exactly one place,
//!     the new-project wizard's preselection, while five render sites said
//!     `unwrap_or("nginx")`. So `=caddy` gave a wizard project Caddy, an
//!     adopted project nginx, and a manifest with its `server` line deleted
//!     nginx. One setting, three answers.
//!
//! What this file defends is the shape of the fix: the string exists once, and
//! everything else asks for it. A literal reappearing is the second derivation
//! coming back, and the second derivation is the bug.
//!
//! ## Read as text, and only the production half
//!
//! The values are `&'static str` constants, so a test could compare them to
//! themselves and prove nothing. What has to be checked is whether the literal
//! is *written* somewhere else, which is a question about the source.
//!
//! Tests are excluded deliberately, and they are where most of these live: a
//! test naming `stackvo.loc` is stating the expected value, which is the thing
//! a gate wants written down rather than derived. Comments are excluded for the
//! reason `theme-colours.spec.js` excludes them — this repository writes the
//! bug down in the file the fix lives in, and a scanner that read the
//! explanation would fail on the sentence explaining why it must not.
//!
//! ## The service ports, the same rule over numbers
//!
//! `config::SERVICE_PORTS` is the one table of container and UI ports, and the
//! last test here holds every number in it to that table the same way —
//! production code only, comments out, and string contents out too, for the
//! reason given at `code_only`.

mod common;

use std::collections::BTreeMap;

/// A module's production half, with comments stripped.
///
/// `#[cfg(test)]` is the boundary and `//!`/`//`/`/* */` are the noise. Crude
/// on purpose: a string literal containing `//` would be mangled, and none of
/// the three values here is a URL.
fn production(text: &str) -> String {
    let body = match text.find("\n#[cfg(test)]") {
        Some(i) => &text[..i],
        None => text,
    };

    let mut out = String::with_capacity(body.len());
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Every module under `src/`, by file name, production only — the command
/// layer as one entry, as `common::modules` names it.
fn modules() -> BTreeMap<String, String> {
    common::modules()
        .into_iter()
        .map(|(name, text)| {
            let text = production(&text);
            (name, text)
        })
        .collect()
}

/// The two values that are settings and nothing else, and their one home.
///
/// `"nginx"` is deliberately not here, and the difference is worth stating:
/// those two strings are *only ever* the value of a setting, while `"nginx"` is
/// also the **name of a web server**. It legitimately appears in `Server::parse`,
/// in the list of valid names, in the nginx-specific rendering, in the mapping
/// from an older spelling, and in the directives for directory listing. Banning
/// it outright would be a gate demanding a worse codebase, so the rule for it
/// is the shape below instead.
const OWNED: [(&str, &str); 2] = [
    ("\"stackvo.loc\"", "config.rs"),
    ("\"stackvo-net\"", "config.rs"),
];

/// The fallback idiom, which is where a default gets a second spelling.
///
/// `unwrap_or("nginx")` says "the default server is nginx" in a module that
/// cannot see `SUPPORTED_SERVERS_DEFAULT`. It was written five times, and the
/// result was one setting with three answers — a wizard project on Caddy, an
/// adopted project on nginx, and a manifest with its `server` line deleted on
/// nginx. `Env::default_server` is the answer, and `Manifest::server_or` is
/// where a project that did not choose gets it.
const FALLBACKS: [&str; 3] = [
    "unwrap_or(\"nginx\")",
    "unwrap_or_else(|| \"nginx\"",
    "unwrap_or(\"stackvo",
];

#[test]
fn each_value_is_written_in_exactly_one_module() {
    let modules = modules();
    assert!(
        modules.len() > 50,
        "only {} modules were read — the scan is not finding the tree, and \
         every assertion below would pass by looking at nothing",
        modules.len()
    );

    for pattern in FALLBACKS {
        let mut found: Vec<&str> = modules
            .iter()
            .filter(|(_, text)| text.contains(pattern))
            .map(|(name, _)| name.as_str())
            .collect();
        found.sort();

        assert!(
            found.is_empty(),
            "`{pattern}` is a default spelled where the setting cannot reach it, \
             in: {found:?}\n\
             Use `Env::default_server` / `Env::tld_suffix` / `Env::docker_network`, \
             or `Manifest::server_or` for a project that did not choose."
        );
    }

    for (literal, owner) in OWNED {
        let mut elsewhere: Vec<(&str, usize)> = modules
            .iter()
            .filter(|(name, _)| name.as_str() != owner)
            .map(|(name, text)| (name.as_str(), text.matches(literal).count()))
            .filter(|(_, n)| *n > 0)
            .collect();
        elsewhere.sort();

        assert!(
            elsewhere.is_empty(),
            "{literal} is written outside {owner}: {elsewhere:?}\n\
             It is a setting with a named constant and one derivation — \
             `config::DEFAULT_TLD_SUFFIX`, `DEFAULT_NETWORK`, `DEFAULT_SERVER` \
             and the `Env` methods beside them. A second literal is a second \
             answer, which is the defect these replaced."
        );

        let owned = modules.get(owner).expect("the owning module");
        assert_eq!(
            owned.matches(literal).count(),
            1,
            "{literal} is written {} times in {owner}; it is supposed to be the \
             one place, once",
            owned.matches(literal).count()
        );
    }
}

/// The constant and the shipped default are the same string.
///
/// They are two things — a `pub const` and a row in `EMBEDDED` — and the row
/// points at the constant, so this cannot fail today. It is here for the day
/// somebody edits the table by hand: the row is what `.env`-less workspaces
/// get, and the constant is what the fallbacks use, and a workspace where those
/// differ has one answer on disk and another in memory.
#[test]
fn the_embedded_defaults_are_the_constants() {
    let env = stackvo_desktop_lib::config::Env::parse("");

    assert_eq!(
        env.get("DEFAULT_TLD_SUFFIX"),
        Some(stackvo_desktop_lib::config::DEFAULT_TLD_SUFFIX)
    );
    assert_eq!(
        env.get("DOCKER_DEFAULT_NETWORK"),
        Some(stackvo_desktop_lib::config::DEFAULT_NETWORK)
    );
    assert_eq!(
        env.get("SUPPORTED_SERVERS_DEFAULT"),
        Some(stackvo_desktop_lib::config::DEFAULT_SERVER)
    );
}

// ------------------------------------------------------------- service ports

/// Numbers in `config::SERVICE_PORTS` that also mean something else in code,
/// and so cannot be banned as literals elsewhere.
///
/// `3000` is Grafana's UI port **and** the default port of every node dev
/// server this app detects — `detect`, `manifest`, `devserver` and
/// `component` write it for the second reason, which has nothing to do with
/// Grafana.
const PORTS_WITH_ANOTHER_MEANING: [u16; 1] = [3000];

/// A module's code with its test module, its comments and the contents of its
/// string and char literals removed.
///
/// Stricter about the boundary than [`production`]: that one cuts at the first
/// top-level `#[cfg(test)]`, and `generator.rs` has a test-only *function* long
/// before its test module, which would hide the Traefik table from this scan.
/// Strings go because a port inside one is prose, an example a person approves
/// verbatim, or a row the contract scrapers read as text — each of those is
/// held to the catalogue by its own unit test (`config`, `provider`).
fn code_only(text: &str) -> String {
    let body = match text.find("\n#[cfg(test)]\nmod tests") {
        Some(i) => &text[..i],
        None => text,
    };
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        let ident_before = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        if c == 'r' && !ident_before && matches!(next, Some('"') | Some('#')) {
            let mut j = i + 1;
            let mut hashes = 0;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if chars.get(j) == Some(&'"') {
                j += 1;
                loop {
                    if j >= chars.len() {
                        break;
                    }
                    if chars[j] == '"' && (1..=hashes).all(|h| chars.get(j + h) == Some(&'#')) {
                        j += 1 + hashes;
                        break;
                    }
                    j += 1;
                }
                out.push_str("\"\"");
                i = j;
                continue;
            }
        }
        if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            out.push_str("\"\"");
            continue;
        }
        if c == '\'' {
            // A char literal (`'"'`, `'\''`), not a lifetime.
            if next == Some('\\') {
                let mut j = i + 2;
                while j < chars.len() && chars[j] != '\'' {
                    j += 1;
                }
                i = j + 1;
                out.push_str("''");
                continue;
            }
            if chars.get(i + 2) == Some(&'\'') {
                i += 3;
                out.push_str("''");
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Where `literal` stands as a whole number in `code`.
fn numeric_literal_count(code: &str, literal: &str) -> usize {
    code.match_indices(literal)
        .filter(|(at, _)| {
            let before = code[..*at].chars().next_back();
            let after = code[at + literal.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
                && !after.is_some_and(|c| c.is_ascii_digit() || c == '.')
        })
        .count()
}

/// The service→port catalogue is written once.
///
/// The mapping used to be written four times — a seventeen-arm `match` in
/// `agentctx`, `db::default_port`, the Traefik table in `generator` and the
/// mail catcher's UI fallback — and nothing tied them together, so a port
/// changed in one place was a connection string, a route or a dump that
/// pointed at the old one. A catalogued port written as a number anywhere
/// else is that second copy coming back.
#[test]
fn a_catalogued_service_port_is_written_only_in_the_catalogue() {
    let catalogue = stackvo_desktop_lib::config::SERVICE_PORTS;
    assert!(catalogue.len() > 10, "the catalogue was not read");

    let mut ports: Vec<u16> = catalogue
        .iter()
        .flat_map(|s| [s.port, s.ui_port])
        .flatten()
        .filter(|p| !PORTS_WITH_ANOTHER_MEANING.contains(p))
        .collect();
    ports.sort();
    ports.dedup();

    let mut offenders = Vec::new();
    for (name, text) in common::modules() {
        if name == "config.rs" {
            continue;
        }
        let code = code_only(&text);
        for port in &ports {
            let n = numeric_literal_count(&code, &port.to_string());
            if n > 0 {
                offenders.push(format!("{name}: {port} ×{n}"));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "a service port from config::SERVICE_PORTS is written as a number outside \
         config.rs: {offenders:?}\n\
         Read it with `config::service_ports(id)` — a second copy is a second \
         answer the next change to the catalogue will miss."
    );
}

/// The scanner itself: a duplicated port in code is found, the same number in
/// a string, a comment or an identifier is not.
#[test]
fn the_port_scan_sees_code_and_nothing_else() {
    let code = code_only(
        "fn a() -> u16 { 3306 }\n\
         // 3306 in a comment\n\
         const S: &str = \"--port=3306\";\n\
         const R: &str = r#\"{\"port\": 3306}\"#;\n\
         fn b() -> char { '\"' }\n\
         fn port_3306x() -> u16 { 13306 + 33060 }\n\
         fn c() -> u16 { 3306u16 }\n\
         #[cfg(test)]\nmod tests { const P: u16 = 3306; }\n",
    );
    assert_eq!(numeric_literal_count(&code, "3306"), 2, "{code}");
}
