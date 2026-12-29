use super::*;

#[test]
fn builds_read_only_context_pack_response_from_summary() {
    let root = tempfile::tempdir().expect("create repo");
    std::fs::create_dir_all(root.path().join("src")).expect("create src");
    std::fs::write(
        root.path().join("src/App.tsx"),
        "export function App() {}\n",
    )
    .expect("write source");
    std::fs::write(
        root.path().join("src/App.test.tsx"),
        "test('app', () => {})\n",
    )
    .expect("write test");
    std::fs::write(root.path().join(".env.local"), "SECRET=value\n").expect("write secret");
    std::fs::write(root.path().join("package.json"), "{}\n").expect("write package");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let response = build_context_pack_response(&summary, None).expect("context pack");

    assert_eq!(response.pack.id, "implementation");
    assert!(response.graph_brief.available);
    assert!(response.graph_brief.symbol_count > 0);
    assert!(response
        .graph_brief
        .graph_input_paths
        .iter()
        .any(|path| path == "src/App.tsx"));
    assert!(response.graph_brief.graph_input_paths.len() <= 6);
    assert!(matches!(
        response.index_freshness.status,
        RepoIndexFreshnessStatus::Fresh | RepoIndexFreshnessStatus::UnchangedCache
    ));
    assert!(response.index_freshness.safety.read_only);
    assert!(!response.index_freshness.safety.modifies_repository);
    assert!(response.safety.read_only);
    assert!(response.safety.excludes_secret_like_paths);
    assert!(!response.safety.modifies_repository);
    assert!(!response
        .pack
        .files
        .iter()
        .any(|file| file.path == ".env.local"));
}

#[test]
fn selects_requested_context_pack_or_errors() {
    let summary = RepoIntelligenceSummary {
        indexed_at: "2026-06-27T12:00:00Z".to_string(),
        repo_root: "/tmp/example".to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files: 1,
        indexed_files: 1,
        skipped_files: 0,
        estimated_full_scan_tokens: 100,
        role_counts: BTreeMap::new(),
        index_metadata: None,
        graph: None,
        packs: vec![
            build_context_pack(
                "implementation",
                "Implementation Pack",
                "Source files likely needed for feature work.",
                vec![classify_file("src/App.tsx", 100)],
                100,
                None,
            ),
            build_context_pack(
                "verification",
                "Verification Pack",
                "Tests and config likely needed before committing.",
                vec![classify_file("src/App.test.tsx", 100)],
                100,
                None,
            ),
        ],
    };

    let verification =
        build_context_pack_response(&summary, Some("verification")).expect("verification pack");
    assert_eq!(verification.pack.id, "verification");
    assert!(!verification.graph_brief.available);

    let error = build_context_pack_response(&summary, Some("missing")).unwrap_err();
    assert!(error.to_string().contains("pack not found"));
}

#[test]
fn searches_symbols_case_insensitively_and_bounds_results() {
    let summary = RepoIntelligenceSummary {
        indexed_at: "2026-06-27T12:00:00Z".to_string(),
        repo_root: "/tmp/example".to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files: 2,
        indexed_files: 2,
        skipped_files: 0,
        estimated_full_scan_tokens: 100,
        role_counts: BTreeMap::new(),
        index_metadata: None,
        graph: Some(RepoGraphSummary {
            top_directories: Vec::new(),
            top_languages: Vec::new(),
            entrypoints: Vec::new(),
            likely_tests: Vec::new(),
            config_hubs: Vec::new(),
            dependency_hubs: Vec::new(),
            import_edges: Vec::new(),
            reverse_dependency_hubs: Vec::new(),
            symbols: vec![
                RepoSymbol {
                    name: "App".to_string(),
                    kind: RepoSymbolKind::Function,
                    file: "src/App.tsx".to_string(),
                    line: 1,
                    parent: None,
                },
                RepoSymbol {
                    name: "ApplicationState".to_string(),
                    kind: RepoSymbolKind::Struct,
                    file: "src-tauri/src/state.rs".to_string(),
                    line: 20,
                    parent: None,
                },
                RepoSymbol {
                    name: "render".to_string(),
                    kind: RepoSymbolKind::Function,
                    file: "src/main.tsx".to_string(),
                    line: 3,
                    parent: Some("App".to_string()),
                },
            ],
            symbol_edges: Vec::new(),
        }),
        packs: Vec::new(),
    };

    let app = build_symbol_search_response(&summary, Some("app"), Some(1));
    assert_eq!(app.query.as_deref(), Some("app"));
    assert_eq!(app.limit, 1);
    assert_eq!(app.symbols.len(), 1);
    assert_eq!(app.symbols[0].name, "App");
    assert!(app.safety.read_only);
    assert!(!app.safety.modifies_repository);

    let by_parent = build_symbol_search_response(&summary, Some("APP"), Some(10));
    assert_eq!(by_parent.symbols.len(), 3);

    let clamped = build_symbol_search_response(&summary, None, Some(500));
    assert_eq!(clamped.limit, MAX_SYMBOL_SEARCH_LIMIT);
    assert_eq!(clamped.symbols.len(), 3);
}

#[test]
fn finds_dependents_across_import_and_symbol_edges() {
    let summary = RepoIntelligenceSummary {
        indexed_at: "2026-06-27T12:00:00Z".to_string(),
        repo_root: "/tmp/example".to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files: 3,
        indexed_files: 3,
        skipped_files: 0,
        estimated_full_scan_tokens: 100,
        role_counts: BTreeMap::new(),
        index_metadata: None,
        graph: Some(RepoGraphSummary {
            top_directories: Vec::new(),
            top_languages: Vec::new(),
            entrypoints: Vec::new(),
            likely_tests: Vec::new(),
            config_hubs: Vec::new(),
            dependency_hubs: Vec::new(),
            import_edges: vec![
                RepoGraphEdge {
                    from: "src/App.test.tsx".to_string(),
                    to: "src/App.tsx".to_string(),
                    kind: RepoGraphEdgeKind::TestToSource,
                    reason: "test filename matches source module".to_string(),
                },
                RepoGraphEdge {
                    from: "src/main.tsx".to_string(),
                    to: "package.json".to_string(),
                    kind: RepoGraphEdgeKind::EntrypointToConfig,
                    reason: "entrypoint shares closest config surface".to_string(),
                },
            ],
            reverse_dependency_hubs: Vec::new(),
            symbols: Vec::new(),
            symbol_edges: vec![RepoGraphEdge {
                from: "src/App.tsx".to_string(),
                to: "src/lib/helper.ts#helper".to_string(),
                kind: RepoGraphEdgeKind::CallReference,
                reason: "references symbol helper".to_string(),
            }],
        }),
        packs: Vec::new(),
    };

    let response = build_dependents_response(&summary, "app", Some(1)).expect("dependents");
    assert_eq!(response.target, "app");
    assert_eq!(response.limit, 1);
    assert_eq!(response.edges.len(), 1);
    assert_eq!(response.edges[0].from, "src/App.test.tsx");
    assert!(response.safety.read_only);
    assert!(!response.safety.modifies_repository);

    let helper = build_dependents_response(&summary, "helper", Some(10)).expect("helper");
    assert_eq!(helper.edges.len(), 1);
    assert_eq!(helper.edges[0].kind, RepoGraphEdgeKind::CallReference);

    let clamped = build_dependents_response(&summary, "src", Some(500)).expect("clamped");
    assert_eq!(clamped.limit, MAX_DEPENDENTS_LIMIT);

    let error = build_dependents_response(&summary, "   ", None).unwrap_err();
    assert!(error.to_string().contains("target is required"));
}

#[test]
fn builds_read_only_manifest_for_latest_index_queries() {
    let root = tempfile::tempdir().expect("create repo");
    std::fs::create_dir_all(root.path().join("src")).expect("create src");
    std::fs::write(
        root.path().join("src/App.tsx"),
        "import { helper } from './helper';\nexport function App() { helper(); }\n",
    )
    .expect("write app");
    std::fs::write(
        root.path().join("src/helper.ts"),
        "export function helper() {}\n",
    )
    .expect("write helper");
    std::fs::write(root.path().join("package.json"), "{}\n").expect("write package");
    std::fs::write(root.path().join(".env.local"), "SECRET=value\n").expect("write secret");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let manifest = build_manifest_response(&summary);

    assert_eq!(
        manifest.kind,
        "mac_ai_switchboard.repo_intelligence_manifest"
    );
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.repo_root, summary.repo_root);
    assert_eq!(manifest.totals.indexer_version, INDEXER_VERSION);
    assert_eq!(manifest.totals.total_files, 4);
    assert!(manifest.graph_brief.available);
    assert!(manifest.graph_brief.symbol_count > 0);
    assert!(manifest
        .graph_brief
        .graph_input_paths
        .iter()
        .any(|path| path == "src/App.tsx"));
    assert_eq!(
        manifest
            .packs
            .iter()
            .map(|pack| pack.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "implementation",
            "verification",
            "handoff",
            "risk_review",
            "release_handoff"
        ]
    );
    assert_eq!(
        manifest
            .queries
            .iter()
            .map(|query| query.command.as_str())
            .collect::<Vec<_>>(),
        vec![
            "get_repo_manifest",
            "get_repo_pack",
            "get_agent_handoff",
            "get_index_freshness",
            "clear_repo_index",
            "search_repo_intelligence_symbols",
            "get_repo_intelligence_dependents"
        ]
    );
    assert!(manifest.safety.read_only);
    assert!(manifest.safety.excludes_secret_like_paths);
    assert!(!manifest.safety.modifies_repository);
}

#[test]
fn builds_bounded_read_only_context_pack_response() {
    let root = tempfile::tempdir().expect("create repo");
    std::fs::create_dir_all(root.path().join("src")).expect("create src");
    for index in 0..45 {
        std::fs::write(
            root.path().join(format!("src/module_{index:02}.ts")),
            format!("export const value{index} = {index};\n"),
        )
        .expect("write source");
    }
    std::fs::write(
        root.path().join("src/module_00.test.ts"),
        "test('module', () => {})\n",
    )
    .expect("write test");
    std::fs::write(root.path().join(".env.local"), "SECRET=value\n").expect("write secret");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let default_pack = build_context_pack_response(&summary, None).expect("default pack");
    assert_eq!(default_pack.pack.id, "implementation");
    assert!(default_pack.pack.files.len() <= MAX_PACK_FILES);
    assert!(default_pack.index_freshness.safety.read_only);
    assert!(default_pack.safety.read_only);
    assert!(default_pack.safety.excludes_secret_like_paths);
    assert!(!default_pack.safety.modifies_repository);
    assert!(!default_pack
        .pack
        .files
        .iter()
        .any(|file| file.path.contains(".env.local")));

    let verification =
        build_context_pack_response(&summary, Some("verification")).expect("verification pack");
    assert_eq!(verification.pack.id, "verification");
    assert!(verification
        .pack
        .files
        .iter()
        .any(|file| file.path.ends_with(".test.ts")));

    let missing = build_context_pack_response(&summary, Some("missing")).unwrap_err();
    assert!(missing
        .to_string()
        .contains("repo intelligence pack not found: missing"));
}

#[test]
fn builds_index_freshness_for_empty_and_cached_indexes() {
    let empty = build_index_freshness_response(None);
    assert!(matches!(empty.status, RepoIndexFreshnessStatus::None));
    assert_eq!(empty.label, "No repo indexed");
    assert!(empty.api_available);
    assert!(!empty.graph_available);
    assert_eq!(empty.indexer_version, None);
    assert_eq!(empty.parser_version, None);
    assert_eq!(empty.indexed_file_count, None);
    assert_eq!(empty.skipped_file_count, None);
    assert!(empty.safety.read_only);

    let mut summary = RepoIntelligenceSummary {
        indexed_at: "2026-06-27T10:00:00Z".to_string(),
        repo_root: "/tmp/example".to_string(),
        indexer_version: Some(INDEXER_VERSION.to_string()),
        total_files: 1,
        indexed_files: 1,
        skipped_files: 0,
        estimated_full_scan_tokens: 1,
        role_counts: BTreeMap::new(),
        index_metadata: Some(RepoIndexMetadata {
            schema_version: INDEX_METADATA_SCHEMA_VERSION,
            indexer_version: INDEXER_VERSION.to_string(),
            parser_version: PARSER_VERSION.to_string(),
            cache_key: "abc".to_string(),
            cache_state: "unchanged".to_string(),
            index_mode: "cache_reuse".to_string(),
            reused_file_count: 1,
            changed_file_count: 0,
            removed_file_count: 0,
            rebuild_reason: None,
            generated_at: "2026-06-27T10:00:00Z".to_string(),
            previous_indexed_at: Some("2026-06-27T09:00:00Z".to_string()),
            file_count: 1,
            indexed_file_count: 1,
            skipped_file_count: 0,
            file_fingerprints: Vec::new(),
            skipped_files: Vec::new(),
            graph_inputs: Vec::new(),
        }),
        graph: None,
        packs: Vec::new(),
    };

    let unchanged = build_index_freshness_response(Some(&summary));
    assert!(matches!(
        unchanged.status,
        RepoIndexFreshnessStatus::UnchangedCache
    ));
    assert_eq!(unchanged.repo_root.as_deref(), Some("/tmp/example"));
    assert!(unchanged.api_available);
    assert!(!unchanged.graph_available);
    assert_eq!(unchanged.indexer_version.as_deref(), Some(INDEXER_VERSION));
    assert_eq!(unchanged.parser_version.as_deref(), Some(PARSER_VERSION));
    assert_eq!(unchanged.indexed_file_count, Some(1));
    assert_eq!(unchanged.skipped_file_count, Some(0));

    summary.index_metadata.as_mut().unwrap().cache_state = "changed".to_string();
    let changed = build_index_freshness_response(Some(&summary));
    assert!(matches!(
        changed.status,
        RepoIndexFreshnessStatus::ChangedCache
    ));
}
