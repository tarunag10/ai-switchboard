use super::*;

pub(super) fn build_package_dependency_edges(
    repo_root: &Path,
    files: &[RepoFileSignal],
) -> Vec<RepoGraphEdge> {
    let Some(package_json) = files.iter().find(|file| file.path == "package.json") else {
        return Vec::new();
    };
    let Ok(package_content) = std::fs::read_to_string(repo_root.join(&package_json.path)) else {
        return Vec::new();
    };
    let packages = package_dependency_names(&package_content);
    if packages.is_empty() {
        return Vec::new();
    }

    let mut edges = Vec::new();
    for file in files.iter().filter(|file| {
        matches!(file.role, RepoFileRole::Source | RepoFileRole::Test)
            && matches!(
                file.language.as_str(),
                "TypeScript" | "JavaScript" | "React"
            )
    }) {
        let Ok(content) = std::fs::read_to_string(repo_root.join(&file.path)) else {
            continue;
        };
        for specifier in extract_import_specifiers(&content, &file.language) {
            if specifier.starts_with('.') || specifier.starts_with("crate:") {
                continue;
            }
            let Some(package_name) = package_name_from_specifier(&specifier) else {
                continue;
            };
            if !packages.contains(&package_name) {
                continue;
            }
            push_unbounded_graph_edge(
                &mut edges,
                RepoGraphEdge {
                    from: file.path.clone(),
                    to: package_json.path.clone(),
                    kind: RepoGraphEdgeKind::PackageDependency,
                    reason: format!("source imports package {package_name}"),
                },
                80,
            );
            if edges.len() >= 80 {
                return edges;
            }
        }
    }
    edges
}

pub(super) fn build_package_script_edges(
    repo_root: &Path,
    files: &[RepoFileSignal],
) -> Vec<RepoGraphEdge> {
    let Some(package_json) = files.iter().find(|file| file.path == "package.json") else {
        return Vec::new();
    };
    let Ok(package_content) = std::fs::read_to_string(repo_root.join(&package_json.path)) else {
        return Vec::new();
    };
    let scripts = package_scripts(&package_content);
    if scripts.is_empty() {
        return Vec::new();
    }

    let mut edges = Vec::new();
    for (script_name, command) in &scripts {
        for specifier in shell_script_specifiers(command) {
            let Some(target) = resolve_import_specifier(&package_json.path, &specifier, files)
            else {
                continue;
            };
            let display_specifier = specifier.strip_prefix("repo:").unwrap_or(&specifier);
            push_unbounded_graph_edge(
                &mut edges,
                RepoGraphEdge {
                    from: package_json.path.clone(),
                    to: target.path.clone(),
                    kind: RepoGraphEdgeKind::ImportReference,
                    reason: format!("package script {script_name} invokes {display_specifier}"),
                },
                80,
            );
            if edges.len() >= 80 {
                return edges;
            }
        }
        for invoked_script in package_run_specifiers(command) {
            if !scripts.contains_key(&invoked_script) {
                continue;
            }
            push_unbounded_graph_edge(
                &mut edges,
                RepoGraphEdge {
                    from: package_json.path.clone(),
                    to: format!("{}#script:{invoked_script}", package_json.path),
                    kind: RepoGraphEdgeKind::ImportReference,
                    reason: format!("package script {script_name} runs script {invoked_script}"),
                },
                80,
            );
            if edges.len() >= 80 {
                return edges;
            }
        }
    }
    edges
}

pub(super) fn package_dependency_names(package_json: &str) -> BTreeSet<String> {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(package_json) else {
        return BTreeSet::new();
    };
    [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ]
    .into_iter()
    .filter_map(|key| parsed.get(key)?.as_object())
    .flat_map(|deps| deps.keys().cloned())
    .collect()
}

pub(super) fn package_scripts(package_json: &str) -> BTreeMap<String, String> {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(package_json) else {
        return BTreeMap::new();
    };
    parsed
        .get("scripts")
        .and_then(|scripts| scripts.as_object())
        .map(|scripts| {
            scripts
                .iter()
                .filter_map(|(name, command)| {
                    command
                        .as_str()
                        .map(|command| (name.clone(), command.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn package_run_specifiers(command: &str) -> Vec<String> {
    let mut scripts = BTreeSet::new();
    let tokens = command
        .split([' ', '\t', ';', '&', '|', '(', ')'])
        .map(|token| token.trim_matches(['"', '\'']))
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>();
    for window in tokens.windows(3) {
        if matches!(window[0], "npm" | "pnpm" | "yarn" | "bun") && window[1] == "run" {
            scripts.insert(window[2].to_string());
        }
    }
    for window in tokens.windows(2) {
        if matches!(window[0], "npm" | "pnpm" | "yarn" | "bun")
            && !matches!(window[1], "run" | "exec" | "x" | "dlx" | "install")
        {
            scripts.insert(window[1].to_string());
        }
    }
    scripts.into_iter().collect()
}

pub(super) fn package_name_from_specifier(specifier: &str) -> Option<String> {
    if specifier.is_empty() || specifier.starts_with('.') || specifier.starts_with('/') {
        return None;
    }
    if specifier.starts_with('@') {
        let mut parts = specifier.split('/');
        let scope = parts.next()?;
        let name = parts.next()?;
        return Some(format!("{scope}/{name}"));
    }
    specifier.split('/').next().map(str::to_string)
}

pub(super) fn build_call_reference_edges(
    repo_root: &Path,
    files: &[RepoFileSignal],
    symbols: &[RepoSymbol],
) -> Vec<RepoGraphEdge> {
    let callable_symbols = symbols
        .iter()
        .filter(|symbol| {
            matches!(
                symbol.kind,
                RepoSymbolKind::Function | RepoSymbolKind::Const
            )
        })
        .take(120)
        .collect::<Vec<_>>();
    let callable_name_counts =
        callable_symbols
            .iter()
            .fold(BTreeMap::new(), |mut counts, symbol| {
                *counts.entry(symbol.name.as_str()).or_insert(0usize) += 1;
                counts
            });
    let mut edges = Vec::new();
    for file in files.iter().filter(|file| {
        matches!(file.role, RepoFileRole::Source | RepoFileRole::Test)
            && matches!(
                file.language.as_str(),
                "TypeScript" | "JavaScript" | "React" | "Rust" | "Python" | "Swift"
            )
    }) {
        let Ok(content) = std::fs::read_to_string(repo_root.join(&file.path)) else {
            continue;
        };
        let ast_call_sites = extract_call_sites_with_tree_sitter(file, &content);
        let ast_call_names = ast_call_sites.as_ref().map(|sites| {
            sites
                .iter()
                .flat_map(|(_, names)| names.iter().cloned())
                .collect::<BTreeSet<_>>()
        });
        let unresolved_local_imports = extract_import_bindings(file, &content)
            .into_iter()
            .filter_map(|binding| {
                let imported = binding.imported?;
                let target_file = resolve_import_specifier(&file.path, &binding.specifier, files)?;
                let direct_target_exists = symbols
                    .iter()
                    .any(|symbol| symbol.file == target_file.path && symbol.name == imported);
                if direct_target_exists {
                    return None;
                }
                let resolved_reexport =
                    resolve_local_reexport(repo_root, target_file, &imported, files);
                resolved_reexport.is_none().then_some(binding.local)
            })
            .collect::<BTreeSet<_>>();

        // Keep the existing file -> symbol edge for compatibility, while
        // adding a more useful symbol -> symbol edge whenever the call is
        // nested in an indexed function/method. The latter turns the bounded
        // graph from a file-level reference list into an actionable local
        // call graph without attempting unsafe whole-program resolution.
        if let Some(call_sites) = ast_call_sites {
            for (caller, names) in call_sites {
                for symbol in &callable_symbols {
                    if !names.contains(&symbol.name) {
                        continue;
                    }
                    if symbol.file != file.path && unresolved_local_imports.contains(&symbol.name) {
                        continue;
                    }
                    if callable_name_counts
                        .get(symbol.name.as_str())
                        .copied()
                        .unwrap_or(0)
                        > 1
                        && symbol.file != file.path
                    {
                        continue;
                    }
                    // Member-call suppression is only a cross-file guard. A
                    // file may legitimately contain both `run()` and
                    // `client.run()`; suppressing the whole file would erase
                    // the direct same-file edge.
                    if symbol.file != file.path
                        && contains_member_call_reference(&content, &symbol.name)
                    {
                        continue;
                    }
                    let from = caller
                        .as_ref()
                        .map(|name| format!("{}#{name}", file.path))
                        .unwrap_or_else(|| file.path.clone());
                    push_unbounded_graph_edge(
                        &mut edges,
                        RepoGraphEdge {
                            from,
                            to: format!("{}#{}", symbol.file, symbol.name),
                            kind: RepoGraphEdgeKind::CallReference,
                            reason: if caller.is_some() {
                                "AST call expression inside indexed symbol".into()
                            } else {
                                "AST call expression references callable symbol".into()
                            },
                        },
                        160,
                    );
                    if edges.len() >= 160 {
                        return edges;
                    }
                }
            }
        }

        // Tree-sitter is intentionally best-effort. Keep the existing text
        // fallback for malformed/unsupported syntax and for languages where
        // no parser is available.
        for symbol in &callable_symbols {
            if file.path == symbol.file {
                continue;
            }
            if unresolved_local_imports.contains(&symbol.name) {
                continue;
            }
            if callable_name_counts
                .get(symbol.name.as_str())
                .copied()
                .unwrap_or(0)
                > 1
            {
                continue;
            }
            if contains_member_call_reference(&content, &symbol.name) {
                continue;
            }
            let ast_match = ast_call_names
                .as_ref()
                .is_some_and(|names| names.contains(&symbol.name));
            if !ast_match && !contains_call_reference(&content, &symbol.name) {
                continue;
            }
            push_unbounded_graph_edge(
                &mut edges,
                RepoGraphEdge {
                    from: file.path.clone(),
                    to: format!("{}#{}", symbol.file, symbol.name),
                    kind: RepoGraphEdgeKind::CallReference,
                    reason: if ast_match {
                        "AST call expression references callable symbol".into()
                    } else {
                        "source text references callable symbol".into()
                    },
                },
                160,
            );
            if edges.len() >= 160 {
                return edges;
            }
        }
    }
    edges
}

#[derive(Debug, Clone)]
pub(super) struct RepoImportBinding {
    /// Name used at the call site.
    pub(crate) local: String,
    /// Exported symbol name. `None` denotes a namespace/module binding.
    pub(crate) imported: Option<String>,
    /// Import specifier resolved against the indexed file list.
    pub(crate) specifier: String,
}
