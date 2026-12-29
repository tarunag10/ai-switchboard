use super::*;

#[test]
fn classifies_repo_files() {
    assert!(matches!(
        classify_file("src/App.tsx", 100).role,
        RepoFileRole::Source
    ));
    assert!(matches!(
        classify_file("src/App.test.tsx", 100).role,
        RepoFileRole::Test
    ));
    assert!(matches!(
        classify_file("docs/install.md", 100).role,
        RepoFileRole::Docs
    ));
    assert!(matches!(
        classify_file("package-lock.json", 100).role,
        RepoFileRole::Lockfile
    ));
    assert!(matches!(
        classify_file("dist/assets/index.js", MAX_INDEXED_FILE_BYTES + 1).role,
        RepoFileRole::Generated
    ));
    assert!(matches!(
        classify_file("secret/api.ts", 100).role,
        RepoFileRole::Generated
    ));
    assert!(matches!(
        classify_file("private_key/api.ts", 100).role,
        RepoFileRole::Generated
    ));
    assert!(matches!(
        classify_file("Secret/api.ts", 100).role,
        RepoFileRole::Generated
    ));
    assert!(matches!(
        classify_file("dist/assets/index.js", 100).role,
        RepoFileRole::Generated
    ));
    assert!(matches!(
        classify_file("DIST/assets/index.js", 100).role,
        RepoFileRole::Generated
    ));
    assert!(matches!(
        classify_file("scripts/build.sh", 100).role,
        RepoFileRole::Source
    ));
    assert!(matches!(
        classify_file("src/docs/guide.ts", 100).role,
        RepoFileRole::Docs
    ));
}

#[test]
fn bounds_repo_files_by_global_relative_path_order() {
    let mut files = vec![
        RepoFile {
            relative_path: "z.ts".to_string(),
            bytes: 1,
            modified_unix_ms: 0,
            fingerprint: "z".to_string(),
        },
        RepoFile {
            relative_path: "a.ts".to_string(),
            bytes: 1,
            modified_unix_ms: 0,
            fingerprint: "a".to_string(),
        },
    ];
    bound_repo_files(&mut files);
    assert_eq!(
        files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect::<Vec<_>>(),
        vec!["a.ts", "z.ts"]
    );
}

#[test]
fn extracts_modern_js_and_python_symbols() {
    let react_file = RepoFileSignal {
        path: "src/App.tsx".to_string(),
        role: RepoFileRole::Source,
        language: "React".to_string(),
        estimated_tokens: 120,
        include_by_default: true,
        reasons: vec![],
    };
    let react_symbols = extract_file_symbols(
        &react_file,
        r#"
export const App = () => <main />;
const useThing = async () => fetch("/api");
const config = { mode: "local" };
export const mapValues = <T>(items: T[]) => items;
"#,
        10,
    );
    let react_names = react_symbols
        .iter()
        .map(|symbol| (symbol.name.as_str(), &symbol.kind))
        .collect::<Vec<_>>();
    assert!(react_names
        .iter()
        .any(|(name, kind)| *name == "App" && matches!(kind, RepoSymbolKind::Function)));
    assert!(react_names
        .iter()
        .any(|(name, kind)| *name == "useThing" && matches!(kind, RepoSymbolKind::Function)));
    assert!(react_names
        .iter()
        .any(|(name, kind)| *name == "mapValues" && matches!(kind, RepoSymbolKind::Function)));
    assert!(react_symbols
        .iter()
        .any(|symbol| { symbol.name == "config" && matches!(symbol.kind, RepoSymbolKind::Const) }));

    let python_file = RepoFileSignal {
        path: "worker.py".to_string(),
        role: RepoFileRole::Source,
        language: "Python".to_string(),
        estimated_tokens: 80,
        include_by_default: true,
        reasons: vec![],
    };
    let python_symbols = extract_file_symbols(
        &python_file,
        "async def fetch_user():\n    return None\n",
        10,
    );
    assert!(python_symbols.iter().any(|symbol| {
        symbol.name == "fetch_user" && matches!(symbol.kind, RepoSymbolKind::Function)
    }));
}

#[test]
fn extracts_markdown_heading_symbols_with_parents() {
    let markdown_file = RepoFileSignal {
        path: "docs/architecture.md".to_string(),
        role: RepoFileRole::Docs,
        language: "Markdown".to_string(),
        estimated_tokens: 80,
        include_by_default: true,
        reasons: vec![],
    };
    let symbols = extract_file_symbols(
        &markdown_file,
        "# Architecture\n\n## Runtime\n\n### Proxy\n\n## Repo Intelligence\n",
        10,
    );

    assert!(symbols.iter().any(|symbol| {
        symbol.name == "Architecture"
            && matches!(symbol.kind, RepoSymbolKind::Heading)
            && symbol.parent.is_none()
    }));
    assert!(symbols.iter().any(|symbol| {
        symbol.name == "Proxy"
            && matches!(symbol.kind, RepoSymbolKind::Heading)
            && symbol.parent.as_deref() == Some("Runtime")
    }));
    assert!(symbols.iter().any(|symbol| {
        symbol.name == "Repo Intelligence"
            && matches!(symbol.kind, RepoSymbolKind::Heading)
            && symbol.parent.as_deref() == Some("Architecture")
    }));
}

#[test]
fn excludes_secret_like_paths_from_default_packs() {
    for path in [
        ".env",
        ".env.local",
        ".envrc",
        ".git-credentials",
        ".netrc",
        ".npmrc",
        ".cargo/credentials.toml",
        ".config/gh/hosts.yml",
        ".ssh/config",
        ".aws/credentials",
        ".claude/settings.local.json",
        ".playwright-mcp/console.log",
        "headroom_memory.db",
        ".secrets/app.json",
        "secrets/prod.toml",
        "private_keys/app.pem",
        "authkey_ABC123.p8",
        "certs/distribution.p12",
        "keys/service-account.key",
        "certs/root.crt",
    ] {
        let signal = classify_file(path, 100);

        assert!(matches!(signal.role, RepoFileRole::Generated), "{path}");
        assert!(!signal.include_by_default, "{path}");
        assert!(
            signal
                .reasons
                .contains(&"secret-like path excluded from default packs".to_string()),
            "{path}"
        );
    }
}

#[test]
fn builds_repo_graph_summary_for_agent_context() {
    let files = vec![
        classify_file("src/App.tsx", 4000),
        classify_file("src/main.tsx", 1400),
        classify_file("src/App.test.tsx", 2000),
        classify_file("src-tauri/src/lib.rs", 5000),
        classify_file("scripts/release.mjs", 1200),
        classify_file("package.json", 800),
        classify_file("package-lock.json", 1600),
        classify_file(".env.local", 200),
    ];
    let graph = build_repo_graph_summary(Path::new("."), &files);

    assert_eq!(graph.top_directories[0].label, "src");
    assert!(graph.top_languages.iter().any(|node| node.label == "React"));
    assert!(graph
        .entrypoints
        .iter()
        .any(|file| file.path == "src/main.tsx"));
    assert!(graph
        .likely_tests
        .iter()
        .any(|file| file.path == "src/App.test.tsx"));
    assert!(graph
        .config_hubs
        .iter()
        .any(|file| file.path == "package.json"));
    assert!(!graph
        .config_hubs
        .iter()
        .any(|file| file.path == ".env.local"));
    assert!(graph
        .dependency_hubs
        .iter()
        .any(|file| file.path == "package.json"));
    assert!(graph
        .dependency_hubs
        .iter()
        .any(|file| file.path == "package-lock.json"));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/App.test.tsx"
            && edge.to == "src/App.tsx"
            && matches!(edge.kind, RepoGraphEdgeKind::TestToSource)
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/main.tsx"
            && edge.to == "package.json"
            && matches!(edge.kind, RepoGraphEdgeKind::EntrypointToConfig)
    }));
    assert!(graph
        .reverse_dependency_hubs
        .iter()
        .any(|node| node.label == "package.json"));
}
