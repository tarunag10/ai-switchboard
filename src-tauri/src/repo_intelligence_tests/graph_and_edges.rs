use super::*;

#[test]
fn resolves_static_commonjs_destructuring_aliases_without_dynamic_require_guesses() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("helpers.js"), "export function runTask() {}\n")
        .expect("write commonjs helper");
    std::fs::write(
        src.join("consumer.js"),
        "const { runTask: execute } = require('./helpers');\nfunction start() { execute(); }\n",
    )
    .expect("write commonjs consumer");
    std::fs::write(
        src.join("dynamic.js"),
        "const { runTask } = require(path);\nfunction start() { runTask(); }\n",
    )
    .expect("write dynamic consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.js#start"
            && edge.to == "src/helpers.js#runTask"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression resolved through local import binding"
    }));
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/dynamic.js#start"
            && edge.to == "src/helpers.js#runTask"
            && edge.reason == "AST call expression resolved through local import binding"
    }));
}

#[test]
fn resolves_named_default_import_without_global_name_ambiguity() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("worker.ts"),
        "export default function runTask() {}\n",
    )
    .expect("write default worker");
    std::fs::write(src.join("other.ts"), "export function runTask() {}\n")
        .expect("write duplicate worker");
    std::fs::write(
        src.join("consumer.ts"),
        "import runTask from './worker';\nexport function start() { runTask(); }\n",
    )
    .expect("write default consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.ts#start"
            && edge.to == "src/worker.ts#runTask"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.ts#start"
            && edge.to == "src/other.ts#runTask"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn resolves_one_hop_default_reexport_and_ignores_anonymous_default() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("worker.ts"), "export function runTask() {}\n").expect("write worker");
    std::fs::write(
        src.join("barrel.ts"),
        "export { runTask as default } from './worker';\n",
    )
    .expect("write barrel");
    std::fs::write(src.join("anonymous.ts"), "export default function () {}\n")
        .expect("write anonymous default");
    std::fs::write(
        src.join("consumer.ts"),
        "import runTask from './barrel';\nimport anonymous from './anonymous';\nexport function start() { runTask(); anonymous(); }\n",
    )
    .expect("write consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.to == "src/worker.ts#runTask" && edge.kind == RepoGraphEdgeKind::CallReference
    }));
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.to.contains("anonymous") && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn resolves_bounded_three_hop_named_and_wildcard_typescript_reexports() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("worker.ts"), "export function runTask() {}\n").expect("write worker");
    std::fs::write(
        src.join("named.ts"),
        "export { runTask as execute } from './worker';\n",
    )
    .expect("write named barrel");
    std::fs::write(src.join("star.ts"), "export * from './worker';\n")
        .expect("write wildcard barrel");
    std::fs::write(
        src.join("inner.ts"),
        "export { runTask } from './worker';\n",
    )
    .expect("write inner barrel");
    std::fs::write(src.join("outer.ts"), "export { runTask } from './inner';\n")
        .expect("write outer barrel");
    std::fs::write(src.join("final.ts"), "export * from './outer';\n").expect("write final barrel");
    std::fs::write(src.join("too-deep.ts"), "export * from './final';\n")
        .expect("write deep barrel");
    std::fs::write(
        src.join("consumer.ts"),
        "import { execute } from './named';\nimport { runTask } from './star';\nimport { runTask as chained } from './final';\nimport { runTask as tooDeep } from './too-deep';\nexport function start() { execute(); runTask(); chained(); tooDeep(); }\n",
    )
    .expect("write consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    for edge in [("src/consumer.ts#start", "src/worker.ts#runTask")] {
        assert!(
            graph.symbol_edges.iter().any(|candidate| {
                candidate.from == edge.0
                    && candidate.to == edge.1
                    && candidate.kind == RepoGraphEdgeKind::CallReference
                    && candidate.reason
                        == "AST call expression resolved through local import binding"
            }),
            "missing re-export edge {} -> {}",
            edge.0,
            edge.1
        );
    }
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.ts#start"
            && edge.to == "src/too-deep.ts#runTask"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn does_not_resolve_dynamic_reexports() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("worker.ts"), "export function runTask() {}\n").expect("write worker");
    std::fs::write(
        src.join("barrel.ts"),
        "const target = './worker'; export { target };\n",
    )
    .expect("write dynamic barrel");
    std::fs::write(
        src.join("consumer.ts"),
        "import { runTask } from './barrel';\nexport function start() { runTask(); }\n",
    )
    .expect("write consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.ts#start"
            && edge.to == "src/worker.ts#runTask"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression resolved through local import binding"
    }));
}

#[test]
fn does_not_resolve_cyclic_reexports() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("a.ts"), "export { runTask } from './b';\n").expect("write cycle a");
    std::fs::write(src.join("b.ts"), "export { runTask } from './a';\n").expect("write cycle b");
    std::fs::write(
        src.join("consumer.ts"),
        "import { runTask } from './a';\nexport function start() { runTask(); }\n",
    )
    .expect("write cycle consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.ts#start" && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn continues_after_unresolved_and_semicolonless_reexports() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("worker.ts"), "export function runTask() {}\n").expect("write worker");
    std::fs::write(
        src.join("barrel.ts"),
        "export { missing } from './outside'\nexport { runTask as execute } from './worker'\nexport const after = true\n",
    )
    .expect("write barrel");
    std::fs::write(
        src.join("consumer.ts"),
        "import { execute } from './barrel';\nexport function start() { execute(); }\n",
    )
    .expect("write consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/consumer.ts#start"
            && edge.to == "src/worker.ts#runTask"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn rejects_ambiguous_wildcards_and_private_reexports() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("a.ts"),
        "export function runTask() {}\nfunction hidden() {}\n",
    )
    .expect("write a");
    std::fs::write(src.join("b.ts"), "export function runTask() {}\n").expect("write b");
    std::fs::write(
        src.join("barrel.ts"),
        "export * from './a';\nexport * from './b';\nexport { hidden } from './a';\n",
    )
    .expect("write barrel");
    std::fs::write(
        src.join("consumer.ts"),
        "import { runTask, hidden } from './barrel';\nexport function start() { runTask(); hidden(); }\n",
    )
    .expect("write consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.kind == RepoGraphEdgeKind::CallReference
            && (edge.to == "src/a.ts#runTask"
                || edge.to == "src/b.ts#runTask"
                || edge.to == "src/a.ts#hidden")
    }));
}

#[test]
fn resolves_namespace_import_member_calls_to_target_file_symbols() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("utils.ts"),
        "export function normalize() {}\nexport function parse() {}\nfunction hidden() {}\n",
    )
    .expect("write namespace target");
    std::fs::write(
        src.join("entry.ts"),
        "import * as utils from './utils';\nexport function start() { utils.normalize(); utils.hidden(); }\n",
    )
    .expect("write namespace consumer");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let graph = summary.graph.expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/entry.ts#start"
            && edge.to == "src/utils.ts#normalize"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression resolved through local import binding"
    }));
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/entry.ts#start"
            && edge.to == "src/utils.ts#hidden"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn resolves_namespace_import_member_calls_through_wildcard_barrel() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("utils.ts"), "export function normalize() {}\n")
        .expect("write namespace target");
    std::fs::write(src.join("barrel.ts"), "export * from './utils';\n")
        .expect("write wildcard barrel");
    std::fs::write(
        src.join("entry.ts"),
        "import * as utils from './barrel';\nexport function start() { utils.normalize(); }\n",
    )
    .expect("write namespace consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/entry.ts#start"
            && edge.to == "src/utils.ts#normalize"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn builds_css_and_html_asset_graph_edges_and_symbols() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("styles.css"),
        "@import './theme.css';\n.app-shell { color: var(--ink); }\n.logo { background: url('/src/logo.css'); }\n",
    )
    .expect("write styles");
    std::fs::write(src.join("theme.css"), ":root { --ink: #111; }\n").expect("write theme");
    std::fs::write(src.join("logo.css"), ".logo-mark { display: block; }\n").expect("write logo");
    std::fs::write(
        src.join("main.tsx"),
        "export function boot() { return null; }\n",
    )
    .expect("write main");
    std::fs::write(
        root.path().join("index.html"),
        r#"<html><head><link rel="stylesheet" href="/src/styles.css"></head><body><div id="root"></div><script type="module" src="/src/main.tsx"></script></body></html>"#,
    )
    .expect("write html");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    assert_eq!(summary.indexer_version.as_deref(), Some("path-graph-v13"));
    let graph = summary.graph.expect("graph");
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/styles.css"
            && edge.to == "src/theme.css"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports ./theme.css"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/styles.css"
            && edge.to == "src/logo.css"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports src/logo.css"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "index.html"
            && edge.to == "src/styles.css"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports src/styles.css"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "index.html"
            && edge.to == "src/main.tsx"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports src/main.tsx"
    }));
    assert!(graph.symbols.iter().any(|symbol| {
        symbol.file == "src/styles.css"
            && symbol.name == ".app-shell"
            && matches!(symbol.kind, RepoSymbolKind::Const)
    }));
    assert!(graph.symbols.iter().any(|symbol| {
        symbol.file == "index.html"
            && symbol.name == "html"
            && matches!(symbol.kind, RepoSymbolKind::Const)
    }));
}
