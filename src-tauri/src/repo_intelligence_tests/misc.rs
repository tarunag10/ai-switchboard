use super::*;

#[test]
fn builds_read_only_agent_handoff_from_latest_index() {
    let root = tempfile::tempdir().expect("create repo");
    std::fs::create_dir_all(root.path().join("src")).expect("create src");
    std::fs::write(
        root.path().join("src/App.tsx"),
        "export function App() {}\n",
    )
    .expect("write app");
    std::fs::write(
        root.path().join("src/App.test.tsx"),
        "test('app', () => {})\n",
    )
    .expect("write test");
    std::fs::write(root.path().join("docs.md"), "handoff notes\n").expect("write docs");
    std::fs::write(root.path().join(".env.local"), "SECRET=value\n").expect("write secret");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let codex =
        build_agent_handoff_response(&summary, "codex", Some("verification")).expect("codex");
    assert_eq!(codex.kind, "mac_ai_switchboard.repo_agent_handoff");
    assert_eq!(codex.agent.label, "Codex");
    assert_eq!(codex.pack.id, "verification");
    assert!(matches!(
        codex.index_freshness.status,
        RepoIndexFreshnessStatus::Fresh | RepoIndexFreshnessStatus::UnchangedCache
    ));
    assert!(codex.index_freshness.safety.read_only);
    assert!(!codex.index_freshness.safety.modifies_repository);
    assert!(!codex.safety.manual_provider_routing);
    assert!(codex.safety.read_only);
    assert!(!codex.safety.modifies_repository);
    assert!(codex.graph_brief.graph_input_paths.len() <= 6);
    assert!(codex
        .graph_brief
        .graph_input_paths
        .iter()
        .any(|path| path == "src/App.tsx"));
    assert!(codex.config_readiness.is_none());

    let gemini =
        build_agent_handoff_response(&summary, "gemini", Some("implementation")).expect("gemini");
    assert_eq!(gemini.agent.label, "Gemini CLI");
    assert_eq!(gemini.pack.id, "implementation");
    assert!(!gemini.safety.manual_provider_routing);
    let gemini_readiness = gemini
        .config_readiness
        .as_ref()
        .expect("gemini config readiness");
    assert_eq!(gemini_readiness.planned_connector_id, "gemini_cli");
    assert_eq!(gemini_readiness.planned_connector_name, "Gemini CLI");
    assert!(gemini_readiness.automation_enabled);
    assert_eq!(gemini_readiness.next_gate.label, "Detect config surface");
    assert!(gemini_readiness
        .safety_dossier
        .config_path_strategy
        .contains("PATH: gemini"));
    assert!(gemini_readiness
        .safety_dossier
        .rollback_strategy
        .contains("provider settings"));
    assert_eq!(gemini_readiness.gated_steps.len(), 7);
    assert!(gemini_readiness.gated_steps.iter().any(|gate| {
        gate.id == "dryRunDiff"
            && gate
                .required_evidence
                .join(" ")
                .contains("dry-run diff artifact")
    }));
    assert!(!gemini
        .pack
        .files
        .iter()
        .any(|file| file.path.contains(".env.local")));

    let windsurf =
        build_agent_handoff_response(&summary, "windsurf", Some("handoff")).expect("windsurf");
    assert!(!windsurf.safety.manual_provider_routing);
    assert!(windsurf
        .agent
        .guidance
        .contains("managed editor settings routing is handled"));
    let windsurf_readiness = windsurf
        .config_readiness
        .as_ref()
        .expect("windsurf config readiness");
    assert_eq!(windsurf_readiness.planned_connector_id, "windsurf");
    assert!(windsurf_readiness.automation_enabled);

    let zed = build_agent_handoff_response(&summary, "zed", Some("handoff")).expect("zed");
    assert!(!zed.safety.manual_provider_routing);
    assert!(zed
        .agent
        .guidance
        .contains("managed assistant settings routing is handled"));
    let zed_readiness = zed.config_readiness.as_ref().expect("zed config readiness");
    assert_eq!(zed_readiness.planned_connector_id, "zed_ai");
    assert!(zed_readiness.automation_enabled);
    assert!(zed_readiness
        .safety_dossier
        .config_path_strategy
        .contains("managed assistant settings routing"));

    let cursor = build_agent_handoff_response(&summary, "cursor", Some("handoff")).expect("cursor");
    let cursor_readiness = cursor
        .config_readiness
        .as_ref()
        .expect("cursor config readiness");
    assert_eq!(cursor_readiness.planned_connector_id, "cursor");
    assert!(cursor_readiness
        .safety_dossier
        .config_path_strategy
        .contains("Cursor app/profile"));

    let risk_review =
        build_agent_handoff_response(&summary, "codex", Some("risk_review")).expect("risk");
    assert_eq!(risk_review.pack.id, "risk_review");
    assert_eq!(risk_review.pack.title, "Risk Review Pack");

    let release_handoff =
        build_agent_handoff_response(&summary, "codex", Some("release_handoff")).expect("release");
    assert_eq!(release_handoff.pack.id, "release_handoff");
    assert_eq!(release_handoff.pack.title, "Release Handoff Pack");

    let error = build_agent_handoff_response(&summary, "unknown", None).unwrap_err();
    assert!(error.to_string().contains("unknown repo handoff agent"));
}

#[test]
fn corrupt_saved_index_is_reported_for_doctor_repair() {
    let previous_xdg = std::env::var_os("XDG_DATA_HOME");
    let previous_home = std::env::var_os("HOME");
    let scratch = tempfile::tempdir().expect("scratch");
    std::env::set_var("XDG_DATA_HOME", scratch.path());
    std::env::set_var("HOME", scratch.path());

    let result = (|| {
        let path = latest_summary_path();
        let parent = path.parent().expect("summary parent");
        std::fs::create_dir_all(parent).expect("create config dir");
        std::fs::write(&path, b"{not valid json").expect("write corrupt summary");
        load_latest_summary().expect_err("corrupt summary should error")
    })();

    match previous_xdg {
        Some(value) => std::env::set_var("XDG_DATA_HOME", value),
        None => std::env::remove_var("XDG_DATA_HOME"),
    }
    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }

    assert!(result
        .to_string()
        .contains("parsing repo intelligence summary"));
}

#[test]
fn matches_the_shared_golden_bounded_javascript_graph_contract() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/repo-intelligence/golden-js-graph.json"
    ))
    .expect("parse golden fixture");
    let root = tempfile::tempdir().expect("create golden repo");
    for file in fixture["files"].as_array().expect("golden files") {
        let relative = file["path"].as_str().expect("golden path");
        let target = root.path().join(relative);
        std::fs::create_dir_all(target.parent().expect("golden parent"))
            .expect("create golden parent");
        std::fs::write(target, file["content"].as_str().expect("golden content"))
            .expect("write golden file");
    }

    let summary = summarize_repo(root.path()).expect("summarize golden repo");
    assert_eq!(
        summary.total_files,
        fixture["expected"]["counts"]["totalFiles"]
    );
    assert_eq!(
        summary.indexed_files,
        fixture["expected"]["counts"]["indexedFiles"]
    );
    assert_eq!(
        summary.skipped_files,
        fixture["expected"]["counts"]["skippedFiles"]
    );
    let graph = summary.graph.expect("golden graph");
    let call_edge_projections = graph
        .symbol_edges
        .iter()
        .filter(|edge| edge.kind == RepoGraphEdgeKind::CallReference)
        .map(|edge| {
            let caller = edge.from.split('#').next().unwrap_or(edge.from.as_str());
            format!("{}->{}", caller, edge.to)
        })
        .collect::<Vec<_>>();
    let call_edges = call_edge_projections
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        call_edge_projections.len(),
        call_edges.len(),
        "golden call-edge projections must be unique"
    );
    let expected_call_edges = fixture["expected"]["exactCallEdges"]
        .as_array()
        .expect("exact golden edges")
        .iter()
        .map(|edge| edge.as_str().expect("exact edge string").to_string())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        call_edges, expected_call_edges,
        "unexpected golden call-edge projection"
    );
    for expected in fixture["expected"]["positiveCallEdges"]
        .as_array()
        .expect("positive golden edges")
    {
        let expected = expected.as_str().expect("positive edge string");
        assert!(
            call_edges.contains(expected),
            "missing golden edge {expected}"
        );
    }
    for forbidden in fixture["expected"]["negativeCallEdgesFrom"]
        .as_array()
        .expect("negative golden edges")
    {
        let forbidden = forbidden.as_str().expect("negative edge string");
        assert!(
            !call_edges.contains(forbidden),
            "unexpected golden edge {forbidden}"
        );
    }
    let symbols = graph
        .symbols
        .iter()
        .map(|symbol| format!("{}#{}", symbol.file, symbol.name))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        symbols.len(),
        graph.symbols.len(),
        "golden symbols must be unique"
    );
    let expected_symbols = fixture["expected"]["exactSymbols"]
        .as_array()
        .expect("exact golden symbols")
        .iter()
        .map(|symbol| symbol.as_str().expect("exact symbol string").to_string())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        symbols, expected_symbols,
        "unexpected golden symbol projection"
    );
    for expected in fixture["expected"]["symbols"]
        .as_array()
        .expect("golden symbols")
    {
        let expected = expected.as_str().expect("golden symbol string");
        assert!(
            symbols.contains(expected),
            "missing golden symbol {expected}"
        );
    }
}
