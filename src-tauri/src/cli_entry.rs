use crate::{
    client_adapters, client_footprint, codex_threads, message_logging, storage, tool_manager,
};

pub(crate) fn handle_headless_cli(args: &[String]) -> Option<i32> {
    // Dispatch compression before scanning any legacy maintenance flags. The
    // payload is untrusted data, even when it exactly equals a command flag.
    if let Some(code) = handle_compression_cli(args) {
        return Some(code);
    }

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

    None
}

/// Compression arguments form an isolated command grammar. Never scan the
/// payload for flags or dispatch mixed compression/maintenance commands.
fn handle_compression_cli(args: &[String]) -> Option<i32> {
    use switchboard_core::prompt_compression::{
        compress_prompt, engine_info, CompressionMode, CompressionOptions,
    };

    match args.get(1).map(String::as_str) {
        Some("--print-compression-engine-info") => {
            if args.len() != 2 {
                eprintln!("compression engine info takes no additional arguments");
                return Some(2);
            }
            return Some(print_json(&engine_info(), "compression engine info"));
        }
        Some("--compress-text") => {}
        _ => {
            if args.iter().skip(1).any(|arg| {
                matches!(
                    arg.as_str(),
                    "--compress-text" | "--print-compression-engine-info"
                )
            }) {
                eprintln!("compression command must be the first argument");
                return Some(2);
            }
            return None;
        }
    }
    let Some(text) = args.get(2) else {
        eprintln!("missing text for --compress-text");
        return Some(2);
    };
    let mut options = CompressionOptions::default();
    let mut seen_mode = false;
    let mut seen_budget = false;
    let mut flags = args.iter().skip(3);
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--compression-mode" if !seen_mode => {
                seen_mode = true;
                options.mode = match flags
                    .next()
                    .map(|mode| mode.to_ascii_lowercase())
                    .as_deref()
                {
                    Some("lossless") => CompressionMode::Lossless,
                    Some("balanced") => CompressionMode::Balanced,
                    Some("aggressive") => CompressionMode::Aggressive,
                    _ => {
                        eprintln!("invalid or missing compression mode");
                        return Some(2);
                    }
                };
            }
            "--token-budget" if !seen_budget => {
                seen_budget = true;
                match flags.next().and_then(|raw| raw.parse::<u64>().ok()) {
                    Some(value) if value > 0 => options.token_budget = Some(value),
                    _ => {
                        eprintln!("token budget must be a positive whole number");
                        return Some(2);
                    }
                }
            }
            _ => {
                eprintln!("unexpected or duplicate compression argument");
                return Some(2);
            }
        }
    }
    let result = compress_prompt(text, options);
    let admitted = result.is_admitted();
    let code = print_json(&result, "compression result");
    if code == 0 && !admitted {
        eprintln!("compression not admitted: preservation or budget requirement not met");
        return Some(3);
    }
    Some(code)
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

    #[test]
    fn compression_cli_refuses_over_budget_prompt() {
        let args = [
            "mac-ai-switchboard",
            "--compress-text",
            "Never deploy without approval.",
            "--compression-mode",
            "aggressive",
            "--token-budget",
            "1",
        ]
        .map(str::to_string);
        assert_eq!(handle_headless_cli(&args), Some(3));
    }

    #[test]
    fn compression_cli_accepts_verified_prompt() {
        let args = [
            "mac-ai-switchboard",
            "--compress-text",
            "Never deploy without approval.",
            "--token-budget",
            "1000",
        ]
        .map(str::to_string);
        assert_eq!(handle_headless_cli(&args), Some(0));
    }
    #[test]
    fn compression_cli_does_not_dispatch_prompt_text_as_flags() {
        // Test the isolated parser, not maintenance handlers that can write
        // state. A valid literal flag must be treated as a prompt.
        for payload in [
            "--doctor-reset",
            "--disable-routing",
            "--token-budget",
            "--compress-text",
        ] {
            let args = ["mac-ai-switchboard", "--compress-text", payload].map(str::to_string);
            assert_eq!(super::handle_compression_cli(&args), Some(0));
        }
    }

    #[test]
    fn compression_cli_rejects_ambiguous_or_duplicate_commands() {
        for args in [
            vec![
                "mac-ai-switchboard",
                "--doctor-reset",
                "--compress-text",
                "hello",
            ],
            vec![
                "mac-ai-switchboard",
                "--compress-text",
                "hello",
                "--doctor-reset",
            ],
            vec![
                "mac-ai-switchboard",
                "--compress-text",
                "hello",
                "--token-budget",
                "0",
            ],
            vec![
                "mac-ai-switchboard",
                "--compress-text",
                "hello",
                "--compression-mode",
                "lossless",
                "--compression-mode",
                "aggressive",
            ],
            vec![
                "mac-ai-switchboard",
                "--print-compression-engine-info",
                "--doctor-reset",
            ],
        ] {
            let args: Vec<String> = args.into_iter().map(str::to_string).collect();
            assert_eq!(super::handle_compression_cli(&args), Some(2));
        }
    }
}
