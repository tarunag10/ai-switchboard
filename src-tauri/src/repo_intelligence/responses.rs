use super::*;

pub fn build_index_freshness_response(
    summary: Option<&RepoIntelligenceSummary>,
) -> RepoIndexFreshnessResponse {
    let Some(summary) = summary else {
        return RepoIndexFreshnessResponse {
            repo_root: None,
            indexed_at: None,
            status: RepoIndexFreshnessStatus::None,
            label: "No repo indexed".to_string(),
            detail: "Index a local repository to create a persistent metadata cache.".to_string(),
            api_available: true,
            graph_available: false,
            index_health: "missing".to_string(),
            parser_health: "unavailable".to_string(),
            indexer_version: None,
            parser_version: None,
            indexed_file_count: None,
            skipped_file_count: None,
            safety: repo_context_safety(),
        };
    };

    let (status, label, detail) = match summary.index_metadata.as_ref() {
        None => (
            RepoIndexFreshnessStatus::Unknown,
            "Indexed without cache metadata".to_string(),
            "Re-index this repo to add persistent freshness metadata.".to_string(),
        ),
        Some(metadata) if metadata.cache_state == "unchanged" => (
            RepoIndexFreshnessStatus::UnchangedCache,
            "Unchanged local index".to_string(),
            metadata
                .previous_indexed_at
                .as_ref()
                .map(|previous| {
                    format!(
                        "Reused {} indexed files; same cache key as {previous}.",
                        metadata.reused_file_count
                    )
                })
                .unwrap_or_else(|| {
                    format!(
                        "Reused {} indexed files from the previous saved index.",
                        metadata.reused_file_count
                    )
                }),
        ),
        Some(metadata) if metadata.cache_state == "changed" => (
            RepoIndexFreshnessStatus::ChangedCache,
            "Changed local index".to_string(),
            format!(
                "{} files reused, {} changed, {} removed; mode: {}.",
                metadata.reused_file_count,
                metadata.changed_file_count,
                metadata.removed_file_count,
                metadata.index_mode
            ),
        ),
        Some(metadata) => (
            RepoIndexFreshnessStatus::Fresh,
            "Fresh local index".to_string(),
            format!("Indexed with {}.", metadata.parser_version),
        ),
    };

    RepoIndexFreshnessResponse {
        repo_root: Some(summary.repo_root.clone()),
        indexed_at: Some(summary.indexed_at.clone()),
        status,
        label,
        detail,
        api_available: true,
        graph_available: summary.graph.is_some(),
        index_health: match summary.index_metadata.as_ref() {
            None => "metadata_missing".to_string(),
            Some(metadata) => metadata.cache_state.clone(),
        },
        parser_health: match summary.index_metadata.as_ref() {
            Some(metadata) if metadata.parser_version == PARSER_VERSION => "current".to_string(),
            Some(_) => "version_mismatch".to_string(),
            None => "unavailable".to_string(),
        },
        indexer_version: summary.indexer_version.clone(),
        parser_version: summary
            .index_metadata
            .as_ref()
            .map(|metadata| metadata.parser_version.clone()),
        indexed_file_count: Some(summary.indexed_files),
        skipped_file_count: Some(summary.skipped_files),
        safety: repo_context_safety(),
    }
}

pub fn latest_context_pack(pack_id: Option<&str>) -> Result<Option<RepoContextPackResponse>> {
    let Some(summary) = load_latest_summary()? else {
        return Ok(None);
    };
    build_context_pack_response(&summary, pack_id).map(Some)
}

pub fn build_context_pack_response(
    summary: &RepoIntelligenceSummary,
    pack_id: Option<&str>,
) -> Result<RepoContextPackResponse> {
    let selected_pack_id = pack_id.unwrap_or("implementation");
    let pack = summary
        .packs
        .iter()
        .find(|candidate| candidate.id == selected_pack_id)
        .cloned()
        .ok_or_else(|| anyhow!("repo intelligence pack not found: {selected_pack_id}"))?;
    let index_freshness = build_index_freshness_response(Some(summary));

    Ok(RepoContextPackResponse {
        repo_root: summary.repo_root.clone(),
        indexed_at: summary.indexed_at.clone(),
        pack,
        index_metadata: summary.index_metadata.clone(),
        index_freshness,
        graph_brief: build_graph_brief(summary),
        safety: RepoContextPackSafety {
            read_only: true,
            excludes_secret_like_paths: true,
            modifies_repository: false,
        },
    })
}

pub fn latest_agent_handoff(
    agent_id: &str,
    task_type: Option<&str>,
) -> Result<Option<RepoAgentHandoffResponse>> {
    let Some(summary) = load_latest_summary()? else {
        return Ok(None);
    };
    build_agent_handoff_response(&summary, agent_id, task_type).map(Some)
}

pub fn build_agent_handoff_response(
    summary: &RepoIntelligenceSummary,
    agent_id: &str,
    task_type: Option<&str>,
) -> Result<RepoAgentHandoffResponse> {
    let profile = AGENT_HANDOFF_PROFILES
        .iter()
        .find(|profile| profile.id == agent_id)
        .ok_or_else(|| anyhow!("unknown repo handoff agent: {agent_id}"))?;
    let selected_pack_id = match task_type.unwrap_or(profile.default_pack_id) {
        "implementation" => "implementation",
        "verification" => "verification",
        "handoff" => "handoff",
        "risk_review" => "risk_review",
        "release_handoff" => "release_handoff",
        other => return Err(anyhow!("unknown repo handoff task: {other}")),
    };
    let pack = summary
        .packs
        .iter()
        .find(|candidate| candidate.id == selected_pack_id)
        .cloned()
        .or_else(|| {
            summary
                .packs
                .iter()
                .find(|candidate| candidate.id == profile.default_pack_id)
                .cloned()
        })
        .or_else(|| summary.packs.first().cloned())
        .ok_or_else(|| anyhow!("no repo intelligence packs are available"))?;
    let index_freshness = build_index_freshness_response(Some(summary));
    let config_readiness = build_agent_config_readiness(profile.id);

    Ok(RepoAgentHandoffResponse {
        schema_version: 1,
        kind: "mac_ai_switchboard.repo_agent_handoff".to_string(),
        repo_root: summary.repo_root.clone(),
        indexed_at: summary.indexed_at.clone(),
        agent: RepoAgentHandoffAgent {
            id: profile.id.to_string(),
            label: profile.label.to_string(),
            tool_kind: profile.tool_kind.to_string(),
            guidance: profile.guidance.to_string(),
        },
        pack,
        graph_brief: build_graph_brief(summary),
        index_freshness,
        safety: RepoAgentHandoffSafety {
            read_only: true,
            excludes_secret_like_paths: true,
            modifies_repository: false,
            manual_provider_routing: profile.manual_provider_routing,
        },
        config_readiness,
        // Session handoffs may carry only a structural Agent Memory manifest.
        // It intentionally omits source paths and instruction text; a failure
        // to inspect optional local memory must not block an otherwise valid
        // read-only Repo Intelligence handoff.
        memory_manifest: agent_memory_target(profile.id).and_then(|target| {
            crate::agent_memory::build_session_manifest(summary.repo_root.clone(), target).ok()
        }),
    })
}

pub(super) fn agent_memory_target(
    agent_id: &str,
) -> Option<crate::agent_memory::AgentMemoryTarget> {
    match agent_id {
        "codex" => Some(crate::agent_memory::AgentMemoryTarget::Codex),
        "claude" => Some(crate::agent_memory::AgentMemoryTarget::Claude),
        _ => None,
    }
}

pub(super) fn build_graph_brief(summary: &RepoIntelligenceSummary) -> RepoContextPackGraphBrief {
    let graph = summary.graph.as_ref();
    let mut graph_input_paths: Vec<String> = summary
        .index_metadata
        .as_ref()
        .map(|metadata| {
            metadata
                .graph_inputs
                .iter()
                .take(6)
                .map(|entry| entry.path.clone())
                .collect()
        })
        .unwrap_or_default();

    if graph_input_paths.is_empty() {
        if let Some(graph) = graph {
            graph_input_paths = graph
                .dependency_hubs
                .iter()
                .take(6)
                .map(|signal| signal.path.clone())
                .collect();
        }
    }

    RepoContextPackGraphBrief {
        available: graph.is_some(),
        dependency_hub_count: graph
            .map(|graph| graph.dependency_hubs.len())
            .unwrap_or_default(),
        import_edge_count: graph
            .map(|graph| graph.import_edges.len())
            .unwrap_or_default(),
        reverse_dependency_hub_count: graph
            .map(|graph| graph.reverse_dependency_hubs.len())
            .unwrap_or_default(),
        symbol_count: graph.map(|graph| graph.symbols.len()).unwrap_or_default(),
        symbol_edge_count: graph
            .map(|graph| graph.symbol_edges.len())
            .unwrap_or_default(),
        graph_input_paths,
    }
}

pub fn latest_symbol_search(
    query: Option<&str>,
    limit: Option<usize>,
) -> Result<Option<RepoSymbolSearchResponse>> {
    let Some(summary) = load_latest_summary()? else {
        return Ok(None);
    };
    Ok(Some(build_symbol_search_response(&summary, query, limit)))
}

pub fn build_symbol_search_response(
    summary: &RepoIntelligenceSummary,
    query: Option<&str>,
    limit: Option<usize>,
) -> RepoSymbolSearchResponse {
    let clamped_limit = limit
        .unwrap_or(DEFAULT_SYMBOL_SEARCH_LIMIT)
        .clamp(1, MAX_SYMBOL_SEARCH_LIMIT);
    let normalized_query = query
        .map(str::trim)
        .filter(|candidate| !candidate.is_empty())
        .map(str::to_string);
    let query_lower = normalized_query.as_deref().map(str::to_lowercase);
    let symbols = summary
        .graph
        .as_ref()
        .map(|graph| {
            graph
                .symbols
                .iter()
                .filter(|symbol| {
                    query_lower.as_ref().map_or(true, |needle| {
                        symbol.name.to_lowercase().contains(needle)
                            || symbol.file.to_lowercase().contains(needle)
                            || symbol
                                .parent
                                .as_deref()
                                .map(|parent| parent.to_lowercase().contains(needle))
                                .unwrap_or(false)
                    })
                })
                .take(clamped_limit)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    RepoSymbolSearchResponse {
        repo_root: summary.repo_root.clone(),
        indexed_at: summary.indexed_at.clone(),
        query: normalized_query,
        limit: clamped_limit,
        symbols,
        safety: RepoContextPackSafety {
            read_only: true,
            excludes_secret_like_paths: true,
            modifies_repository: false,
        },
    }
}

pub fn latest_dependents_search(
    target: &str,
    limit: Option<usize>,
) -> Result<Option<RepoDependentsResponse>> {
    let Some(summary) = load_latest_summary()? else {
        return Ok(None);
    };
    build_dependents_response(&summary, target, limit).map(Some)
}

pub fn build_dependents_response(
    summary: &RepoIntelligenceSummary,
    target: &str,
    limit: Option<usize>,
) -> Result<RepoDependentsResponse> {
    let normalized_target = target.trim();
    if normalized_target.is_empty() {
        return Err(anyhow!("repo dependents target is required"));
    }
    let target_lower = normalized_target.to_lowercase();
    let clamped_limit = limit
        .unwrap_or(DEFAULT_DEPENDENTS_LIMIT)
        .clamp(1, MAX_DEPENDENTS_LIMIT);
    let edges = summary
        .graph
        .as_ref()
        .map(|graph| {
            graph
                .import_edges
                .iter()
                .chain(graph.symbol_edges.iter())
                .filter(|edge| {
                    edge.to.to_lowercase().contains(&target_lower)
                        || edge.from.to_lowercase().contains(&target_lower)
                })
                .take(clamped_limit)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Ok(RepoDependentsResponse {
        repo_root: summary.repo_root.clone(),
        indexed_at: summary.indexed_at.clone(),
        target: normalized_target.to_string(),
        limit: clamped_limit,
        edges,
        safety: RepoContextPackSafety {
            read_only: true,
            excludes_secret_like_paths: true,
            modifies_repository: false,
        },
    })
}

pub fn latest_manifest() -> Result<Option<RepoIntelligenceManifestResponse>> {
    let Some(summary) = load_latest_summary()? else {
        return Ok(None);
    };
    Ok(Some(build_manifest_response(&summary)))
}
