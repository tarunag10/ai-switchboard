#[cfg(test)]
pub(crate) mod test_support {
    pub(crate) fn skip_if_local_socket_unavailable() -> bool {
        match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => {
                drop(listener);
                false
            }
            Err(error) => {
                eprintln!("skipping local-socket test: loopback bind unavailable: {error}");
                true
            }
        }
    }

    pub(crate) fn skip_if_app_storage_unavailable() -> bool {
        let path = crate::storage::app_data_dir()
            .join("config")
            .join(format!(".harness-capability-{}", std::process::id()));
        match std::fs::create_dir_all(path.parent().expect("capability path parent"))
            .and_then(|_| std::fs::write(&path, b"capability"))
        {
            Ok(()) => {
                let _ = std::fs::remove_file(path);
                false
            }
            Err(error) => {
                eprintln!("skipping app-storage test: writable app storage unavailable: {error}");
                true
            }
        }
    }
}

mod activation_commands;
mod activity_commands;
mod activity_facts;
mod addon_commands;
mod agent_memory;
mod agent_memory_commands;
mod aider_provider_configs;
#[cfg(headroom_remote_services)]
mod analytics;
#[cfg(not(headroom_remote_services))]
#[path = "analytics_local.rs"]
mod analytics;
mod analytics_commands;
mod analytics_models;
mod analytics_normalization;
mod analytics_store;
mod app_services_commands;
mod app_update_commands;
mod backend_port;
mod bearer;
mod cache_compression_policy;
mod claude_cli;
mod claude_sessions;
mod cli_discovery;
mod cli_entry;
mod client_adapter_contract;
mod client_adapters;
mod client_claude_settings;
mod client_cleanup;
mod client_codex_setup;
mod client_connector_list;
mod client_connector_status;
mod client_connectors;
mod client_detection;
mod client_footprint;
mod client_integrations;
mod client_managed_config;
mod client_paths;
mod client_provider_configs;
mod client_rtk_integration;
mod client_setup_apply;
mod client_setup_commands;
mod client_setup_disable;
mod client_setup_sidecar;
mod client_setup_state;
mod client_setup_verify;
mod client_shell_setup;
mod client_sidecar_rollbacks;
mod codex_threads;
mod compression_commands;
mod connector_smoke;
mod content_free_observability;
mod context_provider;
mod continue_provider_configs;
mod cursor_native;
mod cursor_native_commands;
mod daily_briefing;
mod dashboard_commands;
mod dedicated_cleanup_rollback;
mod deepseek_harness;
mod device;
mod doctor;
mod dsh_context_prototype;
mod dsh_plugin_maturity;
mod endpoint_routing;
mod enterprise_evidence_chain;
mod external_open;
mod gateway_readiness;
mod goose_provider_configs;
mod headroom_advanced_settings;
mod headroom_learn;
mod inference_endpoint;
mod inference_endpoint_commands;
mod insights;
mod keychain;
mod learning_commands;
mod live_benchmark;
mod lmcache_promotion_gate;
mod local_mode;
mod logging;
mod managed_files;
mod mcp_registry;
mod memory_scrubber;
mod message_logging;
mod message_settings_commands;
mod models;
mod optimization;
mod optimization_addons_readiness;
mod optimization_commands;
mod optimization_engine;
mod oss_capabilities;
mod oss_commands;
mod oss_harness_replay;
mod platform_info;
mod plugin_promotion_gate;
mod ponytail_bundled;
mod port_conflict;
mod pricing;
mod pricing_commands;
mod process_runner;
mod prompt_compression_commands;
mod provider_billed_counterfactual;
mod provider_failover;
mod provider_presets;
mod provider_upstream_profiles;
mod proxy_intercept;
mod proxy_session_auth;
mod release_evidence;
mod repo_intelligence;
mod repo_intelligence_commands;
mod repo_map;
mod repo_memory_commands;
mod request_log;
mod rollback_commands;
mod route_plan;
mod runtime_boot_validation;
mod runtime_commands;
mod runtime_diagnostics;
mod runtime_distribution;
mod runtime_failure_reporting;
mod runtime_probe;
mod runtime_watchdog;
mod semantic_cache;
mod semantic_cache_experiment;
mod skills_inventory;
mod startup_error;
mod state;
mod storage;
mod switchboard_commands;
mod switchboard_identity;
mod tenant_policy;
mod token_xray;
mod tool_manager;
mod transport_observations;
mod tray_runtime;
#[cfg(test)]
mod tray_window;
mod usage_blocks;
mod usage_export;
mod vllm_benchmark_adapter;
mod workbench_kernel;

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

use chrono::Local;
use serde_json::{json, Value};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
#[cfg(target_os = "macos")]
use tauri::ActivationPolicy;
use tauri::{AppHandle, Window, WindowEvent};
use tauri::{Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

use crate::optimization_engine::{HeadroomOptimizationEngine, OptimizationEngine};
use crate::state::AppState;
pub(crate) use runtime_failure_reporting::{
    capture_headroom_start_failure, capture_upgrade_failure, classify_upgrade_error,
    endpoint_protection_hint_runtime, is_disk_full_signal, is_endpoint_protection_signal,
    UpgradeBootDiagnostics,
};
#[cfg(test)]
pub(crate) use runtime_failure_reporting::{
    endpoint_protection_hint_install, is_port_conflict_failure,
};

const SENTRY_DSN: Option<&str> = option_env!("HEADROOM_SENTRY_DSN");
const AUTOSTART_LAUNCH_ARG: &str = "--autostart";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuitSource {
    SettingsButton,
    TrayMenu,
}

impl QuitSource {
    fn label(self) -> &'static str {
        match self {
            Self::SettingsButton => "settings_button",
            Self::TrayMenu => "tray_menu",
        }
    }
}

// Guards the quit-time `clear_client_setups()` so it runs at most once per
// process. The exit handler fires for both `ExitRequested` and `Exit`, and a
// second `clear_client_setups()` call is destructive: its `disable_client_setup`
// loop wipes `remembered_clients` and then skips the snapshot re-save because
// `configured_clients` is already empty, leaving nothing for the next launch's
// `restore_client_setups()` to bring back.
static EXIT_CLEAR_DONE: AtomicBool = AtomicBool::new(false);

#[macro_use]
mod runtime_helpers;
#[macro_use]
mod tray_setup;

pub(crate) use runtime_helpers::*;
use tray_setup::*;

pub fn run() {
    let _sentry = if local_mode::enabled() {
        None
    } else {
        SENTRY_DSN.map(|dsn| {
            sentry::init((
                dsn,
                sentry::ClientOptions {
                    release: sentry::release_name!(),
                    attach_stacktrace: true,
                    ..Default::default()
                },
            ))
        })
    };

    // Initialize the panic-safe file logger after Sentry so warn!/error!
    // records flow into Sentry too. Failure here cannot abort startup.
    let _ = logging::init();

    let args = std::env::args().collect::<Vec<_>>();
    if let Some(exit_code) = cli_entry::handle_headless_cli(&args) {
        std::process::exit(exit_code);
    }

    // Raise the open-file soft limit to the hard limit. macOS launches GUI apps
    // with RLIMIT_NOFILE soft = 256, which the intercept proxy exhausts under
    // bursty load (each proxied request holds a client + backend FD), producing
    // EMFILE on accept(). The hard limit is far higher; the kernel clamps to
    // kern.maxfilesperproc if rlim_max is RLIM_INFINITY.
    #[cfg(unix)]
    unsafe {
        let mut lim = std::mem::zeroed::<libc::rlimit>();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 && lim.rlim_cur < lim.rlim_max {
            lim.rlim_cur = lim.rlim_max;
            let _ = libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
        }
    }

    #[cfg(target_os = "linux")]
    {
        let has_display =
            std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok();
        if !has_display {
            log::error!(
                "Headroom requires a graphical display. Set DISPLAY or WAYLAND_DISPLAY before launching."
            );
            std::process::exit(1);
        }
    }

    let state = AppState::new().expect("failed to create app state");

    #[cfg(target_os = "linux")]
    let autostart_plugin = tauri_plugin_autostart::Builder::new()
        .app_name("ai-switchboard")
        .args([AUTOSTART_LAUNCH_ARG])
        .build();
    #[cfg(not(target_os = "linux"))]
    let autostart_plugin = tauri_plugin_autostart::Builder::new()
        .args([AUTOSTART_LAUNCH_ARG])
        .build();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Second launch: focus the existing window and exit the new process.
            let _ = show_launcher_window(app);
        }))
        .plugin(autostart_plugin)
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_deep_link::init());

    builder
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                // AI Switchboard is a full Mac app with a normal Dock presence.
                // The tray icon remains a companion for quick access while the
                // main window is hidden, and closing a window does not stop the
                // optimization runtime.
                app.set_activation_policy(ActivationPolicy::Regular);
            }

            let launched_from_autostart = launched_from_autostart();
            // Autostart is opt-in. Users enable it explicitly from Settings,
            // which avoids triggering macOS's "Background item added" prompt
            // on first launch.

            app.manage(analytics::AnalyticsClient::new(
                app.package_info().version.to_string(),
            ));
            app.manage(TraySessionSavings(Mutex::new(0.0)));
            setup_tray(app.handle())?;
            spawn_tray_runtime_icon_updater(app.handle().clone());
            spawn_tray_savings_updater(app.handle().clone());
            runtime_watchdog::spawn_proxy_watchdog(app.handle().clone());
            activity_commands::spawn_activity_observer(app.handle().clone());
            spawn_claude_projects_warmer(app.handle().clone());
            let state: tauri::State<'_, AppState> = app.state();
            let app_handle = app.handle().clone();
            analytics::set_headroom_ai_version(
                &app_handle,
                state.tool_manager.installed_headroom_version(),
            );
            analytics::track_event(
                &app_handle,
                "app_started",
                Some(json!({
                    "launch_experience": state.launch_experience_label(),
                    "launch_count": state.launch_count(),
                    "runtime_installed": state.tool_manager.python_runtime_installed(),
                    "autostart_launch": launched_from_autostart
                })),
            );
            // Wire up the bearer-triggered identity-pusher worker. The
            // intercept thread sends a signal here every time it captures a
            // bearer whose value differs from what was previously in the
            // slot; the worker calls `pricing::warm_and_push_identity`,
            // which warms the OAuth profile cache and posts the populated
            // IdentityPayload to `desktop/grace/start`. Throttled to one
            // OAuth fetch per 24 h once the identity is complete.
            //
            // Each iteration is wrapped in `catch_unwind` so a panic inside
            // the HTTP / parsing stack doesn't silently kill the worker
            // thread (which would leave bearer signals piling up in the
            // channel forever). On panic we log + report and resume the
            // recv loop on the next signal.
            let (fresh_bearer_tx, fresh_bearer_rx) = std::sync::mpsc::channel::<()>();
            state.set_fresh_bearer_notifier(fresh_bearer_tx.clone());
            let app_handle_for_pusher = app.handle().clone();
            std::thread::Builder::new()
                .name("identity-pusher".into())
                .spawn(move || {
                    while fresh_bearer_rx.recv().is_ok() {
                        // Coalesce: drain any signals that piled up while
                        // we were processing the previous one.
                        while fresh_bearer_rx.try_recv().is_ok() {}
                        let app_handle = app_handle_for_pusher.clone();
                        let result =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                                let state: tauri::State<'_, AppState> = app_handle.state();
                                pricing::warm_and_push_identity(&state);
                            }));
                        if result.is_err() {
                            log::error!(
                                "identity-pusher worker panicked during warm_and_push_identity"
                            );
                            sentry::capture_message(
                                "identity-pusher worker panicked",
                                sentry::Level::Error,
                            );
                        }
                    }
                })
                .expect("spawn identity pusher");

            let wants_headroom = switchboard_commands::saved_switchboard_mode_wants_headroom();
            if wants_headroom {
                // Start the intercept layer before anything else touches port 6767.
                state.ensure_proxy_intercept_running();
            }
            if state.should_present_on_launch() && !launched_from_autostart {
                let _ = show_launcher_window(app.handle());
            }
            if wants_headroom && state.tool_manager.python_runtime_installed() {
                state.set_runtime_starting(true);
            }
            // Strip noisy traffic_learner error_recovery patterns before the
            // proxy starts re-flushing them. See memory_scrubber for context.
            std::thread::spawn(|| {
                memory_scrubber::scrub_all(&headroom_memory_db_path());
            });
            std::thread::spawn(move || {
                let state: tauri::State<'_, AppState> = app_handle.state();
                state.warm_runtime_on_launch(&app_handle);
            });
            if wants_headroom {
                // Restore previously connected client integrations in the background.
                std::thread::spawn(|| {
                    client_adapters::restore_client_setups();
                    // restore_client_setups only retags Codex threads back to the
                    // headroom provider for clients in `remembered_clients`, which a
                    // plain Cmd-Q / dock quit / app-update restart never populates
                    // (only pause and the Settings "Quit" do). Those exit paths still
                    // run the quit-time headroom->openai retag, so without this the
                    // Codex history menu stays empty after an update restart. Mirror
                    // the quit retag whenever Codex is still configured.
                    if client_adapters::is_codex_enabled() {
                        codex_threads::retag_codex_threads_to_headroom();
                    }
                });
            }

            // headroom:// deep link — Polar's checkout success page redirects
            // here. Triggers an immediate pricing refresh so the gate releases
            // within seconds of payment instead of waiting for the 5s poll.
            use tauri_plugin_deep_link::DeepLinkExt;
            let deep_link_app = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                // NOTE: never call `eprintln!`/`println!` here. When macOS
                // launches the app fresh via a URL scheme, stderr is not
                // connected to a valid fd and any stdio write panics with
                // EIO. Use `log::*` (panic-safe file logger) instead.
                //
                // This callback is invoked synchronously from tao's
                // `application:openURLs:` handler, which is `extern "C"` —
                // any panic that escapes here aborts the whole process via
                // `panic_cannot_unwind`. Wrap the body in `catch_unwind` so
                // an internal failure degrades gracefully instead.
                let deep_link_app = deep_link_app.clone();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for url in event.urls() {
                        if url.scheme() == "headroom" {
                            let app_handle = deep_link_app.clone();
                            let _ = show_launcher_window(&app_handle);
                            // Run the reconciliation on a worker thread — the
                            // deep-link callback is on the main thread and we
                            // don't want pricing's blocking HTTP call there.
                            std::thread::spawn(move || {
                                let state: tauri::State<'_, AppState> = app_handle.state();
                                match pricing::get_pricing_status(&state) {
                                    Ok(status) => {
                                        state.apply_pricing_gate_status(&status);
                                        state
                                            .apply_codex_pricing_gate_status(status.codex.as_ref());
                                        let _ = app_handle.emit("pricing-refreshed", &status);
                                    }
                                    Err(err) => {
                                        sentry::capture_message(
                                            &format!("deep link pricing refresh failed: {err}"),
                                            sentry::Level::Warning,
                                        );
                                    }
                                }
                            });
                            // Only handle the first headroom:// URL in the batch.
                            break;
                        }
                    }
                }));
                if result.is_err() {
                    sentry::capture_message("deep link callback panicked", sentry::Level::Error);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| handle_window_event(window, event))
        .manage(state)
        .manage(app_update_commands::PendingAppUpdate(Mutex::new(None)))
        .invoke_handler(tauri::generate_handler![
            agent_memory_commands::get_agent_memory_snapshot,
            agent_memory_commands::preview_agent_memory_compaction,
            agent_memory_commands::prepare_agent_memory_session_handoff,
            agent_memory_commands::apply_agent_memory_compaction,
            agent_memory_commands::rollback_agent_memory_compaction,
            analytics_commands::get_token_xray_snapshot,
            analytics_commands::get_token_xray_live_update,
            analytics_commands::get_daily_usage_briefing,
            analytics_commands::export_daily_usage_briefing,
            analytics_commands::list_daily_usage_briefings,
            analytics_commands::list_usage_analytics_events,
            analytics_commands::preview_clear_usage_analytics,
            analytics_commands::clear_usage_analytics,
            gateway_readiness::get_gateway_readiness,
            inference_endpoint_commands::list_inference_endpoints,
            inference_endpoint_commands::add_inference_endpoint,
            inference_endpoint_commands::verify_inference_endpoint,
            inference_endpoint_commands::select_inference_endpoint,
            inference_endpoint_commands::disable_inference_endpoint,
            optimization_addons_readiness::get_optimization_addon_readiness,
            dashboard_commands::get_dashboard_state,
            dashboard_commands::get_savings_attribution_events,
            dashboard_commands::get_savings_attribution_counters,
            dashboard_commands::record_measured_savings_attribution,
            dashboard_commands::record_provider_billed_counterfactual,
            dashboard_commands::get_provider_billed_usage_snapshot,
            rollback_commands::preview_managed_config_apply,
            rollback_commands::execute_managed_config_apply,
            rollback_commands::preview_managed_rollback,
            rollback_commands::execute_managed_rollback,
            rollback_commands::preview_dedicated_cleanup_rollback,
            rollback_commands::execute_dedicated_cleanup_rollback,
            rollback_commands::get_managed_footprint,
            rollback_commands::get_uninstall_dry_run_report,
            rollback_commands::preview_managed_rollback_undo_all,
            rollback_commands::execute_managed_rollback_undo_all,
            repo_intelligence_commands::build_repo_intelligence_summary,
            repo_intelligence_commands::get_latest_repo_intelligence_summary,
            repo_intelligence_commands::get_repo_intelligence_context_pack,
            repo_intelligence_commands::search_repo_intelligence_symbols,
            repo_intelligence_commands::get_repo_intelligence_dependents,
            repo_intelligence_commands::get_repo_intelligence_manifest,
            repo_intelligence_commands::clear_repo_intelligence_summary,
            repo_intelligence_commands::get_repo_manifest,
            repo_map::preflight_repo_map,
            repo_map::generate_repo_map,
            repo_map::cancel_repo_map_generation,
            repo_map::open_repo_map_artifact,
            repo_intelligence_commands::get_repo_pack,
            repo_intelligence_commands::get_agent_handoff,
            repo_intelligence_commands::get_index_freshness,
            repo_intelligence_commands::clear_repo_index,
            app_update_commands::get_app_update_configuration,
            release_evidence::load_release_readiness_report,
            release_evidence::refresh_release_readiness_report,
            release_evidence::run_release_evidence_command,
            app_update_commands::check_for_app_update,
            app_update_commands::install_app_update,
            app_update_commands::restart_app,
            app_update_commands::show_app_update_notification,
            show_notification,
            addon_commands::install_addon,
            addon_commands::convert_markitdown_file,
            addon_commands::set_addon_enabled,
            addon_commands::uninstall_addon,
            addon_commands::get_leanctx_sidecar_status,
            activation_commands::validate_selective_activation_selection,
            activation_commands::get_selective_activation_selection,
            activation_commands::get_selective_activation_recovery,
            activation_commands::save_selective_activation_selection,
            activation_commands::activate_selected_tools,
            activation_commands::rollback_selective_activation,
            activation_commands::get_repo_pack_compression_preference,
            activation_commands::set_repo_pack_compression_preference,
            semantic_cache::get_semantic_cache_status,
            semantic_cache::get_response_cache_diagnostics,
            semantic_cache::set_semantic_cache_enabled,
            semantic_cache::clear_semantic_cache,
            semantic_cache::clear_response_cache,
            semantic_cache::get_semantic_cache_stats,
            semantic_cache::clear_semantic_cache_namespace,
            semantic_cache::set_semantic_cache_v2_enabled,
            proxy_session_auth::get_proxy_session_auth_status,
            proxy_session_auth::set_proxy_session_auth_enforce,
            cursor_native_commands::get_cursor_native_schema_assessment,
            addon_commands::set_caveman_level,
            repo_memory_commands::install_repo_memory_mcp,
            repo_memory_commands::start_repo_memory_mcp,
            repo_memory_commands::stop_repo_memory_mcp,
            runtime_commands::bootstrap_runtime,
            runtime_commands::start_bootstrap,
            runtime_commands::get_bootstrap_progress,
            runtime_commands::get_runtime_upgrade_progress,
            runtime_commands::retry_runtime_upgrade,
            runtime_commands::retry_runtime_upgrade_with_rebuild,
            runtime_commands::dismiss_runtime_upgrade_failure,
            runtime_commands::get_runtime_status,
            switchboard_commands::get_switchboard_state,
            switchboard_commands::get_doctor_report,
            switchboard_commands::run_doctor_repair,
            switchboard_commands::set_switchboard_mode,
            switchboard_commands::set_savings_mode,
            activity_commands::get_headroom_logs,
            activity_commands::get_headroom_request_count,
            activity_commands::get_headroom_request_counts_by_agent,
            optimization_commands::get_optimization_snapshot,
            optimization_commands::get_transport_observations,
            oss_commands::get_request_log_summary,
            oss_commands::export_request_log,
            oss_commands::get_provider_presets,
            oss_commands::get_provider_failover_policy,
            oss_commands::save_provider_failover_policy,
            oss_commands::preview_provider_failover_plan,
            oss_commands::get_mcp_registry_snapshot,
            oss_commands::get_skills_prompts_inventory,
            oss_commands::get_usage_block_snapshot,
            oss_commands::get_usage_alert_settings,
            oss_commands::save_usage_alert_settings,
            oss_commands::export_savings_ledger,
            platform_info::get_platform_info,
            prompt_compression_commands::compress_text,
            prompt_compression_commands::estimate_switchboard_tokens,
            prompt_compression_commands::get_compression_engine_info,
            oss_harness_replay::replay_redacted_route_events,
            oss_harness_replay::list_oss_harness_replay_references,
            oss_harness_replay::resolve_oss_harness_replay_reference,
            workbench_kernel::create_workbench_session,
            workbench_kernel::list_workbench_sessions,
            workbench_kernel::get_workbench_session,
            workbench_kernel::export_workbench_session,
            workbench_kernel::transition_workbench_session,
            workbench_kernel::fork_workbench_session,
            workbench_kernel::prepare_workbench_run_plan,
            workbench_kernel::get_workbench_plan_head_correlation_summary,
            workbench_kernel::issue_workbench_process_start_grant,
            workbench_kernel::list_workbench_process_start_grants,
            workbench_kernel::revoke_workbench_process_start_grant,
            workbench_kernel::admit_workbench_process,
            workbench_kernel::list_workbench_process_admissions,
            workbench_kernel::derive_workbench_process_admission_eligibility,
            workbench_kernel::get_workbench_capability_projection,
            optimization_commands::run_preemptive_compaction,
            optimization_commands::get_optimization_action_policy,
            optimization_commands::set_optimization_action_policy,
            optimization_commands::get_model_routing_experiment_policy,
            optimization_commands::set_model_routing_experiment_policy,
            optimization_commands::get_model_routing_policy_presets,
            optimization_commands::get_model_routing_effective_stage_receipt,
            optimization_commands::validate_model_routing,
            optimization_commands::record_model_routing_evidence,
            optimization_commands::issue_model_routing_completion_handle,
            optimization_commands::complete_model_routing_completion,
            optimization_commands::list_model_routing_decision_references,
            optimization_commands::resolve_model_routing_decision_reference,
            optimization_commands::export_model_routing_evidence_for_handle,
            activity_commands::get_rtk_activity,
            activity_commands::get_tool_logs,
            activity_commands::get_claude_code_projects,
            activity_commands::get_claude_usage,
            pricing_commands::get_headroom_pricing_status,
            pricing_commands::request_headroom_auth_code,
            pricing_commands::verify_headroom_auth_code,
            pricing_commands::sign_out_headroom_account,
            pricing_commands::activate_headroom_account,
            pricing_commands::create_headroom_checkout_session,
            pricing_commands::change_headroom_subscription_plan,
            pricing_commands::reactivate_headroom_subscription,
            pricing_commands::get_headroom_billing_portal_url,
            activity_commands::get_activity_feed,
            message_settings_commands::get_message_logging_settings,
            message_settings_commands::set_message_logging_settings,
            message_settings_commands::enable_full_message_logging,
            message_settings_commands::disable_full_message_logging,
            message_settings_commands::purge_message_logs,
            message_settings_commands::get_codex_thread_retagging_settings,
            message_settings_commands::set_codex_thread_retagging_settings,
            message_settings_commands::restore_codex_thread_db_backup,
            learning_commands::list_live_learnings,
            learning_commands::list_live_learnings_for_projects,
            learning_commands::delete_live_learning,
            learning_commands::list_applied_patterns,
            learning_commands::list_applied_patterns_for_projects,
            learning_commands::delete_applied_pattern,
            learning_commands::get_headroom_learn_status,
            learning_commands::get_headroom_learn_prereq_status,
            learning_commands::start_headroom_learn,
            activity_commands::get_transformations_feed,
            compression_commands::get_compression_profile,
            compression_commands::set_compression_profile,
            compression_commands::clear_compression_profile_command,
            compression_commands::get_provider_upstream_profiles,
            compression_commands::set_provider_upstream_profiles,
            compression_commands::clear_provider_upstream_profiles_command,
            compression_commands::test_provider_upstream_profile,
            compression_commands::get_headroom_content_class_stats,
            compression_commands::get_headroom_advanced_settings,
            compression_commands::set_headroom_advanced_settings,
            client_setup_commands::apply_client_setup,
            client_setup_commands::verify_client_setup,
            connector_smoke::run_connector_smoke_test,
            client_setup_commands::get_client_connectors,
            client_setup_commands::disable_client_setup,
            client_setup_commands::clear_client_setups,
            pause_headroom,
            start_headroom,
            force_restart_headroom,
            app_services_commands::track_analytics_event,
            show_dashboard_window,
            app_services_commands::open_headroom_dashboard,
            app_services_commands::open_external_link,
            app_services_commands::submit_contact_request,
            hide_launcher_animated,
            complete_setup_wizard,
            accept_terms,
            get_autostart_enabled,
            set_autostart_enabled,
            set_rtk_enabled,
            uninstall_and_quit,
            quit_headroom,
            #[cfg(debug_assertions)]
            switchboard_commands::debug_force_proxy_bypass
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if matches!(
                &event,
                tauri::RunEvent::Reopen {
                    has_visible_windows: false,
                    ..
                }
            ) {
                if onboarding_complete(app) {
                    let _ = hide_launcher_window(app);
                    let _ = show_main_window(app);
                } else {
                    let _ = show_launcher_window(app);
                }
            }

            // Tear down the proxy on every exit path (Cmd-Q, dock quit, signal,
            // or our explicit quit/restart commands). Without this, the proxy
            // outlives the desktop and the next launch reuses an orphan.
            if matches!(
                event,
                tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
            ) {
                let state: tauri::State<'_, AppState> = app.state();
                state.stop_headroom();
                state.tool_manager.stop_leanctx();
                // Gracefully reverse every client's base-URL override (and shell
                // blocks) on quit so Claude Code / Codex fall back to talking
                // directly to their native providers while Headroom is not
                // running, instead of pointing at a now-dead proxy on 6767. The
                // snapshot is remembered so the next launch's
                // restore_client_setups re-applies it. Guarded to run once: the
                // exit handler fires for both ExitRequested and Exit, and a
                // second clear_client_setups wipes the remembered snapshot.
                if !EXIT_CLEAR_DONE.swap(true, Ordering::AcqRel) {
                    if let Err(err) = client_adapters::clear_client_setups() {
                        log::warn!("exit: clear_client_setups failed: {err}");
                    }
                }
                // Hand Codex threads back to the native provider so its history
                // menu stays whole while Headroom is not running. Cmd-Q / dock
                // quit / signals skip exit_headroom -> clear_client_setups, so
                // this is the only retag they get; the next launch re-applies the
                // headroom tag via restore_client_setups. Best-effort.
                codex_threads::retag_codex_threads_to_native();
            }
        });
}

pub fn headroom_memory_db_path() -> std::path::PathBuf {
    crate::storage::memory_db_path(&crate::storage::app_data_dir())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
