use super::*;

#[test]
fn builds_symbol_graph_from_indexed_sources() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
    src.join("App.tsx"),
    "import React from 'react';\nimport { helper } from './helper';\nexport function App() { helper(); return null; }\nexport class ViewModel {}\n",
)
.expect("write tsx");
    std::fs::write(src.join("helper.ts"), "export function helper() {}\n").expect("write helper");
    std::fs::write(
        src.join("multi.ts"),
        "import {\n  helper\n} from './helper';\nexport function runMulti() { return helper(); }\n",
    )
    .expect("write multiline ts import");
    std::fs::write(
        root.path().join("package.json"),
        r#"{"scripts":{"build":"vite build && bash scripts/release.sh","smoke":"npm run build && scripts/smoke.sh"},"dependencies":{"react":"18.3.1"}}"#,
    )
    .expect("write package json");
    std::fs::write(
        src.join("lib.rs"),
        "mod state;\nuse crate::state::RuntimeState;\npub fn run_app() {}\n",
    )
    .expect("write rust");
    std::fs::write(
        src.join("state.rs"),
        "pub struct RuntimeState {}\npub fn load_state() {}\n",
    )
    .expect("write rust state");
    std::fs::write(
        src.join("consumer.rs"),
        "use crate::state::RuntimeState;\npub fn consume_state() {}\n",
    )
    .expect("write rust consumer");
    std::fs::write(src.join("__init__.py"), "").expect("write python init");
    std::fs::write(
        src.join("worker.py"),
        "from services.worker_helpers import run_job\nfrom .local_helpers import build_job\n\ndef main():\n    run_job()\n    build_job()\n",
    )
    .expect("write python worker");
    let services_dir = src.join("services");
    std::fs::create_dir_all(&services_dir).expect("create services dir");
    std::fs::write(services_dir.join("__init__.py"), "").expect("write services init");
    std::fs::write(
        services_dir.join("worker_helpers.py"),
        "def run_job():\n    return None\n",
    )
    .expect("write python services helper");
    std::fs::write(
        src.join("local_helpers.py"),
        "def build_job():\n    return None\n",
    )
    .expect("write python local helper");
    let swift_dir = root.path().join("Sources").join("Switchboard");
    std::fs::create_dir_all(&swift_dir).expect("create swift dir");
    std::fs::write(
        swift_dir.join("AppView.swift"),
        "import SwiftUI\npublic struct AppView: View {}\nfinal class AppViewModel {}\nfunc makeAppView() -> AppView { AppView() }\n",
    )
    .expect("write swift");
    std::fs::write(
        swift_dir.join("SwiftWorker.swift"),
        "func makeWidget() {}\n",
    )
    .expect("write swift worker");
    std::fs::write(
        swift_dir.join("SwiftCaller.swift"),
        "func useWidget() { makeWidget() }\n",
    )
    .expect("write swift caller");
    let scripts_dir = root.path().join("scripts");
    std::fs::create_dir_all(&scripts_dir).expect("create scripts dir");
    std::fs::write(
        scripts_dir.join("release.sh"),
        "set -e\n./build.sh\nbash scripts/smoke.sh\n",
    )
    .expect("write shell release");
    std::fs::write(scripts_dir.join("build.sh"), "echo build\n").expect("write shell build");
    std::fs::write(scripts_dir.join("smoke.sh"), "echo smoke\n").expect("write shell smoke");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let graph = summary.graph.expect("graph");
    assert!(graph
        .symbols
        .iter()
        .any(|symbol| symbol.name == "App" && symbol.file == "src/App.tsx"));
    assert!(graph
        .symbols
        .iter()
        .any(|symbol| symbol.name == "run_app" && symbol.file == "src/lib.rs"));
    assert!(graph
        .symbols
        .iter()
        .any(|symbol| symbol.name == "RuntimeState" && symbol.file == "src/state.rs"));
    assert!(graph.symbols.iter().any(
        |symbol| symbol.name == "AppView" && symbol.file == "Sources/Switchboard/AppView.swift"
    ));
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "Sources/Switchboard/SwiftCaller.swift"
            && edge.to == "Sources/Switchboard/SwiftWorker.swift#makeWidget"
            && matches!(edge.kind, RepoGraphEdgeKind::CallReference)
    }));
    assert!(graph
        .symbols
        .iter()
        .any(|symbol| symbol.name == "AppViewModel"
            && symbol.file == "Sources/Switchboard/AppView.swift"));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/App.tsx"
            && edge.to == "src/helper.ts"
            && edge.kind == RepoGraphEdgeKind::ImportReference
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/multi.ts"
            && edge.to == "src/helper.ts"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports ./helper"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/lib.rs"
            && edge.to == "src/state.rs"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports ./state"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/consumer.rs"
            && edge.to == "src/state.rs"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports crate:state::RuntimeState"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/App.tsx"
            && edge.to == "package.json"
            && edge.kind == RepoGraphEdgeKind::PackageDependency
            && edge.reason == "source imports package react"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/worker.py"
            && edge.to == "src/services/worker_helpers.py"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports py:services/worker_helpers"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/worker.py"
            && edge.to == "src/local_helpers.py"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "source imports py:.local_helpers"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "scripts/release.sh"
            && edge.to == "scripts/build.sh"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "script invokes ./build.sh"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "scripts/release.sh"
            && edge.to == "scripts/smoke.sh"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "script invokes scripts/smoke.sh"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "package.json"
            && edge.to == "scripts/release.sh"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "package script build invokes scripts/release.sh"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "package.json"
            && edge.to == "scripts/smoke.sh"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "package script smoke invokes scripts/smoke.sh"
    }));
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "package.json"
            && edge.to == "package.json#script:build"
            && edge.kind == RepoGraphEdgeKind::ImportReference
            && edge.reason == "package script smoke runs script build"
    }));
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/App.tsx"
            && edge.to == "src/helper.ts#helper"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression references callable symbol"
    }));
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/App.tsx#App"
            && edge.to == "src/helper.ts#helper"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression inside indexed symbol"
    }));
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/multi.ts"
            && edge.to == "src/helper.ts#helper"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression references callable symbol"
    }));
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/multi.ts#runMulti"
            && edge.to == "src/helper.ts#helper"
            && edge.kind == RepoGraphEdgeKind::CallReference
            && edge.reason == "AST call expression inside indexed symbol"
    }));
}

#[test]
fn builds_symbol_level_call_edges_for_mixed_language_sources() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("worker.py"),
        "def run_job():\n    return None\n\ndef main():\n    run_job()\n",
    )
    .expect("write python worker");
    std::fs::write(
        src.join("lib.rs"),
        "fn load_state() {}\nfn run_app() { load_state(); }\n",
    )
    .expect("write rust app");
    std::fs::write(
        src.join("helper.ts"),
        "export function helper() {}\nexport function boot() { helper(); }\n",
    )
    .expect("write typescript helper");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let graph = summary.graph.expect("graph");
    for (caller, callee) in [
        ("src/worker.py#main", "src/worker.py#run_job"),
        ("src/lib.rs#run_app", "src/lib.rs#load_state"),
        ("src/helper.ts#boot", "src/helper.ts#helper"),
    ] {
        assert!(
            graph.symbol_edges.iter().any(|edge| {
                edge.from == caller
                    && edge.to == callee
                    && edge.kind == RepoGraphEdgeKind::CallReference
                    && edge.reason == "AST call expression inside indexed symbol"
            }),
            "missing symbol-level call edge {caller} -> {callee}"
        );
    }
}

#[test]
fn bounds_commonjs_require_to_its_argument() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("worker.js"), "module.exports = {}\n").expect("write worker");
    std::fs::write(src.join("loaded.js"), "module.exports = {}\n").expect("write loaded");
    std::fs::write(
        src.join("consumer.js"),
        "const worker = require(\"./worker\"); console.log(\"loaded\");\n",
    )
    .expect("write consumer");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.import_edges.iter().any(|edge| {
        edge.from == "src/consumer.js"
            && edge.to == "src/worker.js"
            && edge.kind == RepoGraphEdgeKind::ImportReference
    }));
    assert!(!graph
        .import_edges
        .iter()
        .any(|edge| { edge.from == "src/consumer.js" && edge.to == "src/loaded.js" }));
}

#[test]
fn suppresses_ambiguous_cross_file_name_only_edges() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("first.ts"),
        "export function run() {}\nexport function start() { run(); }\n",
    )
    .expect("write first");
    std::fs::write(
        src.join("second.ts"),
        "export function run() {}\nexport function other() { run(); }\n",
    )
    .expect("write second");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/first.ts#start"
            && edge.to == "src/second.ts#run"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/second.ts#other"
            && edge.to == "src/first.ts#run"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn preserves_same_file_calls_when_duplicate_names_exist_elsewhere() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("first.ts"),
        "export function run() {}\nexport function start() { run(); }\n",
    )
    .expect("write first");
    std::fs::write(src.join("second.ts"), "export function run() {}\n").expect("write second");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/first.ts#start"
            && edge.to == "src/first.ts#run"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn does_not_treat_object_receiver_as_global_callable_reference() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("entry.ts"),
        "export function start() { client.run(); }\n",
    )
    .expect("write entry");
    std::fs::write(src.join("helper.ts"), "export function run() {}\n").expect("write helper");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(!graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/entry.ts#start"
            && edge.to == "src/helper.ts#run"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn preserves_direct_same_file_call_when_member_call_shares_the_name() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("entry.ts"),
        "function run() {}\nexport function start() { client.run(); run(); }\n",
    )
    .expect("write entry");

    let graph = summarize_repo(root.path())
        .expect("summarize repo")
        .graph
        .expect("graph");
    assert!(graph.symbol_edges.iter().any(|edge| {
        edge.from == "src/entry.ts#start"
            && edge.to == "src/entry.ts#run"
            && edge.kind == RepoGraphEdgeKind::CallReference
    }));
}

#[test]
fn resolves_import_aliases_for_typescript_python_and_rust_calls() {
    let root = tempfile::tempdir().expect("create repo");
    let src = root.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(src.join("helpers.ts"), "export function runTask() {}\n")
        .expect("write typescript helper");
    std::fs::write(
        src.join("consumer.ts"),
        "import { runTask as execute } from './helpers';\nexport function start() { execute(); }\n",
    )
    .expect("write typescript consumer");
    std::fs::write(
        src.join("py_helpers.py"),
        "def run_task():\n    return None\n",
    )
    .expect("write python helper");
    std::fs::write(
        src.join("worker.py"),
        "from .py_helpers import run_task as execute_task\n\ndef main():\n    execute_task()\n",
    )
    .expect("write python consumer");
    std::fs::write(src.join("state.rs"), "pub fn load_state() {}\n").expect("write rust helper");
    std::fs::write(
        src.join("app.rs"),
        "use crate::state::load_state as read_state;\nfn boot() { read_state(); }\n",
    )
    .expect("write rust consumer");

    let summary = summarize_repo(root.path()).expect("summarize repo");
    let graph = summary.graph.expect("graph");
    for (caller, callee) in [
        ("src/consumer.ts#start", "src/helpers.ts#runTask"),
        ("src/worker.py#main", "src/py_helpers.py#run_task"),
        ("src/app.rs#boot", "src/state.rs#load_state"),
    ] {
        assert!(
            graph.symbol_edges.iter().any(|edge| {
                edge.from == caller
                    && edge.to == callee
                    && edge.kind == RepoGraphEdgeKind::CallReference
                    && edge.reason == "AST call expression resolved through local import binding"
            }),
            "missing semantically resolved call edge {caller} -> {callee}"
        );
    }
}
