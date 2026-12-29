use super::*;

pub(super) fn planned_connector_dossier(agent_id: &str) -> Option<PlannedConnectorDossier> {
    match agent_id {
        "gemini" => Some(PlannedConnectorDossier {
            id: "gemini_cli",
            name: "Gemini CLI",
            config_path_strategy:
                "Detect PATH: gemini first, then probe documented provider settings or shell flags read-only.",
            account_caveat:
                "Model and account compatibility must be reported before routing; no account tokens are stored.",
            rollback_strategy:
                "Restore the previous provider settings or remove only Switchboard-managed shell routing.",
        }),
        "opencode" => Some(PlannedConnectorDossier {
            id: "opencode",
            name: "OpenCode",
            config_path_strategy:
                "Detect PATH: opencode, then identify the active provider config path before any write.",
            account_caveat:
                "Secrets stay in the user's existing provider store and must not be copied into Switchboard state.",
            rollback_strategy:
                "Restore the timestamped provider-config backup and clear managed environment overrides.",
        }),
        "cursor" => Some(PlannedConnectorDossier {
            id: "cursor",
            name: "Cursor",
            config_path_strategy:
                "Find the active Cursor app/profile settings surface before reading user settings.",
            account_caveat:
                "Account-specific model choices remain user-controlled until Doctor can explain compatibility.",
            rollback_strategy:
                "Restore the exact profile settings backup without touching extension-managed secrets.",
        }),
        "grok" => Some(PlannedConnectorDossier {
            id: "grok_cli",
            name: "Grok / xAI CLI",
            config_path_strategy:
                "Use the documented ~/.grok/config.toml [endpoints] surface while retaining PATH: grok or PATH: xai detection; manage only models_base_url.",
            account_caveat:
                "XAI_API_KEY/login, account state, and model selection remain user-owned and are never copied into Switchboard state.",
            rollback_strategy:
                "Restore the ~/.grok/config.toml sibling backup and remove only the managed endpoint marker.",
        }),
        "aider" => Some(PlannedConnectorDossier {
            id: "aider",
            name: "Aider",
            config_path_strategy:
                "Detect PATH: aider and prefer a one-launch environment wrapper over saved config edits.",
            account_caveat:
                "Existing provider secrets remain in the user's shell or provider config and are never copied.",
            rollback_strategy:
                "Drop the wrapper environment and leave the user's Aider/provider files unchanged.",
        }),
        "continue" => Some(PlannedConnectorDossier {
            id: "continue",
            name: "Continue",
            config_path_strategy:
                "Open or parse the Continue config folder only after preserving unknown provider fields.",
            account_caveat:
                "Provider credentials and account selections stay visible and user-owned during guided setup.",
            rollback_strategy:
                "Restore the exact config backup or remove only the marked Switchboard provider entry.",
        }),
        "goose" => Some(PlannedConnectorDossier {
            id: "goose",
            name: "Goose",
            config_path_strategy:
                "Detect PATH: goose and inspect Goose provider/MCP surfaces read-only before handoff.",
            account_caveat:
                "Provider account state remains outside Switchboard until compatibility checks are explicit.",
            rollback_strategy:
                "Remove managed provider routing while preserving unrelated Goose MCP configuration.",
        }),
        "qwen" => Some(PlannedConnectorDossier {
            id: "qwen_code",
            name: "Qwen Code",
            config_path_strategy:
                "Detect PATH: qwen-code or PATH: qwen, then probe provider/model settings read-only.",
            account_caveat:
                "Qwen account and model compatibility must be verified without editing config.",
            rollback_strategy:
                "Remove managed shell routing and restore provider settings from the exact backup.",
        }),
        "amazonq" => Some(PlannedConnectorDossier {
            id: "amazon_q",
            name: "Amazon Q Developer CLI",
            config_path_strategy:
                "Detect PATH: q and avoid reading AWS credentials, SSO caches, or profile secrets.",
            account_caveat:
                "AWS profile, SSO, and credential state must remain outside Switchboard storage.",
            rollback_strategy:
                "Remove managed routing without modifying AWS config, credentials, SSO cache, or profiles.",
        }),
        "windsurf" => Some(PlannedConnectorDossier {
            id: "windsurf",
            name: "Windsurf",
            config_path_strategy:
                "Detect the Windsurf app and active settings location before applying managed editor settings routing.",
            account_caveat:
                "Switchboard preserves unrelated account and model settings while managing only its editor settings routing block.",
            rollback_strategy:
                "Restore the active settings backup and remove only Switchboard-managed editor settings routing entries.",
        }),
        "zed" => Some(PlannedConnectorDossier {
            id: "zed_ai",
            name: "Zed AI",
            config_path_strategy:
                "Detect the Zed app settings file at ~/.config/zed/settings.json before applying managed assistant settings routing.",
            account_caveat:
                "Switchboard preserves unrelated provider/account settings while managing only its local proxy routing entry.",
            rollback_strategy:
                "Restore assistant settings from backup and remove only Switchboard-managed local proxy routing entries.",
        }),
        _ => None,
    }
}

pub(super) fn build_agent_config_readiness(agent_id: &str) -> Option<RepoAgentConfigReadiness> {
    let dossier = planned_connector_dossier(agent_id)?;
    let next_gate = &PLANNED_CONFIG_GATES[0];
    let automation_enabled = matches!(
        dossier.id,
        "gemini_cli" | "opencode" | "windsurf" | "zed_ai"
    );

    Some(RepoAgentConfigReadiness {
        planned_connector_id: dossier.id.to_string(),
        planned_connector_name: dossier.name.to_string(),
        automation_enabled,
        safety_note: if automation_enabled {
            "Managed routing is enabled with backup, apply, verify, rollback, and Off cleanup evidence."
        } else {
            "Connector-native config creation stays disabled until detection, dry-run diff, backup, apply, verify, rollback, and Off cleanup are implemented and tested."
        }
        .to_string(),
        next_gate: RepoAgentConfigReadinessNextGate {
            id: next_gate.id.to_string(),
            label: next_gate.label.to_string(),
        },
        safety_dossier: RepoAgentConfigReadinessDossier {
            config_path_strategy: dossier.config_path_strategy.to_string(),
            account_caveat: dossier.account_caveat.to_string(),
            rollback_strategy: dossier.rollback_strategy.to_string(),
        },
        gated_steps: PLANNED_CONFIG_GATES
            .iter()
            .map(|gate| RepoAgentConfigReadinessGate {
                id: gate.id.to_string(),
                label: gate.label.to_string(),
                required_evidence: gate
                    .required_evidence
                    .iter()
                    .map(|evidence| (*evidence).to_string())
                    .collect(),
            })
            .collect(),
    })
}

pub fn summarize_repo(path: impl AsRef<Path>) -> Result<RepoIntelligenceSummary> {
    let repo_root = normalize_repo_root(path.as_ref())?;
    let previous_summary = load_latest_summary().ok().flatten();
    let cached_metadata = load_index_metadata_cache()
        .ok()
        .and_then(|cache| cache.entry_for(&repo_root).cloned());
    let mut files = Vec::new();
    walk_repo(&repo_root, &repo_root, &mut files)?;
    bound_repo_files(&mut files);

    let previous_for_repo = previous_summary
        .as_ref()
        .filter(|summary| summary.repo_root == repo_root.to_string_lossy())
        .and_then(|summary| summary.index_metadata.as_ref())
        .or_else(|| cached_metadata.as_ref().map(|entry| &entry.metadata));
    let previous_indexed_at = previous_summary
        .as_ref()
        .filter(|summary| summary.repo_root == repo_root.to_string_lossy())
        .map(|summary| summary.indexed_at.clone())
        .or_else(|| {
            cached_metadata
                .as_ref()
                .map(|entry| entry.indexed_at.clone())
        });

    let total_files = files.len() as u64;
    let signals: Vec<RepoFileSignal> = files
        .iter()
        .map(|file| classify_file(&file.relative_path, file.bytes))
        .collect();
    let indexed: Vec<RepoFileSignal> = signals
        .iter()
        .filter(|signal| signal.include_by_default)
        .cloned()
        .collect();
    let estimated_full_scan_tokens = signals
        .iter()
        .map(|signal| signal.estimated_tokens)
        .sum::<u64>();
    let mut role_counts = BTreeMap::new();
    for signal in &signals {
        *role_counts
            .entry(role_key(&signal.role).to_string())
            .or_insert(0) += 1;
    }

    let mut index_metadata = build_index_metadata_from_previous(
        &repo_root,
        &files,
        &signals,
        previous_for_repo,
        previous_indexed_at,
    );

    // An exact metadata match means no file parser needs to run again. Reuse
    // only the same repository's saved result; a metadata record by itself is
    // deliberately insufficient because it contains no source-derived graph.
    if index_metadata.cache_state == "unchanged" {
        if let Some(previous) = previous_summary
            .as_ref()
            .filter(|summary| can_reuse_saved_summary(summary, &repo_root, &index_metadata))
        {
            let mut reused = previous.clone();
            index_metadata.index_mode = "cache_reuse".to_string();
            index_metadata.reused_file_count = index_metadata.indexed_file_count;
            index_metadata.changed_file_count = 0;
            index_metadata.removed_file_count = 0;
            reused.indexed_at = Utc::now().to_rfc3339();
            reused.index_metadata = Some(index_metadata);
            return Ok(reused);
        }
    }

    let graph = build_repo_graph_summary(&repo_root, &indexed);
    let packs = vec![
        build_context_pack(
            "implementation",
            "Implementation Pack",
            "Source files likely needed for feature work.",
            indexed
                .iter()
                .filter(|signal| matches!(signal.role, RepoFileRole::Source | RepoFileRole::Config))
                .cloned()
                .collect(),
            estimated_full_scan_tokens,
            Some(&graph),
        ),
        build_context_pack(
            "verification",
            "Verification Pack",
            "Tests, scripts, and config likely needed before committing.",
            indexed
                .iter()
                .filter(|signal| matches!(signal.role, RepoFileRole::Test | RepoFileRole::Config))
                .cloned()
                .collect(),
            estimated_full_scan_tokens,
            Some(&graph),
        ),
        build_context_pack(
            "handoff",
            "Handoff Pack",
            "Docs and project metadata useful for another agent or maintainer.",
            indexed
                .iter()
                .filter(|signal| matches!(signal.role, RepoFileRole::Docs | RepoFileRole::Config))
                .cloned()
                .collect(),
            estimated_full_scan_tokens,
            Some(&graph),
        ),
        build_context_pack(
            "risk_review",
            "Risk Review Pack",
            "Source, tests, and config likely needed for regression or security review.",
            indexed
                .iter()
                .filter(|signal| {
                    matches!(
                        signal.role,
                        RepoFileRole::Source | RepoFileRole::Test | RepoFileRole::Config
                    )
                })
                .cloned()
                .collect(),
            estimated_full_scan_tokens,
            Some(&graph),
        ),
        build_context_pack(
            "release_handoff",
            "Release Handoff Pack",
            "Verification, docs, and config useful for release readiness handoff.",
            indexed
                .iter()
                .filter(|signal| {
                    matches!(
                        signal.role,
                        RepoFileRole::Test | RepoFileRole::Docs | RepoFileRole::Config
                    )
                })
                .cloned()
                .collect(),
            estimated_full_scan_tokens,
            Some(&graph),
        ),
    ];

    Ok(RepoIntelligenceSummary {
        indexed_at: Utc::now().to_rfc3339(),
        repo_root: repo_root.display().to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files,
        indexed_files: indexed.len() as u64,
        skipped_files: signals.len().saturating_sub(indexed.len()) as u64,
        estimated_full_scan_tokens,
        role_counts,
        index_metadata: Some(index_metadata),
        graph: Some(graph),
        packs,
    })
}

pub(super) fn bound_repo_files(files: &mut Vec<RepoFile>) {
    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    files.truncate(MAX_SCAN_FILES);
}

pub(super) fn can_reuse_saved_summary(
    summary: &RepoIntelligenceSummary,
    repo_root: &Path,
    metadata: &RepoIndexMetadata,
) -> bool {
    summary.repo_root == repo_root.to_string_lossy()
        && summary
            .index_metadata
            .as_ref()
            .is_some_and(|saved| saved.cache_key == metadata.cache_key)
}

pub fn save_latest_summary(summary: &RepoIntelligenceSummary) -> Result<()> {
    let app_dir = app_data_dir();
    ensure_data_dirs(&app_dir)?;
    let path = latest_summary_path();
    let json = serde_json::to_vec_pretty(summary)?;
    std::fs::write(&path, json)
        .with_context(|| format!("writing repo intelligence summary {}", path.display()))?;
    if let Some(metadata) = summary.index_metadata.clone() {
        let mut cache = load_index_metadata_cache().unwrap_or_default();
        cache.upsert(StoredIndexMetadata {
            repo_root: summary.repo_root.clone(),
            indexed_at: summary.indexed_at.clone(),
            metadata,
        });
        save_index_metadata_cache(&cache)?;
    }
    Ok(())
}

pub fn load_latest_summary() -> Result<Option<RepoIntelligenceSummary>> {
    let path = latest_summary_path();
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read(&path)
        .with_context(|| format!("reading repo intelligence summary {}", path.display()))?;
    let summary = serde_json::from_slice(&raw)
        .with_context(|| format!("parsing repo intelligence summary {}", path.display()))?;
    Ok(Some(summary))
}

pub fn clear_latest_summary() -> Result<bool> {
    let path = latest_summary_path();
    if !path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(&path)
        .with_context(|| format!("removing repo intelligence summary {}", path.display()))?;
    Ok(true)
}

pub fn latest_index_freshness() -> Result<RepoIndexFreshnessResponse> {
    let summary = load_latest_summary()?;
    Ok(build_index_freshness_response(summary.as_ref()))
}
