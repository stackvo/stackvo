pub mod agentctx;
pub mod agents;
pub mod app_events;
pub mod appdir;
pub mod applog;
pub mod apps;
pub mod atomic;
pub mod audit;
pub mod authoring;
pub mod background;
pub mod bisect;
pub mod boost;
pub mod capture;
pub mod certs;
pub mod channel;
pub mod cli;
pub mod commands;
pub mod completions;
pub mod compliance;
pub mod component;
pub mod compose_policy;
pub mod config;
pub mod connect;
pub mod contracts;
pub mod crash;
pub mod cron;
pub mod daemon;
pub mod dashboards;
pub mod db;
pub mod dbmove;
pub mod debugbridge;
pub mod deps;
pub mod detect;
pub mod devcontainer;
pub mod devserver;
pub mod diagnostics;
pub mod dns;
pub mod doctor;
pub mod dusk;
pub mod editor;
pub mod egress;
pub mod elevate;
pub mod engine;
pub mod env_writer;
pub mod error;
pub mod events;
pub mod explain;
pub mod focus;
pub mod generator;
pub mod git;
pub mod grant;
pub mod handover;
pub mod help;
pub mod hints;
pub mod hooks;
pub mod hostpath;
pub mod hosts;
pub mod ide;
pub mod idle;
pub mod images;
pub mod imports;
pub mod inflight;
pub mod instances;
pub mod inventory;
pub mod lan;
pub mod landing;
pub mod leaks;
pub mod licences;
pub mod locale;
pub mod lock;
pub mod logging;
pub mod mail;
pub mod mailrelay;
pub mod manifest;
pub mod market;
pub mod mcp;
pub mod menu;
pub mod migrate;
pub mod oauth;
pub mod octane;
pub mod ops;
pub mod overlay;
pub mod overrides;
pub mod paths;
pub mod perf;
pub mod phpini;
pub mod pkg;
pub mod policy;
pub mod ports;
pub mod preflight;
pub mod prefs;
pub mod preset;
pub mod processes;
pub mod profile;
pub mod progress;
pub mod provider;
pub mod pty;
pub mod qr;
pub mod querylog;
pub mod queuelog;
pub mod quickcmd;
pub mod release;
pub mod render;
pub mod repl;
pub mod routes;
pub mod rules;
pub mod runner;
pub mod scaffold;
pub mod secrets;
pub mod sidecar;
pub mod signing;
pub mod site;
pub mod skeleton;
pub mod snapshot;
pub mod spx;
pub mod state;
pub mod stats;
pub mod stats_store;
pub mod stripe;
pub mod supervisor;
pub mod template;
pub mod timeline;
pub mod tooling;
pub mod trace;
pub mod tray;
pub mod tui;
pub mod tunnel;
pub mod tunnelid;
pub mod undo;
pub mod usage;
pub mod verify;
pub mod watcher;
pub mod websurface;
pub mod worker;
pub mod workspace;
pub mod worktree;
pub mod xdebug;

use state::AppState;

/// The label Tauri gives the window declared in `tauri.conf.json`.
///
/// Public because the window event handler compares against it and three other
/// modules look the window up by it; a second spelling somewhere would make
/// the guard below quietly stop guarding.
pub const MAIN_WINDOW: &str = "main";
use tauri::Manager;

/// The window and the menu bar: labels, size, and whether it starts hidden.
fn setup_window(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();

    // Localised from the same preference the tray reads, so the menu bar does
    // not sit in English beside a Turkish window.
    //
    // These are the built-in two languages only, and deliberately: the webview
    // has not booted yet, so the front end's catalog cannot have arrived. It
    // replaces this the moment it does, through `tray_relabel` — which is what
    // keeps a third language out of this file.
    let labels = tray::menu_labels();
    // From the config rather than spelled again here: the menu bar showing a
    // different name from the bundle is how `stackvo-desktop` ended up in it.
    let product = app
        .config()
        .product_name
        .clone()
        .unwrap_or_else(|| "StackVo".to_string());
    app.set_menu(menu::build(&handle, &labels, &product)?)?;

    // Fill the screen the window opened on.
    //
    // `"maximized": true` in the config did not do it, and paired with
    // `"center": true` it produced the shape in the bug report: a window sized
    // for the screen, then re-centred on the size it had before, hanging off
    // the right edge. Both of those are gone.
    //
    // The work area rather than the monitor: on macOS the monitor includes the
    // menu bar and the dock, and a window set to it sits underneath both.
    // `maximize()` is the fallback for the case where no monitor answers — a
    // window on no screen at all, which happens while displays are being
    // reconfigured.
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        match window.current_monitor() {
            Ok(Some(monitor)) => {
                let area = monitor.work_area();
                let _ = window.set_position(area.position);
                let _ = window.set_size(area.size);
            }
            _ => {
                let _ = window.maximize();
            }
        }
    }

    // `startMinimized` has been in the preference defaults all along and was
    // never read. With a tray that survives a window close, it finally has
    // somewhere to start minimised *to*.
    if commands::start_minimized() {
        if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
            let _ = window.hide();
        }
    }

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Before everything, including the logger: this writes the process
    // environment, and the logger is the first thing here to start a thread.
    // A Dock launch has launchd's four-directory `PATH`, on which `docker` does
    // not exist; `hostpath` is why the requirements gate stopped telling
    // people with Docker Desktop installed that Compose was missing.
    let path_added = hostpath::install();

    // Then the crash hook, before the log itself: `logging::init` can fail,
    // and a panic inside it would otherwise be the one crash with nowhere to
    // be recorded. The hook needs no subscriber — it writes its report with
    // `fs::write`, and `logging::dir()` is a path, not state that `init` sets
    // up.
    crash::install();

    // A failure during plugin setup is exactly the kind that used to leave no
    // trace. Held for the process lifetime — dropping the guard stops the
    // writer and discards whatever is buffered.
    let _log_guard = logging::init();

    if !path_added.is_empty() {
        tracing::info!(
            added = ?path_added,
            "tool directories appended to PATH for this launch"
        );
    }

    // After the log, so the move has somewhere to be recorded, and before the
    // first command can read a preference: the folders these live in were named
    // after the bundle identifier until this release, and an install that came
    // through the old name has settings worth keeping.
    appdir::migrate_config();

    // The update channel is chosen here, before the updater plugin is built,
    // because that is the only moment its endpoint list can still be changed:
    // the plugin reads the list out of this configuration once, in its own
    // setup, and neither `check()` nor a URL placeholder can pick a channel
    // afterwards. `channel::configure` reads the stored preference and
    // rewrites `plugins.updater.endpoints` for this launch — the beta file
    // first and the stable one behind it for a beta install, the stable one
    // alone for everybody else. `channel.rs` has the reasoning.
    let mut context = tauri::generate_context!();
    channel::configure(&mut context.config_mut().plugins.0);

    tauri::Builder::default()
        // A second launch focuses the existing window instead of opening a
        // rival instance: two apps driving the same Docker stack and the same
        // .env would race each other.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(AppState::new())
        .manage(pty::Registry::new())
        .setup(|app| {
            let handle = app.handle().clone();

            tray::build(&handle)?;
            setup_window(app)?;

            // Watch the selected checkout. `workspace_set` retargets this
            // handle, so changing the workspace moves the watcher with it
            // instead of leaving it on the directory the user just left.
            let watcher = watcher::Handle::new();
            {
                let state = app.state::<AppState>();
                let root = state::recover(&state.workspace).require_root().ok();
                watcher.retarget(&app_events::watcher_reporter(&handle), root);
            }
            app.manage(watcher);

            // The supervisor watch, the DNS responder, scheduled snapshots, the
            // tray refresh, the engine's event stream and the stats sampler.
            background::spawn_background_jobs(&handle);

            Ok(())
        })
        // The app menu and the tray share one callback, so About is offered
        // the event first and the tray handles what is left.
        .on_menu_event(|app, event| {
            if !menu::handle_menu_event(app, &event) {
                tray::handle_menu_event(app, event);
            }
        })
        .on_window_event(|window, event| {
            // Only the main window. Both arms below act on state that belongs
            // to it — the close-behaviour flow and the shells it opened — and
            // both were running for every window: closing the About box asked
            // whether to stop the stack, and killed the user's terminals on
            // the way out.
            if window.label() != MAIN_WINDOW {
                return;
            }

            match event {
                // Closing the window used to end the process, which made the
                // tray pointless: the app built a glanceable status icon and
                // then exited the moment you stopped looking at the window.
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    // Every path prevents the default close. Even "quit" does,
                    // because exiting is then our decision to make after the
                    // stack has been dealt with, not something that happens
                    // while an async stop is still in flight.
                    api.prevent_close();

                    let behaviour = commands::close_behaviour();
                    if behaviour == commands::CLOSE_ASK {
                        // The front end owns the dialog: it has to offer
                        // "remember this", and a remembered choice is the same
                        // preference the Settings page edits.
                        app_events::emit(&window.app_handle().clone(), "app:close_requested", ());
                        return;
                    }

                    let handle = window.app_handle().clone();
                    tauri::async_runtime::spawn(commands::apply_close(handle, behaviour));
                }
                tauri::WindowEvent::Destroyed => {
                    // Shells must not outlive the window that opened them.
                    pty::close_all(&window.state::<pty::Registry>());
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Workspace, engine, catalogue and configuration, mostly reads
            commands::workspace_get,
            commands::workspace_set,
            commands::bootstrap_complete,
            commands::engine_status,
            commands::engine_start,
            commands::host_stats,
            commands::docker_system_resources,
            commands::docker_disk_usage,
            commands::projects_list,
            commands::services_list,
            commands::catalog_get,
            commands::preflight,
            commands::preflight_fix,
            commands::doctor,
            commands::server_config_get,
            commands::server_config_set,
            commands::hosts_missing_core,
            commands::templates_list,
            commands::template_override,
            commands::template_revert,
            commands::env_get,
            commands::env_defaults,
            commands::tunnel_status,
            commands::tunnel_providers,
            commands::tunnel_identity,
            commands::tunnel_auth_reveal,
            commands::qr_encode,
            commands::help_doc,
            commands::landing_status,
            commands::oauth_callbacks,
            commands::locale_packs,
            commands::mail_relay_get,
            commands::locale_pack_read,
            commands::stripe_status,
            commands::worker_options,
            commands::worker_status,
            // Mutations — lifecycle, settings and service data
            commands::docker_prune,
            commands::mail_delete,
            commands::mail_search,
            commands::mail_html_check,
            commands::mail_link_check,
            commands::mail_attachment_save,
            commands::tunnel_start,
            commands::tunnel_stop,
            commands::tunnel_token_set,
            commands::tunnel_auth_set,
            commands::tunnel_name_set,
            commands::landing_start,
            commands::landing_stop,
            commands::landing_refresh,
            commands::locale_pack_write,
            commands::locale_pack_delete,
            commands::mail_relay_set,
            commands::mail_release,
            commands::stripe_key_set,
            commands::stripe_start,
            commands::stripe_stop,
            commands::worker_start,
            commands::worker_stop,
            commands::scheduler_jobs,
            commands::scheduler_save,
            commands::scheduler_start,
            commands::scheduler_stop,
            commands::scheduler_log,
            commands::scheduler_run,
            commands::supervisor_control,
            commands::supervisor_log,
            commands::supervisor_project,
            commands::supervisor_apply,
            commands::supervisor_process,
            commands::supervisor_stdout,
            commands::supervisor_daemon,
            commands::supervisor_checks,
            commands::supervisor_check_save,
            commands::supervisor_check_remove,
            commands::supervisor_check_run,
            commands::project_scaffold,
            commands::project_clone,
            commands::project_register,
            commands::project_providers,
            commands::provider_consent,
            commands::provider_secret_set,
            commands::provider_recipes,
            commands::provider_recipe_add,
            commands::provider_run,
            commands::project_devcontainer_plan,
            commands::project_devcontainer_write,
            commands::git_available,
            commands::worktree_support,
            commands::worktree_list,
            commands::worktree_plan,
            commands::worktree_create,
            commands::worktree_remove,
            commands::worktree_env_set,
            commands::project_start,
            commands::project_stop,
            commands::project_restart,
            commands::project_build,
            commands::market_status,
            commands::market_refresh,
            commands::package_scaffold,
            commands::package_lint,
            commands::package_seal,
            commands::package_files,
            commands::package_override,
            commands::package_override_revert,
            commands::market_catalog,
            commands::market_install,
            commands::market_uninstall,
            commands::market_probe,
            commands::market_bundle,
            commands::handover_preview,
            commands::handover_apply,
            commands::instance_list,
            commands::instance_plan,
            commands::instance_create,
            commands::instance_remove,
            commands::instance_settings,
            commands::instance_reveal,
            commands::service_reveal,
            commands::instance_apply_settings,
            commands::instance_promote,
            commands::instance_enable,
            commands::instance_disable,
            commands::instance_start,
            commands::instance_stop,
            commands::instance_restart,
            commands::container_inspect,
            commands::container_stats,
            commands::container_logs_open,
            commands::container_logs_close,
            commands::app_logs,
            commands::app_log_open,
            commands::app_logs_all,
            commands::app_logs_all_open,
            commands::env_set,
            commands::generate_run,
            commands::compose_up,
            commands::compose_down,
            // Desktop integration — idle projects, databases, hosts, terminals
            commands::projects_idle,
            commands::projects_suspend_idle,
            commands::db_instances,
            commands::db_move_plan,
            commands::db_move_apply,
            commands::routes_list,
            commands::routes_save,
            commands::dns_status,
            commands::dns_start,
            commands::dns_stop,
            commands::dns_resolver_install,
            commands::dns_resolver_remove,
            commands::dns_check,
            commands::hosts_status,
            commands::hosts_plan,
            commands::hosts_apply,
            commands::hosts_missing,
            commands::hosts_overview,
            // Certificates — the trusted-HTTPS surface the Bash helper had and
            // the app could not see.
            commands::mail_status,
            commands::mail_messages,
            commands::mail_message,
            commands::mail_clear,
            commands::db_targets,
            commands::db_dump,
            commands::db_snapshots,
            commands::db_snapshot_take,
            commands::db_snapshot_restore,
            commands::db_snapshot_delete,
            commands::db_restore,
            commands::lan_status,
            commands::project_lan_share,
            commands::request_timeline,
            commands::request_explain,
            commands::query_log,
            commands::query_log_record,
            commands::query_log_clear,
            commands::service_connection,
            commands::service_db_clients,
            commands::service_open_in_client,
            commands::xdebug_status,
            commands::xdebug_set,
            commands::spx_status,
            commands::spx_set,
            commands::spx_build,
            commands::spx_delete,
            commands::spx_clear,
            commands::spx_options,
            commands::spx_record_request,
            commands::request_replay,
            commands::spx_record_command,
            commands::spx_report,
            commands::ide_debug_status,
            commands::ide_debug_apply,
            commands::ide_debug_remove,
            commands::editor_status,
            commands::editor_attach,
            commands::editor_jetbrains_write,
            commands::php_ini_status,
            commands::php_ini_set,
            commands::doctor_drop_extension,
            commands::debug_bridge_set,
            commands::debug_bridge_events,
            commands::debug_bridge_clear,
            commands::debug_bridge_overview,
            commands::release_plan,
            commands::release_build,
            commands::release_push_plan,
            commands::release_push,
            commands::release_recipe,
            commands::release_save,
            commands::release_load,
            commands::profiler_status,
            commands::profiler_set_mode,
            commands::profiler_read,
            commands::profiler_tree,
            commands::profiler_flame,
            commands::profiler_delete,
            commands::profiler_clear,
            commands::perf_status,
            commands::perf_set,
            commands::perf_export,
            commands::perf_forget,
            commands::site_settings,
            commands::site_save,
            commands::site_mounts,
            commands::site_mounts_save,
            commands::quick_commands,
            commands::machine_commands,
            commands::crash_reports,
            commands::crash_reports_seen,
            commands::quick_command_run,
            commands::repl_runners,
            commands::repl_run,
            commands::repl_history,
            commands::repl_history_clear,
            commands::devserver_status,
            commands::devserver_set,
            commands::migrate_scan,
            commands::migrate_apply,
            commands::preset_export,
            commands::preset_save,
            commands::preset_plan,
            commands::preset_apply,
            commands::cert_status,
            commands::cert_plan,
            commands::cert_apply,
            commands::pty_open,
            commands::pty_write,
            commands::pty_resize,
            commands::pty_close,
            commands::cert_trust_in_terminal,
            commands::terminal_open_external,
            // Projects, imports, editors, updates, policy, secrets and agents
            commands::workspace_pick,
            commands::project_get,
            commands::project_validate,
            commands::project_create,
            commands::project_delete,
            commands::imports_scan,
            commands::imports_scan_at,
            commands::imports_take,
            commands::project_adoptable,
            commands::project_adopt,
            commands::project_adopt_many,
            commands::project_manifest_read,
            commands::project_manifest_text,
            commands::project_local_read,
            commands::project_local_write,
            commands::project_hooks_plan,
            commands::project_sidecars,
            commands::project_hooks_approve,
            commands::project_hooks_revoke,
            commands::project_manifest_write,
            commands::project_requirements,
            commands::project_requirements_apply,
            commands::project_requirements_declare,
            commands::service_dependencies,
            commands::container_stats_history,
            commands::containers_start_all,
            commands::containers_stop_all,
            commands::containers_restart_all,
            commands::compose_up_project,
            commands::compose_restart,
            commands::open_in_editor,
            commands::open_in_browser,
            commands::open_folder,
            commands::updater_status,
            commands::updater_offer,
            commands::websurface_start,
            commands::websurface_status,
            commands::websurface_stop,
            commands::licences_notice,
            commands::audit_trail,
            commands::audit_undo,
            commands::focus_plan,
            commands::focus_apply,
            commands::policy_status,
            commands::policy_compliance,
            commands::secrets_status,
            commands::secret_move,
            commands::secret_restore,
            commands::agents_status,
            commands::agents_install,
            commands::agents_remove,
            commands::rules_status,
            commands::rules_apply,
            commands::rules_remove,
            commands::tooling_status,
            commands::tooling_path_apply,
            commands::tooling_path_remove,
            commands::tooling_install,
            commands::tooling_remove,
            commands::system_accent,
            commands::project_verify,
            commands::project_lock,
            commands::project_php_set,
            commands::projects_build_all,
            commands::capture_status,
            commands::capture_arm,
            commands::capture_disarm,
            commands::project_components,
            commands::deps_report,
            commands::deps_advisories,
            commands::octane_status,
            commands::octane_auto_reload,
            commands::octane_reload,
            commands::dusk_plan,
            commands::dusk_apply,
            commands::dusk_trust,
            commands::dashboards_report,
            commands::worktree_passport_keys,
            commands::boost_status,
            commands::boost_register,
            commands::egress_report,
            commands::bisect_status,
            commands::bisect_start,
            commands::bisect_mark,
            commands::bisect_reset,
            commands::leaks_scan,
            commands::env_untrack,
            commands::usage_report,
            commands::logs_info,
            commands::diagnostics_bundle,
            commands::diagnostics_compare,
            commands::locale_get,
            commands::tray_relabel,
            commands::window_close_action,
            commands::apps_available,
            commands::prefs_get,
            commands::prefs_set,
            commands::project_dockerfile_preview,
            commands::generator_verify,
            commands::generate_with,
        ])
        .run(context)
        .expect("error while running StackVo");
}
