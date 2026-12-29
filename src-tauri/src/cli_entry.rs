use crate::{
    client_adapters, client_footprint, codex_threads, message_logging, storage, tool_manager,
};

pub(crate) fn handle_headless_cli(args: &[String]) -> Option<i32> {
    if args.iter().any(|arg| arg == "--print-managed-footprint") {
        match serde_json::to_string_pretty(&client_footprint::get_managed_footprint()) {
            Ok(report) => {
                println!("{report}");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to build managed footprint report: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--uninstall-dry-run") {
        match serde_json::to_string_pretty(&client_footprint::uninstall_dry_run_report()) {
            Ok(report) => {
                println!("{report}");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to build uninstall dry-run report: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--disable-routing") {
        match client_adapters::clear_client_setups() {
            Ok(()) => {
                println!("disabled managed routing");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to disable managed routing: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--disable-rtk") {
        let runtime = tool_manager::ManagedRuntime::bootstrap_root(&storage::app_data_dir());
        match client_adapters::set_rtk_enabled(
            false,
            &runtime.bin_dir.join("rtk"),
            &runtime.venv_dir.join("bin").join("python"),
        ) {
            Ok(()) => {
                println!("disabled managed RTK integration");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to disable RTK integration: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--disable-markitdown") {
        let runtime = tool_manager::ManagedRuntime::bootstrap_root(&storage::app_data_dir());
        match client_adapters::disable_markitdown_integration(&runtime.bin_dir.join("markitdown")) {
            Ok(changed) => {
                println!("disabled managed MarkItDown integration changed={changed}");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to disable MarkItDown integration: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--disable-caveman") {
        match client_adapters::disable_caveman_integration() {
            Ok(changed) => {
                println!("disabled managed Caveman integration changed={changed}");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to disable Caveman integration: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--uninstall-managed-config") {
        let removed = client_adapters::perform_full_cleanup();
        match serde_json::to_string_pretty(&removed) {
            Ok(report) => {
                println!("{report}");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to serialize cleanup report: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--purge-logs") {
        let activity_facts = storage::config_file(&storage::app_data_dir(), "activity-facts.json");
        match serde_json::to_string_pretty(&message_logging::purge_message_logs(&activity_facts)) {
            Ok(report) => {
                println!("{report}");
                return Some(0);
            }
            Err(err) => {
                eprintln!("failed to serialize log purge report: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--doctor-reset") {
        let routing = client_adapters::clear_client_setups();
        let activity_facts = storage::config_file(&storage::app_data_dir(), "activity-facts.json");
        let purge = message_logging::purge_message_logs(&activity_facts);
        match routing {
            Ok(()) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&purge)
                        .unwrap_or_else(|_| "{\"logsPurged\":true}".to_string())
                );
                return Some(0);
            }
            Err(err) => {
                eprintln!("doctor reset partially failed while disabling routing: {err}");
                return Some(1);
            }
        }
    }

    if let Some(index) = args
        .iter()
        .position(|arg| arg == "--restore-codex-thread-db-backup")
    {
        let Some(path) = args.get(index + 1) else {
            eprintln!("missing path for --restore-codex-thread-db-backup");
            return Some(2);
        };
        match codex_threads::restore_codex_thread_db_backup(path) {
            Ok(result) => match serde_json::to_string_pretty(&result) {
                Ok(report) => {
                    println!("{report}");
                    return Some(0);
                }
                Err(err) => {
                    eprintln!("failed to serialize Codex restore result: {err}");
                    return Some(1);
                }
            },
            Err(err) => {
                eprintln!("failed to restore Codex thread DB backup: {err}");
                return Some(1);
            }
        }
    }

    if args.iter().any(|arg| arg == "--print-request-log-summary") {
        let summary =
            crate::request_log::summarize(&crate::transport_observations::global().snapshot());
        return Some(print_json(&summary, "request log summary"));
    }

    if let Some(index) = args.iter().position(|arg| arg == "--export-request-log") {
        let Some(format) = args.get(index + 1) else {
            eprintln!("missing format for --export-request-log (json, jsonl, or csv)");
            return Some(2);
        };
        let observations = crate::transport_observations::global().snapshot();
        let rendered = match format.to_ascii_lowercase().as_str() {
            "json" => serde_json::to_string_pretty(&observations)
                .map_err(|err| format!("serializing request log: {err}")),
            "jsonl" => Ok(crate::request_log::export_jsonl(&observations)),
            "csv" => Ok(crate::request_log::export_csv(&observations)),
            other => Err(format!(
                "unsupported request log format '{other}' (expected json, jsonl, or csv)"
            )),
        };
        return Some(print_text(rendered, "request log"));
    }

    if args.iter().any(|arg| arg == "--print-provider-presets") {
        let presets = crate::provider_presets::builtin_provider_presets();
        return Some(print_json(&presets, "provider presets"));
    }

    if args.iter().any(|arg| arg == "--print-provider-failover") {
        return Some(
            match crate::provider_failover::load_policy(&storage::app_data_dir()) {
                Ok(policy) => print_json(&policy, "failover policy"),
                Err(err) => {
                    eprintln!("failed to load failover policy: {err}");
                    1
                }
            },
        );
    }

    if args.iter().any(|arg| arg == "--print-mcp-registry") {
        let snapshot = crate::mcp_registry::build_snapshot(&crate::client_paths::home_dir());
        return Some(print_json(&snapshot, "MCP registry"));
    }

    if args.iter().any(|arg| arg == "--print-skills-inventory") {
        let snapshot = crate::skills_inventory::build_snapshot(&crate::client_paths::home_dir());
        return Some(print_json(&snapshot, "skills inventory"));
    }

    if args.iter().any(|arg| arg == "--print-usage-blocks") {
        return Some(
            match crate::usage_blocks::snapshot_from_local_events(chrono::Utc::now()) {
                Ok(snapshot) => print_json(&snapshot, "usage blocks"),
                Err(err) => {
                    eprintln!("failed to build usage block snapshot: {err}");
                    1
                }
            },
        );
    }

    if let Some(index) = args.iter().position(|arg| arg == "--export-savings-ledger") {
        let Some(format) = args.get(index + 1) else {
            eprintln!("missing format for --export-savings-ledger (json or csv)");
            return Some(2);
        };
        let rendered = crate::usage_export::load_local_events().and_then(|events| {
            match format.to_ascii_lowercase().as_str() {
                "json" => crate::usage_export::export_events_json(&events),
                "csv" => Ok(crate::usage_export::export_events_csv(&events)),
                other => Err(format!(
                    "unsupported savings ledger format '{other}' (expected json or csv)"
                )),
            }
        });
        return Some(print_text(rendered, "savings ledger"));
    }

    if args
        .iter()
        .any(|arg| arg == "--print-compression-engine-info")
    {
        let info = switchboard_core::prompt_compression::engine_info();
        return Some(print_json(&info, "compression engine info"));
    }

    if let Some(index) = args.iter().position(|arg| arg == "--compress-text") {
        let Some(text) = args.get(index + 1) else {
            eprintln!("missing text for --compress-text");
            return Some(2);
        };
        let mut options = switchboard_core::prompt_compression::CompressionOptions::default();
        if let Some(mode_index) = args.iter().position(|arg| arg == "--compression-mode") {
            let Some(mode) = args.get(mode_index + 1) else {
                eprintln!("missing mode for --compression-mode (lossless, balanced, aggressive)");
                return Some(2);
            };
            options.mode = match mode.to_ascii_lowercase().as_str() {
                "lossless" => switchboard_core::prompt_compression::CompressionMode::Lossless,
                "balanced" => switchboard_core::prompt_compression::CompressionMode::Balanced,
                "aggressive" => switchboard_core::prompt_compression::CompressionMode::Aggressive,
                other => {
                    eprintln!("unknown compression mode '{other}'");
                    return Some(2);
                }
            };
        }
        if let Some(budget_index) = args.iter().position(|arg| arg == "--token-budget") {
            let Some(raw) = args.get(budget_index + 1) else {
                eprintln!("missing value for --token-budget");
                return Some(2);
            };
            match raw.parse::<u64>() {
                Ok(value) => options.token_budget = Some(value),
                Err(_) => {
                    eprintln!("invalid token budget '{raw}'");
                    return Some(2);
                }
            }
        }
        let rendered = serde_json::to_string_pretty(
            &switchboard_core::prompt_compression::compress_prompt(text, options),
        )
        .map_err(|err| format!("serializing compression result: {err}"));
        return Some(print_text(rendered, "compression result"));
    }

    None
}

fn print_json<T: serde::Serialize>(value: &T, label: &str) -> i32 {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(err) => {
            eprintln!("failed to serialize {label}: {err}");
            1
        }
    }
}

fn print_text(rendered: Result<String, String>, label: &str) -> i32 {
    match rendered {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(err) => {
            eprintln!("failed to export {label}: {err}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::handle_headless_cli;

    #[test]
    fn ignores_non_headless_args() {
        let args = vec!["mac-ai-switchboard".to_string(), "--normal".to_string()];

        assert_eq!(handle_headless_cli(&args), None);
    }

    #[test]
    fn restore_codex_backup_requires_path() {
        let args = vec![
            "mac-ai-switchboard".to_string(),
            "--restore-codex-thread-db-backup".to_string(),
        ];

        assert_eq!(handle_headless_cli(&args), Some(2));
    }
}
