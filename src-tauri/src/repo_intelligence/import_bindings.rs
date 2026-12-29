use super::*;

/// Add call edges that are resolved through local import bindings. This is
/// deliberately a local, bounded resolver: it follows static TS/JS/Python/
/// Rust import declarations only and never executes code or claims type-level
/// dispatch. The older name matcher above remains as a compatibility fallback.
pub(super) fn build_semantic_call_reference_edges(
    repo_root: &Path,
    files: &[RepoFileSignal],
    symbols: &[RepoSymbol],
) -> Vec<RepoGraphEdge> {
    let mut edges = Vec::new();
    for file in files.iter().filter(|file| {
        matches!(file.role, RepoFileRole::Source | RepoFileRole::Test)
            && matches!(
                file.language.as_str(),
                "TypeScript" | "JavaScript" | "React" | "Rust" | "Python"
            )
    }) {
        let Ok(content) = std::fs::read_to_string(repo_root.join(&file.path)) else {
            continue;
        };
        let bindings = extract_import_bindings(file, &content);
        if bindings.is_empty() {
            continue;
        }
        let Some(call_sites) = extract_call_sites_with_tree_sitter(file, &content) else {
            continue;
        };
        for (caller, names) in call_sites {
            for binding in &bindings {
                if !names.contains(&binding.local) {
                    continue;
                }
                let Some(target_file) =
                    resolve_import_specifier(&file.path, &binding.specifier, files)
                else {
                    continue;
                };
                let direct_target_names = binding.imported.clone().into_iter().collect::<Vec<_>>();
                let direct_target_exists = direct_target_names.iter().any(|name| {
                    symbols
                        .iter()
                        .any(|symbol| symbol.file == target_file.path && symbol.name == *name)
                });
                let reexport = if !direct_target_exists {
                    binding.imported.as_deref().and_then(|imported| {
                        resolve_local_reexport(repo_root, target_file, imported, files)
                    })
                } else {
                    None
                };
                let default_name =
                    if binding.imported.as_deref() == Some("default") && reexport.is_none() {
                        resolve_default_export_name(repo_root, target_file)
                    } else {
                        None
                    };
                let target_path = reexport
                    .as_ref()
                    .map(|(path, _)| path.as_str())
                    .unwrap_or(target_file.path.as_str());
                let target_name = reexport
                    .as_ref()
                    .map(|(_, name)| name.as_str())
                    .or(default_name.as_deref())
                    .or(binding.imported.as_deref());
                let namespace_member_names = binding
                    .imported
                    .is_none()
                    .then(|| namespace_member_call_names(&content, &binding.local))
                    .unwrap_or_default();
                let namespace_target_names = if binding.imported.is_none() {
                    namespace_member_names
                        .iter()
                        .filter_map(|name| {
                            if explicitly_exports_symbol(repo_root, &target_file.path, name) {
                                Some((target_file.path.clone(), name.clone()))
                            } else {
                                resolve_local_reexport(repo_root, target_file, name, files)
                            }
                        })
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                let target_symbols = symbols.iter().filter(|symbol| match target_name {
                    Some(name) => symbol.file == target_path && symbol.name == name,
                    None => namespace_target_names
                        .iter()
                        .any(|(path, name)| path == &symbol.file && name == &symbol.name),
                });
                for target in target_symbols {
                    let from = caller
                        .as_ref()
                        .map(|name| format!("{}#{name}", file.path))
                        .unwrap_or_else(|| file.path.clone());
                    push_unbounded_graph_edge(
                        &mut edges,
                        RepoGraphEdge {
                            from,
                            to: format!("{}#{}", target.file, target.name),
                            kind: RepoGraphEdgeKind::CallReference,
                            reason: "AST call expression resolved through local import binding"
                                .into(),
                        },
                        160,
                    );
                    if edges.len() >= 160 {
                        return edges;
                    }
                }
            }
        }
    }
    edges
}

/// Resolve up to three static local TypeScript/JavaScript re-exports from barrel
/// files. It follows only `export { ... } from` and `export * from` declarations,
/// rejects cycles/ambiguity, and never evaluates dynamic exports.
pub(super) fn resolve_local_reexport(
    repo_root: &Path,
    barrel: &RepoFileSignal,
    imported: &str,
    files: &[RepoFileSignal],
) -> Option<(String, String)> {
    resolve_local_reexport_at_depth(repo_root, barrel, imported, files, 0, &BTreeSet::new())
}

pub(super) fn resolve_local_reexport_at_depth(
    repo_root: &Path,
    barrel: &RepoFileSignal,
    imported: &str,
    files: &[RepoFileSignal],
    depth: usize,
    visited: &BTreeSet<String>,
) -> Option<(String, String)> {
    if visited.contains(&barrel.path) {
        return None;
    }
    let mut visited = visited.clone();
    visited.insert(barrel.path.clone());
    let content = std::fs::read_to_string(repo_root.join(&barrel.path)).ok()?;
    let mut statements = Vec::new();
    let mut parser = tree_sitter::Parser::new();
    let language = tree_sitter_language_for_language_name(&barrel.language)?;
    parser.set_language(&language).ok()?;
    let tree = parser.parse(&content, None)?;
    collect_export_statement_texts(tree.root_node(), content.as_bytes(), &mut statements);
    let mut wildcard_candidates = Vec::new();
    for statement in statements {
        let statement = statement.trim();
        let Some(rest) = statement.strip_prefix("export ") else {
            continue;
        };
        let Some((clause, source)) = rest.split_once(" from ") else {
            continue;
        };
        let source = source
            .trim()
            .trim_end_matches([';', ','])
            .trim_matches(['"', '\'', '`'])
            .trim();
        if source.is_empty() {
            continue;
        }
        let Some(target) = resolve_import_specifier(&barrel.path, source, files) else {
            continue;
        };
        if clause.trim() == "*" {
            if imported != "default" && !visited.contains(&target.path) {
                if explicitly_exports_symbol(repo_root, &target.path, imported) {
                    wildcard_candidates.push((target.path.clone(), imported.to_string()));
                } else if depth < 2 {
                    if let Some(nested) = resolve_local_reexport_at_depth(
                        repo_root,
                        &target,
                        imported,
                        files,
                        depth + 1,
                        &visited,
                    ) {
                        wildcard_candidates.push(nested);
                    }
                }
            }
            continue;
        }
        let clause = clause.trim();
        let Some(inner) = clause
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
        else {
            continue;
        };
        for item in inner.split(',') {
            let parts = item.split_whitespace().collect::<Vec<_>>();
            let Some(original) = parts.first() else {
                continue;
            };
            let exported = parts
                .iter()
                .position(|part| *part == "as")
                .and_then(|index| parts.get(index + 1))
                .copied()
                .unwrap_or(original);
            if exported == imported {
                if *original == "default" {
                    if let Some(default_name) = resolve_default_export_name(repo_root, target) {
                        return Some((target.path.clone(), default_name));
                    }
                } else if explicitly_exports_symbol(repo_root, &target.path, original) {
                    return Some((target.path.clone(), (*original).to_string()));
                } else if depth < 2 && !visited.contains(&target.path) {
                    if let Some(nested) = resolve_local_reexport_at_depth(
                        repo_root,
                        &target,
                        original,
                        files,
                        depth + 1,
                        &visited,
                    ) {
                        return Some(nested);
                    }
                }
            }
        }
    }
    (wildcard_candidates.len() == 1).then(|| wildcard_candidates.remove(0))
}

pub(super) fn resolve_default_export_name(
    repo_root: &Path,
    target: &RepoFileSignal,
) -> Option<String> {
    let content = std::fs::read_to_string(repo_root.join(&target.path)).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("export default ") else {
            continue;
        };
        let rest = rest.trim_start_matches("async ");
        if rest.starts_with("function ") || rest.starts_with("class ") {
            return rest
                .split_whitespace()
                .nth(1)
                .and_then(|value| value.split(['(', '{']).next())
                .map(str::to_string);
        }
    }
    for line in content.lines() {
        let trimmed = line.trim();
        let Some(inner) = trimmed
            .strip_prefix("export {")
            .and_then(|value| value.split('}').next())
        else {
            continue;
        };
        for item in inner.split(',') {
            let parts = item.split_whitespace().collect::<Vec<_>>();
            if parts.get(1) == Some(&"as") && parts.get(2) == Some(&"default") {
                return parts.first().map(|value| (*value).to_string());
            }
        }
    }
    None
}

pub(super) fn explicitly_exports_symbol(repo_root: &Path, target_path: &str, name: &str) -> bool {
    if name == "default" {
        return false;
    }
    let Ok(content) = std::fs::read_to_string(repo_root.join(target_path)) else {
        return false;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("export ") else {
            continue;
        };
        let rest = rest.strip_prefix("default ").unwrap_or(rest);
        if rest.starts_with("function ")
            || rest.starts_with("class ")
            || rest.starts_with("const ")
            || rest.starts_with("let ")
            || rest.starts_with("var ")
        {
            let declared = rest
                .split_whitespace()
                .nth(1)
                .and_then(|value| value.split(['(', '=', ';']).next())
                .unwrap_or_default();
            if declared == name {
                return true;
            }
        }
        if !rest.contains(" from ") {
            if let Some(inner) = rest
                .strip_prefix('{')
                .and_then(|value| value.split('}').next())
            {
                for item in inner.split(',') {
                    let parts = item.split_whitespace().collect::<Vec<_>>();
                    let exported = parts
                        .iter()
                        .position(|part| *part == "as")
                        .and_then(|index| parts.get(index + 1))
                        .copied()
                        .unwrap_or_else(|| parts.first().copied().unwrap_or_default());
                    if exported == name {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub(super) fn collect_export_statement_texts(
    node: tree_sitter::Node<'_>,
    source: &[u8],
    statements: &mut Vec<String>,
) {
    if node.kind() == "export_statement" {
        if let Ok(text) = node.utf8_text(source) {
            statements.push(text.to_string());
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_export_statement_texts(child, source, statements);
    }
}

pub(super) fn extract_import_bindings(
    file: &RepoFileSignal,
    content: &str,
) -> Vec<RepoImportBinding> {
    match file.language.as_str() {
        "TypeScript" | "JavaScript" | "React" => extract_js_import_bindings(content),
        "Python" => extract_python_import_bindings(content),
        "Rust" => extract_rust_import_bindings(content),
        _ => Vec::new(),
    }
}

pub(super) fn extract_js_import_bindings(content: &str) -> Vec<RepoImportBinding> {
    // Join lines so multiline named imports are handled without a permissive
    // regex. Split on semicolons; this intentionally only accepts declarations
    // beginning with `import ` and therefore ignores dynamic import() calls.
    let joined = content.replace(['\n', '\r'], " ");
    let mut bindings = Vec::new();
    for statement in joined.split(';') {
        let statement = statement.trim();
        bindings.extend(extract_commonjs_destructuring_bindings(statement));
        let Some(rest) = statement.strip_prefix("import ") else {
            continue;
        };
        if rest.starts_with('(') {
            continue;
        }
        let Some((clause, source)) = rest.split_once(" from ") else {
            continue;
        };
        let source = source
            .trim()
            .trim_end_matches([';', ','])
            .trim_matches(['"', '\'', '`']);
        if source.is_empty() {
            continue;
        }
        let clause = clause.trim();
        if let Some(namespace) = clause.strip_prefix("* as ") {
            let local = namespace.trim();
            if !local.is_empty() {
                bindings.push(RepoImportBinding {
                    local: local.to_string(),
                    imported: None,
                    specifier: source.to_string(),
                });
            }
            continue;
        }
        if let Some(open) = clause.find('{') {
            let close = clause.rfind('}').unwrap_or(clause.len());
            for item in clause[open + 1..close].split(',') {
                let parts = item
                    .split_whitespace()
                    .filter(|part| *part != "as")
                    .collect::<Vec<_>>();
                let Some(imported) = parts.first() else {
                    continue;
                };
                let local = parts.get(1).copied().unwrap_or(imported);
                bindings.push(RepoImportBinding {
                    local: local.to_string(),
                    imported: Some(imported.to_string()),
                    specifier: source.to_string(),
                });
            }
        }
        // A default import is a callable binding only when the target exposes
        // a symbol named `default`; retaining it as an explicit binding lets
        // future parsers resolve that export without guessing a function.
        let default_part = clause.split(',').next().unwrap_or("").trim();
        if !default_part.is_empty()
            && !default_part.starts_with('{')
            && !default_part.starts_with('*')
        {
            bindings.push(RepoImportBinding {
                local: default_part.to_string(),
                imported: Some("default".to_string()),
                specifier: source.to_string(),
            });
        }
    }
    bindings
}
