# StackVo — architecture

The map a second person needs before touching this repository. `README.md`
describes the product; this describes the machine.

Everything here is measured against the tree it ships in, and the numbers are
checked by tests rather than maintained by hand — see
[Keeping this file honest](#keeping-this-file-honest) at the end.

---

## 1. What the program is

A desktop application that manages a local Docker stack for PHP and Node
projects: a reverse proxy, a certificate authority, a set of optional services
(databases, caches, admin UIs), and one container per project.

Three parts, in the order a request travels:

| Part                                | Where                                      | Size                    |
| ----------------------------------- | ------------------------------------------ | ----------------------- |
| Front end — Vue 3, Vuetify 3, Pinia | [`src/`](src/)                             | —                       |
| Back end — Rust                     | [`src-tauri/src/`](src-tauri/src/)         | 139 modules             |
| The boundary between them           | [`contracts/ipc.json`](contracts/ipc.json) | 355 commands, 73 events |

The two halves never share a type. They share a **contract**, and §5 is about
why that is a deliberate cost rather than an omission.

---

## 2. The one flow worth knowing

Everything else is a variation on this. A user clicks _Create project_:

```
Vue component
  └─ composable (src/composables/useX.js)        state, no markup
       └─ api.projectCreate(spec)                src/lib/ipc.js
            └─ invoke('project_create', {...})   Tauri IPC, camelCase → snake_case
                 └─ #[tauri::command] project_create      src-tauri/src/commands/project.rs
                      ├─ state.root()?                    the workspace, or an error
                      ├─ workspace::canonical_name(...)   one string for three uses
                      ├─ state.inflight.acquire(...)      one operation per subject
                      ├─ manifest::parse / validate       schema, not free-form JSON
                      ├─ scaffold::write(...)             the project's files
                      ├─ ops::generate(sink, root, …)     one writer per process, then
                      │                                   generator: compose + Dockerfile + proxy
                      └─ runner::run_operation(sink, op)  docker compose, streamed
                           └─ events: project:creating → project:created
                                                         back to the front end
```

Four things in that path are load-bearing, and each is a decision rather than
an accident of how it was first written:

- **`state.inflight.acquire`** — one operation per subject, held for the life of
  the command. The front end has a busy flag per view; this is the boundary the
  tray, a second window and a keyboard shortcut all share.
- **`ops::generate`** — the compose file and the Dockerfile are _rendered_
  from the manifest every time, never edited in place, under one lock per
  process that the window, `stackvo` and the MCP server all take, and off the
  async workers because the writing is blocking file I/O.
- **`runner::run_operation(sink, …)`** — the long half of the work reports
  through a sink rather than returning, so a build does not block a promise for
  four minutes.
- **the error that comes back** — a `StackvoError` with a `code`, not a string.

---

## 3. The back end

### 3.1 Layers

`src-tauri/src/` is flat — 139 modules, one directory among them, beside
`bin/` for the `stackvo` and `stackvo-mcp` executables — but it is not
unstructured. There are five bands, and the dependency arrows only ever point
downward:

```
  entry          lib.rs, main.rs, menu, tray, state, app_events, background —
      │          plugins, AppState, the window's event sink, the background
      │          loops, the handler list, the window
      ▼
  commands/      the IPC surface: every #[tauri::command]
      │          argument validation, the window's guards, nothing else
      ▼
  domain         ops, inventory, generator, overlay, manifest, certs, hosts,
      │          mail, xdebug, profile, preset, prefs, migrate, worktree, …
      │          one subject each; no Tauri types
      ▼
  platform       engine (Docker), runner, elevate, pty, watcher, applog,
      │          atomic, paths, appdir, hostpath, git
      ▼
  primitives     error, events, progress, hints, inflight, logging, crash,
                 contracts
```

The command layer and the entry band are the only code that names `tauri::`,
`AppHandle` or `State<'_, …>`, and that is the rule the band structure exists
to enforce: everything below them can be called from a test, from the
`diagnose` example, from `stackvo` or from the MCP surface, with no running
application. `src-tauri/tests/architecture_claims.rs` holds it with an
allow-list — `commands/`, `lib.rs`, `main.rs`, `menu.rs`, `tray.rs`,
`app_events.rs`, `background.rs` — and fails on any other module that names
one. `events` describes what the window is told and knows nothing of Tauri;
`app_events` is the window's `ProgressSink`, the one place an event meets an
`AppHandle`.

What the three surfaces share sits in the domain band rather than above it.
`ops` is the one body of starting, stopping and restarting a project (its
hooks included) or an instance, bringing the stack up and down, and
regenerating; `inventory` is the one answer to "which projects, which
services, which catalogue". The window, `stackvo` and the MCP server each pass
a root and a sink, and keep for themselves only what genuinely differs: the
window's one-operation guard (`AppState::project_op`, `stack_op`,
`instance_op`), the audit action names, and where progress goes.

The command layer is the known cost of that rule: thin functions rather than a
subject, too many for one file. It is one Rust module, `commands`, split into
files by **what the window manages** — projects, worktrees, instances, the
market, the generated stack, the network, PHP tooling, data, processes,
providers, releases, observation, the app itself. A file holds that subject's
commands, the private helpers only they call, and the tests of both; a helper
two files call stays in `commands/mod.rs`. `mod.rs` re-exports every file with
`pub use`, so a command's path is `commands::name` wherever it lives and
`generate_handler!` in `lib.rs` did not change when the files did. The split
was made one group at a time, moving functions without editing them, and the
source scanners read `commands/` as one module (`src-tauri/tests/common`), which
is how it is counted among the 139.

Before the split, the file was measured rather than its size. Its
longest items were not commands at all: five private helpers of a hundred to
three hundred lines each, taking a path in and a plain value out, with no Tauri
type between them. That is **domain logic living one band above its subject**,
and the cost was the rule's own promise — a function up here cannot be called
from a test, from the `diagnose` example, or from the MCP surface, and three of
those five had callers in `mcp.rs`, `cli.rs` and `examples/diagnose.rs` that
were reaching *up* into the command layer to get at them.

Twelve hundred lines went down to where their subject is: the whole generated
tree (render, verify, write) to `generator`, the migration preview to
`handover`, the worktree plan to `worktree`, and "a project's directory and its
manifest" to `workspace`. Each arrived with the tests it had and left with more,
because the moved code is reachable now. The band rule reads the same and holds
in both directions.

### 3.2 The modules, by subject

| Subject        | Modules                                                                            | What it owns                                                                                                                                                                                         |
| -------------- | ---------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Rendering      | `generator`, `template`, `skeleton`, `scaffold`, `overlay`                         | Everything under `generated/` (the chain of compose overlays included), the per-project Dockerfile, and the files a new project starts with                                                                                                |
| The manifest   | `manifest`, `lock`, `deps`, `component`, `detect`, `migrate`                                                    | `stackvo.json`: its schema, the lock file that records what its service list resolved to, what its own `composer.lock` and `package-lock.json` pull in, the other directories of one repository that are built with their own runtimes, guessing a manifest for an adopted folder, and moving old ones forward                                                                                                          |
| Docker         | `engine`, `runner`, `inflight`, `images`                                           | Talking to the daemon (bollard), running `docker compose` as a streamed operation, refusing two at once on one subject, and the one table of images this app runs but did not build                   |
| Networking     | `certs`, `hosts`, `elevate`, `tunnel`, `tunnelid`, `egress`                                  | TLS via mkcert, `/etc/hosts`, the one privileged call, the nine-provider tunnel table, the guard that puts a password and a kept address in front of one (B-7), and which containers can route off the machine at all                                    |
| Services       | `db`, `worker`, `cron`, `processes`, `quickcmd`, `repl`, `release`, `stats`         | The optional stack, the per-project sidecars and the processes under a project's own supervisord, the command catalogue, the snippet workbench, and the production image                                                                                 |
| PHP            | `phpini`, `xdebug`, `profile`, `spx`, `debugbridge`, `capture`, `queuelog`, `explain`         | The overlay that reaches a running container, both profilers — Xdebug's exact one and php-spx's sampling one — their output, the time-boxed permission that records a request's session so a POST can be replayed, what the queue worker reported it did, and the join that puts a recording, the query log and the axis around one request (B-1) |
| Node           | `devserver`                                                                        | The dev-server sidecar and the `allowedHosts` snippet                                                                                                                                                |
| Mail           | `mail`                                                                             | The catcher, its search, and the HTML/link checks                                                                                                                                                    |
| Branches       | `git`, `worktree`, `bisect`                                                                  | Cloning with the user's own git, giving a branch its own directory, hostname, database and environment, and walking history with the environment each commit was written against                                                                                           |
| Diagnosis      | `doctor`, `preflight`, `diagnostics`, `applog`, `crash`, `verify`                            | What is wrong, what can be fixed automatically, and what to send when it cannot                                                                                                                      |
| The cost       | `usage`, `stats`, `stats_store`, `idle`                                            | What each container has used, kept across restarts, and what to switch off when nothing is using it                                                                                                   |
| Credentials    | `secrets`, `leaks`                                                                 | Where a password lives, and where one is that nobody moved                                                                                                                                           |
| The fleet      | `policy`, `compliance`                                                             | What an administrator decided for a machine this app does not own, and whether any of it is actually holding here                                                                                     |
| The record     | `audit`, `undo`                                                                    | What was done that somebody has to account for, and — for the acts an assistant asked for — what would put each one back, worked out before it ran                                                    |
| The app itself | `workspace`, `preset`, `config`, `prefs`, `locale`, `watcher`, `hostpath`, `tray`, `menu`, `state`, `app_events`, `background`, `mcp`, `cli` | Where things live, sharing that setup, the window's state, event sink and background jobs, and the three surfaces other than the window: the tray, the MCP server and `stackvo`                                                                          |
| The surfaces' one path | `ops`, `inventory` | The operations the window, `stackvo` and the MCP server all offer — a project's hooks and lifecycle, the stack up and down, regenerating — and the project, service and catalogue rows all of them list |
| Assistants     | `agents`, `rules`, `agentctx`, `ide`, `grant`                                      | Registering the MCP server with the clients on this machine, writing the rules that say when to use it, the context file an agent inside a container reads, the debug configuration an IDE needs, and what one assistant is allowed to do — which tools, which project, for how long |

### 3.3 State

`AppState` ([`state.rs`](src-tauri/src/state.rs)) is managed once at startup
and is the window's memory between commands: the workspace pointer, a Docker
stats sampler, its history and the usage ledger built from it, the live
log-stream handles, the in-flight registry, the supervisor watch and its
alarms, the budget notices already sent today, and the DNS responder — each
behind a `Mutex` (the in-flight registry holds its own), taken through
`state::recover` so a poisoned lock is recovered rather than silently skipped.
`stackvo` and the MCP server keep none of it; what a domain function needs from
it is handed down as a value.

The generation lock is not in it. It is process-wide, in `ops`, beside the
operation it guards, so the CLI and the MCP server take the same lock the
window does.

There is no database. The workspace directory _is_ the state:

```
<workspace>/
  .env                    the stack's own settings — services, ports, the TLD
  projects.path           a pointer, so projects can live outside the workspace
  generated/              every rendered file; safe to delete, rebuilt on demand
  projects/<name>/
    stackvo.json          the manifest — the only file a user is meant to edit
    Dockerfile            rendered
    php.ini               an overlay, present only when overridden
```

That `generated/` can be deleted at any time is the property the whole rendering
band is built to preserve, and `generator_verify` exists to prove it still
holds on a real machine rather than in a fixture.

---

## 4. The front end

### 4.1 Shape

```
src/
  App.vue         the shell, composed of AppBar, AppNavDrawer,
                  AppProjectsDrawer and AppGates
  views/          the pages, one per route, and the section tables of the two
                  large ones (project-sections.js, settings-sections.js)
  components/     shared widgets, plus the project/ and settings/ panes and
                  the per-section (project/sections/) and per-group
                  (settings/groups/) lists they are loaded by
  composables/    state and boundary calls, no markup
  stores/         Pinia: app, appearance, inventory, metrics, operations, prefs
  lib/            ipc.js (the boundary client), ipc.d.ts (generated), lazy,
                  format, events, appearance
  i18n/           en.js, tr.js
  styles/         global.css, gate.css, project-panes.css, settings-panes.css
```

The pattern every page follows: **a view composes panes, a pane owns markup, a
composable owns state, and only the composable talks to `api`.** A pane that
needs something the page owns — a dialog, a lifecycle operation — emits an event
rather than reaching for it.

That rule is enforced, not hoped for: `eslint.config.js` refuses an import of
`@/lib/ipc` from any `.vue` file (`no-restricted-imports`, at `error`), and no
view, pane or shared component has one. Every call goes through a composable in
`src/composables/` or a store. `src/stores/prefs.js` is the only owner of
`prefsGet`/`prefsSet`, so `preferences.json` is read once and every copy of it
is the answer the last write gave back. The things every pane needs once are
composables of their own: `useTauriEvent` (a subscription that is dropped with
its component, including one still resolving when the component unmounts),
`usePolling` (an interval that never runs two ticks at once), `useAsyncAction`
(the busy flag, the error and the `try`/`finally`) and `useProjectActions`
(acting on a project from wherever its buttons are).

That is not how it started. `Settings.vue` and `ProjectDetail.vue` were 3.4k and
3.0k lines, held every section's state in one `<script setup>`, and could not be
mounted in a test at all — so neither was covered by anything. Splitting them
into panes is the largest single change in this repository's history; its entry
is in `CHANGELOG.md`. The panes are now loaded when they are first needed:
`ProjectDetail` fetches one section's panes the first time that section opens,
`Settings` one group's, both through `src/lib/lazy.js`, which reuses the
router's reload-once fallback for a chunk that fails to load.

Two things that split taught, both now enforced by tests:

- a pane's markup and **its styles** move together; a `<style scoped>` block
  reaches only the elements its own component renders, and leaving the rules
  behind renders every pane unstyled while every test stays green
  (`tests/pane-styles.spec.js`);
- mounting a page finds bugs that reading it does not — an untyped `null` from
  the boundary, a badge keyed on a section that no longer exists, a form control
  with no accessible name. All three were found that way.

### 4.2 The boundary client

`src/lib/ipc.js` is hand-written; only its types are generated —
`tools/generate-types.mjs` writes `src/lib/ipc.d.ts` from the contract, and CI
fails when that file is stale (`npm run types:check`) or when the JavaScript
under `src/` disagrees with it (`npm run types:tsc`). It does three things: maps
camelCase wrappers to snake_case command names, rebuilds the Rust error struct
into a `StackvoError` a caller can branch on, and exports `asList`, which is the
guard against an untyped boundary answering something that is not an array.

`asList` is not defensive programming for its own sake: `projects_list`
answering `null` once made every inventory computed throw and the window go
blank, and it sat in the suite for months as four unchased "unhandled
rejections".

---

## 5. The contract

[`contracts/ipc.json`](contracts/ipc.json) is the specification of the boundary: 355 commands, 73
events, the named types they carry, one error shape with its closed set of
codes, and — for most entries — a `why`.

It is a **hand-maintained document, not generated code**, and that is the
trade-off worth stating plainly. Generating TypeScript types from the Rust
(`tauri-specta`) would make drift impossible; it was measured and deferred
because it changes how every command is declared and belongs on its own branch.

What keeps it honest in the meantime is `src-tauri/tests/contract_agreement.rs`,
which fails the build when the contract, the `#[tauri::command]` functions and
the `generate_handler!` list stop describing the same surface — in either
direction, including the quietest one, where a command is implemented and
documented but never registered, so calling it answers `command not found` as a
bare string at runtime.

### Conventions the contract fixes

- **No envelope.** A command returns `Result<T, StackvoError>`. `Ok(T)` is the
  payload; `Err` rejects the promise. The predecessor returned
  `{ success, data, message }` over HTTP 200, so a failure looked like a
  success until something read `.success`.
- **Anything over ~2 seconds does not block.** It returns an `OperationId` and
  reports through events.
- **Arguments are camelCase on the wire**, snake_case in Rust; Tauri binds them
  by name, which is why `tests/ipc.spec.js` checks the argument _names_ and not
  just the command names.

---

## 6. Errors

One shape, everywhere:

```rust
StackvoError { code, message, hint: Option<String>, hint_key: Option<String>, details }
```

`code` is what a caller branches on. `message` is for a human. `hint` is the
English sentence that says what to do about it, and `hint_key` names an entry in
`src-tauri/src/hints.rs` so the front end can render a translated one — the log
and the MCP surface get the English either way.
`src-tauri/tests/hint_translations.rs` fails the build if a catalogued hint has
no translation in both locales.

---

## 7. Testing

| Suite                            | Run with              | What it is for                                                                       |
| -------------------------------- | --------------------- | ------------------------------------------------------------------------------------ |
| Rust unit + integration          | `cargo test`          | The domain band, mostly against real files in a temp workspace                       |
| Front-end (vitest)               | `npm run test:js`     | Composables, and every page and pane **mounted**                                     |
| Front-end in a browser           | `npm run test:e2e`    | Playwright over the built front end with the boundary stubbed: layout, focus, axe    |
| The whole binary, under a driver | `npm run test:driver` | `tauri-driver` against the built app: the real webview, its CSP and the IPC boundary |
| Differential                     | `cargo test`          | The Rust generator's output against what the Bash generator writes, on real projects |

The front-end specs share their scaffolding rather than copying it:
`tests/support/ipc.js` builds the `@/lib/ipc` mock (`mockIpc`,
`mockIpcReplies`) around the real `StackvoError`, so a spec branching on
`err.code` runs against a class that carries one, and `tests/support/mount.js`
holds the mount options (`globalOptions`, `mountWith`). The Rust tests that read
the crate as text list it through `src-tauri/tests/common/`, and the Node
checks through `tools/rust-sources.mjs`; both read `commands/` as one module, so
a scanner cannot skip the command layer by listing `src/*.rs`.

The tests that exist to catch a _class_ of mistake rather than a case, and are
worth knowing about before adding to them:

- `contract_agreement.rs` — the boundary described in three places, agreeing.
- `version_agreement.rs` — one release, one number, in three files.
- `readme_claims.rs` — the numbers in `README.md` against the tree.
- `hint_translations.rs` — every catalogued hint translated in both locales.
- `independence.rs` — the binary renders a workspace from nothing.
- `tests/i18n.spec.js` — every key the app asks for exists, every key defined is
  reachable, and every message compiles.
- `tests/a11y-axe.spec.js` — axe over every mounted page and pane.
- `tests/pane-styles.spec.js` — every class a pane names resolves.

**What is covered only on Linux.** The driver suite runs in CI's `driver` job
on `ubuntu-latest` alone. `tauri-driver` supports Windows and Linux; on macOS
WKWebView has no WebDriver, so every driver test skips there with the reason
printed — and CI fails the job if any of them skipped on Linux, so "green" and
"never ran" do not look the same.

---

## 7a. Where the reasoning is

There is no status document and no `docs/adr/`. There was one of each; both were
deleted, and the reason is worth stating because the absence looks like an
oversight and is not.

A numbered backlog and a numbered decision register are read as settled. An item
keeps its number long after the question behind it has changed, and the number
is what gets cited — so the citation outlives the thinking, and the next person
inherits a conclusion instead of a problem. That is what happened here: items
were being planned around rather than re-examined.

So the reasoning lives where it is load-bearing:

| Question                                  | Where it is answered                                      |
| ----------------------------------------- | --------------------------------------------------------- |
| Why is this code shaped this way?          | The module's own header comment, beside the code it explains       |
| Why was it changed?                        | [`CHANGELOG.md`](CHANGELOG.md) and the git history                 |
| What is the boundary allowed to assume?    | [`contracts/`](contracts/), which is validated rather than read    |
| What is true about accessibility today?    | [`ACCESSIBILITY.md`](ACCESSIBILITY.md)                             |
| What can this app reach, and how far?      | [`SECURITY.md`](SECURITY.md) and [`PRIVACY.md`](PRIVACY.md)        |

None of those can drift silently: every one of them is either checked by a test
in `src-tauri/tests/*_claims.rs` or is the thing the tests read from.

What this deliberately gives up is a single page answering "what is left". That
question now has to be asked of the tree — which is slower, and is the point.

---

## Keeping this file honest

A document that describes a tree it no longer matches is worse than none, and
this repository has been wrong about itself before: the readiness review's own
first draft named a module as weakly tested that was 94% covered, and counted 33
of something there were 60 of.

So the checkable claims here are checked. `src-tauri/tests/readme_claims.rs`
covers `README.md`; `src-tauri/tests/architecture_claims.rs` holds this file's
counts (139 modules, 355 commands, 73 events) against the module list and the
contract, its links against the tree, and the band rule against every module's
source, and a claim that drifts fails a test rather than aging quietly. A size
no test can hold — lines of code, a count of panes or composables, a test
total — is left out rather than written down to age.

The prose is not machine-checkable, and that is what review is for. When a
decision changes, the module's own header is the thing to rewrite; this file
only points at where to look.
