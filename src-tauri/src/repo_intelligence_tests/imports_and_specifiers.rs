use super::*;

#[test]
fn builds_persistent_index_metadata_cache_states() {
    let root = tempfile::tempdir().expect("create repo");
    let files = vec![
        RepoFile {
            relative_path: "src/App.tsx".to_string(),
            bytes: 400,
            modified_unix_ms: 10,
            fingerprint: "app".to_string(),
        },
        RepoFile {
            relative_path: "package.json".to_string(),
            bytes: 80,
            modified_unix_ms: 5,
            fingerprint: "pkg".to_string(),
        },
        RepoFile {
            relative_path: "assets/logo.png".to_string(),
            bytes: 1_200,
            modified_unix_ms: 4,
            fingerprint: "bundle".to_string(),
        },
    ];
    let signals = files
        .iter()
        .map(|file| classify_file(&file.relative_path, file.bytes))
        .collect::<Vec<_>>();

    let first = build_index_metadata(root.path(), &files, &signals, None);
    assert_eq!(first.cache_state, "new");
    assert_eq!(first.file_count, 3);
    assert_eq!(first.indexed_file_count, 2);
    assert_eq!(first.skipped_file_count, 1);
    assert_eq!(
        first
            .file_fingerprints
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["package.json", "src/App.tsx"]
    );
    assert_eq!(
        first
            .skipped_files
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["assets/logo.png"]
    );
    assert!(first.skipped_files[0]
        .reasons
        .contains(&"static asset".to_string()));
    assert_eq!(
        first
            .graph_inputs
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["package.json", "src/App.tsx"]
    );

    let previous = RepoIntelligenceSummary {
        indexed_at: "2026-06-27T12:00:00Z".to_string(),
        repo_root: root.path().to_string_lossy().to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files: 3,
        indexed_files: 2,
        skipped_files: 1,
        estimated_full_scan_tokens: 120,
        role_counts: BTreeMap::new(),
        index_metadata: Some(first.clone()),
        graph: None,
        packs: Vec::new(),
    };

    let unchanged = build_index_metadata(root.path(), &files, &signals, Some(&previous));
    assert_eq!(unchanged.cache_state, "unchanged");
    assert_eq!(unchanged.index_mode, "incremental_reuse");
    assert_eq!(unchanged.reused_file_count, 2);
    assert_eq!(unchanged.changed_file_count, 0);
    assert_eq!(
        unchanged.previous_indexed_at.as_deref(),
        Some("2026-06-27T12:00:00Z")
    );

    let mut changed_files = files;
    changed_files[0].bytes = 401;
    changed_files[0].fingerprint = "app-changed".to_string();
    let changed = build_index_metadata(root.path(), &changed_files, &signals, Some(&previous));
    assert_eq!(changed.cache_state, "changed");
    assert_eq!(changed.reused_file_count, 1);
    assert_eq!(changed.changed_file_count, 1);
}

#[test]
fn parser_mismatch_forces_safe_full_rebuild_metadata() {
    let root = tempfile::tempdir().expect("create repo");
    let files = vec![RepoFile {
        relative_path: "src/App.tsx".to_string(),
        bytes: 10,
        modified_unix_ms: 1,
        fingerprint: "app".to_string(),
    }];
    let signals = files
        .iter()
        .map(|file| classify_file(&file.relative_path, file.bytes))
        .collect::<Vec<_>>();
    let mut previous_metadata = build_index_metadata(root.path(), &files, &signals, None);
    previous_metadata.parser_version = "obsolete-parser".to_string();

    let rebuilt = build_index_metadata_from_previous(
        root.path(),
        &files,
        &signals,
        Some(&previous_metadata),
        Some("2026-06-27T12:00:00Z".to_string()),
    );

    assert_eq!(rebuilt.index_mode, "full_rebuild");
    assert_eq!(
        rebuilt.rebuild_reason.as_deref(),
        Some("schema_or_parser_version_mismatch")
    );
    assert_eq!(rebuilt.cache_state, "changed");
}

#[test]
fn saved_summary_reuse_requires_matching_root_and_cache_key() {
    let root = tempfile::tempdir().expect("create repo");
    let files = vec![RepoFile {
        relative_path: "src/App.tsx".to_string(),
        bytes: 10,
        modified_unix_ms: 1,
        fingerprint: "app".to_string(),
    }];
    let signals = files
        .iter()
        .map(|file| classify_file(&file.relative_path, file.bytes))
        .collect::<Vec<_>>();
    let metadata = build_index_metadata(root.path(), &files, &signals, None);
    let summary = RepoIntelligenceSummary {
        indexed_at: "2026-06-27T12:00:00Z".to_string(),
        repo_root: root.path().to_string_lossy().to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files: 1,
        indexed_files: 1,
        skipped_files: 0,
        estimated_full_scan_tokens: 3,
        role_counts: BTreeMap::new(),
        index_metadata: Some(metadata.clone()),
        graph: None,
        packs: Vec::new(),
    };

    assert!(can_reuse_saved_summary(&summary, root.path(), &metadata));
    let mut changed = metadata.clone();
    changed.cache_key = "different".to_string();
    assert!(!can_reuse_saved_summary(&summary, root.path(), &changed));
}

#[test]
fn file_fingerprint_changes_when_same_size_content_changes() {
    let root = tempfile::tempdir().expect("create repo");
    let path = root.path().join("src.ts");
    std::fs::write(&path, "alpha").expect("write file");
    let first_metadata = std::fs::metadata(&path).expect("first metadata");
    let first = fingerprint_file_metadata(&path, &first_metadata);

    std::fs::write(&path, "bravo").expect("rewrite same size file");
    let second_metadata = std::fs::metadata(&path).expect("second metadata");
    let second = fingerprint_file_metadata(&path, &second_metadata);

    assert_eq!(first_metadata.len(), second_metadata.len());
    assert_ne!(first, second);
}

#[test]
fn builds_bounded_context_pack() {
    let pack = build_context_pack(
        "implementation",
        "Implementation Pack",
        "Source files likely needed for feature work.",
        vec![
            classify_file("src/large.ts", 800),
            classify_file("src/small.ts", 80),
            classify_file("src/medium.ts", 400),
        ],
        1_000,
        None,
    );

    assert_eq!(pack.files[0].path, "src/small.ts");
    assert_eq!(pack.estimated_tokens, 320);
    assert!(pack.savings_vs_full_scan_pct > 60.0);
}

#[test]
fn context_pack_ranking_prefers_task_relevance_over_smallest_file() {
    let pack = build_context_pack(
        "implementation",
        "Implementation Pack",
        "Feature work on billing dashboard",
        vec![
            classify_file("src/tiny.ts", 40),
            classify_file("src/billing/DashboardController.ts", 2_400),
            classify_file("src/billing/DashboardController.test.ts", 1_200),
        ],
        4_000,
        None,
    );

    assert_eq!(pack.files[0].path, "src/billing/DashboardController.ts");
    assert!(pack.files[0]
        .reasons
        .iter()
        .any(|reason| reason.contains("matches task term `billing`")));
    assert!(pack.files.iter().any(|file| {
        file.path == "src/billing/DashboardController.ts"
            && file
                .reasons
                .iter()
                .any(|reason| reason.contains("matches task term `dashboard`"))
    }));
    assert_eq!(
        pack.ranking.task_terms,
        vec!["feature", "work", "billing", "dashboard"]
    );
    assert_eq!(
        pack.ranking.evidence[0],
        "task terms: feature, work, billing, dashboard"
    );
}

#[test]
fn context_pack_ranking_uses_graph_affinity_for_task_terms() {
    let files = vec![
        classify_file("src/ui/button.ts", 120),
        classify_file("src/auth/session.test.ts", 600),
        classify_file("src/session.ts", 700),
    ];
    let graph = RepoGraphSummary {
        top_directories: Vec::new(),
        top_languages: Vec::new(),
        entrypoints: Vec::new(),
        likely_tests: Vec::new(),
        config_hubs: Vec::new(),
        dependency_hubs: Vec::new(),
        import_edges: vec![RepoGraphEdge {
            from: "src/auth/session.test.ts".to_string(),
            to: "src/session.ts".to_string(),
            kind: RepoGraphEdgeKind::TestToSource,
            reason: "test filename matches source module".to_string(),
        }],
        reverse_dependency_hubs: Vec::new(),
        symbols: vec![RepoSymbol {
            name: "createAuthSession".to_string(),
            kind: RepoSymbolKind::Function,
            file: "src/session.ts".to_string(),
            line: 1,
            parent: None,
        }],
        symbol_edges: Vec::new(),
    };

    let pack = build_context_pack(
        "implementation",
        "Implementation Pack",
        "Feature work on auth",
        files,
        2_000,
        Some(&graph),
    );

    assert_eq!(pack.files[0].path, "src/session.ts");
    assert!(pack.files[0]
        .reasons
        .iter()
        .any(|reason| reason.contains("graph: indexed symbol matches task term `auth`")));
    assert!(pack.files.iter().any(|file| {
        file.path == "src/session.ts"
            && file
                .reasons
                .iter()
                .any(|reason| reason.contains("connected to task-matching"))
    }));
    assert_eq!(pack.ranking.graph_task_term_match_count, 1);
    assert!(pack
        .ranking
        .evidence
        .iter()
        .any(|evidence| evidence == "graph task matches: 1 selected file"));
}

#[test]
fn context_pack_ranking_uses_reverse_dependency_importance() {
    let files = vec![
        classify_file("src/feature_panel.ts", 120),
        classify_file("src/core_engine.ts", 140),
        classify_file("src/sidecar.ts", 120),
    ];
    let graph = RepoGraphSummary {
        top_directories: Vec::new(),
        top_languages: Vec::new(),
        entrypoints: Vec::new(),
        likely_tests: Vec::new(),
        config_hubs: Vec::new(),
        dependency_hubs: Vec::new(),
        import_edges: vec![
            RepoGraphEdge {
                from: "src/feature_panel.ts".to_string(),
                to: "src/core_engine.ts".to_string(),
                kind: RepoGraphEdgeKind::ImportReference,
                reason: "feature panel imports core engine".to_string(),
            },
            RepoGraphEdge {
                from: "src/sidecar.ts".to_string(),
                to: "src/core_engine.ts".to_string(),
                kind: RepoGraphEdgeKind::ImportReference,
                reason: "sidecar imports core engine".to_string(),
            },
        ],
        reverse_dependency_hubs: vec![RepoGraphNode {
            label: "src/core_engine.ts".to_string(),
            count: 2,
            estimated_tokens: 140,
            examples: vec![
                "src/feature_panel.ts".to_string(),
                "src/sidecar.ts".to_string(),
            ],
        }],
        symbols: Vec::new(),
        symbol_edges: Vec::new(),
    };

    let pack = build_context_pack(
        "implementation",
        "Implementation Pack",
        "Implementation work",
        files,
        2_000,
        Some(&graph),
    );

    assert_eq!(pack.files[0].path, "src/core_engine.ts");
    assert!(pack.files[0].reasons.iter().any(|reason| {
        reason.contains("graph: reverse dependency hub with 2 incoming references")
            && reason.contains("src/feature_panel.ts")
    }));
    assert_eq!(pack.ranking.reverse_dependency_hubs.len(), 1);
    assert_eq!(
        pack.ranking.reverse_dependency_hubs[0].path,
        "src/core_engine.ts"
    );
    assert_eq!(
        pack.ranking.reverse_dependency_hubs[0].incoming_references,
        2
    );
    assert!(pack
        .ranking
        .evidence
        .iter()
        .any(|evidence| { evidence == "reverse dependency hubs: src/core_engine.ts (2)" }));
}

#[test]
fn context_pack_ranking_metadata_is_deterministic_and_deduplicates_task_terms() {
    let files = vec![
        classify_file("src/auth/session.ts", 120),
        classify_file("src/other.ts", 120),
    ];
    let graph = RepoGraphSummary {
        top_directories: Vec::new(),
        top_languages: Vec::new(),
        entrypoints: Vec::new(),
        likely_tests: Vec::new(),
        config_hubs: Vec::new(),
        dependency_hubs: Vec::new(),
        import_edges: Vec::new(),
        reverse_dependency_hubs: vec![RepoGraphNode {
            label: "src/auth/session.ts".to_string(),
            count: 3,
            estimated_tokens: 120,
            examples: Vec::new(),
        }],
        symbols: Vec::new(),
        symbol_edges: Vec::new(),
    };

    let first = build_context_pack(
        "implementation",
        "Implementation Pack",
        "Auth auth session work",
        files.clone(),
        1_000,
        Some(&graph),
    );
    let second = build_context_pack(
        "implementation",
        "Implementation Pack",
        "Auth auth session work",
        files,
        1_000,
        Some(&graph),
    );

    assert_eq!(first.ranking.task_terms, vec!["auth", "session", "work"]);
    assert_eq!(
        serde_json::to_value(&first.ranking).expect("serialize first ranking"),
        serde_json::to_value(&second.ranking).expect("serialize second ranking")
    );
}
