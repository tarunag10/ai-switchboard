use super::*;

/// Resolve only static CommonJS object destructuring declarations. This keeps
/// the semantic graph useful for legacy JS without pretending to understand
/// dynamic require(), computed properties, reassignment, or module.exports
/// runtime behavior.
pub(super) fn extract_commonjs_destructuring_bindings(statement: &str) -> Vec<RepoImportBinding> {
    let Some(rest) = ["const ", "let ", "var "]
        .iter()
        .find_map(|prefix| statement.strip_prefix(prefix))
    else {
        return Vec::new();
    };
    let Some(open) = rest.find('{') else {
        return Vec::new();
    };
    let Some(close) = rest[open + 1..].find('}').map(|offset| open + 1 + offset) else {
        return Vec::new();
    };
    let Some(equals) = rest[close + 1..].find('=').map(|offset| close + 1 + offset) else {
        return Vec::new();
    };
    let pattern = rest[open + 1..close].trim();
    let initializer = rest[equals + 1..].trim();
    if pattern.is_empty() || !initializer.starts_with("require(") {
        return Vec::new();
    }
    let Some(specifier) = quoted_import_specifier(initializer) else {
        return Vec::new();
    };
    let mut bindings = Vec::new();
    for item in pattern.split(',') {
        let item = item.trim();
        if item.is_empty() || item.starts_with("...") {
            continue;
        }
        let parts = item.split(':').map(str::trim).collect::<Vec<_>>();
        if parts.len() > 2 || parts.iter().any(|part| !is_js_identifier(part)) {
            continue;
        }
        let imported = parts[0];
        let local = parts.get(1).copied().unwrap_or(imported);
        bindings.push(RepoImportBinding {
            local: local.to_string(),
            imported: Some(imported.to_string()),
            specifier: specifier.clone(),
        });
    }
    bindings
}

pub(super) fn is_js_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first == '_' || first == '$' || first.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch == '$' || ch.is_ascii_alphanumeric())
}

pub(super) fn extract_python_import_bindings(content: &str) -> Vec<RepoImportBinding> {
    let mut bindings = Vec::new();
    for line in content.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(rest) = line.strip_prefix("from ") {
            let Some((module, imported)) = rest.split_once(" import ") else {
                continue;
            };
            let module = module.trim();
            if module.is_empty() {
                continue;
            }
            let specifier = format!("py:{module}");
            for item in imported.split(',') {
                let parts = item
                    .split_whitespace()
                    .filter(|part| *part != "as")
                    .collect::<Vec<_>>();
                let Some(name) = parts.first() else {
                    continue;
                };
                let local = parts.get(1).copied().unwrap_or(name);
                if *name == "*" {
                    bindings.push(RepoImportBinding {
                        local: local.to_string(),
                        imported: None,
                        specifier: specifier.clone(),
                    });
                } else {
                    bindings.push(RepoImportBinding {
                        local: local.to_string(),
                        imported: Some(name.to_string()),
                        specifier: specifier.clone(),
                    });
                }
            }
            continue;
        }
        let Some(rest) = line.strip_prefix("import ") else {
            continue;
        };
        for item in rest.split(',') {
            let parts = item
                .split_whitespace()
                .filter(|part| *part != "as")
                .collect::<Vec<_>>();
            let Some(module) = parts.first() else {
                continue;
            };
            let local = parts
                .get(1)
                .copied()
                .unwrap_or(module.rsplit('.').next().unwrap_or(module));
            bindings.push(RepoImportBinding {
                local: local.to_string(),
                imported: None,
                specifier: format!("py:{module}"),
            });
        }
    }
    bindings
}

pub(super) fn extract_rust_import_bindings(content: &str) -> Vec<RepoImportBinding> {
    let mut bindings = Vec::new();
    for line in content.lines() {
        let line = line.trim().trim_end_matches(';');
        let Some(path) = line
            .strip_prefix("use crate::")
            .or_else(|| line.strip_prefix("pub use crate::"))
        else {
            continue;
        };
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        if let Some((module, members)) = path.split_once("::{") {
            let module = module.trim();
            let specifier = format!("crate:{module}");
            for member in members.trim_end_matches('}').split(',') {
                let parts = member
                    .split_whitespace()
                    .filter(|part| *part != "as")
                    .collect::<Vec<_>>();
                let Some(name) = parts.first() else {
                    continue;
                };
                let local = parts.get(1).copied().unwrap_or(name);
                bindings.push(RepoImportBinding {
                    local: local.to_string(),
                    imported: (*name != "*").then(|| name.to_string()),
                    specifier: specifier.clone(),
                });
            }
            continue;
        }
        let mut parts = path.split("::").collect::<Vec<_>>();
        let Some(member) = parts.pop() else {
            continue;
        };
        let module = parts.join("::");
        let member_parts = member
            .split_whitespace()
            .filter(|part| *part != "as")
            .collect::<Vec<_>>();
        let Some(name) = member_parts.first() else {
            continue;
        };
        let local = member_parts.get(1).copied().unwrap_or(name);
        if module.is_empty() || name.is_empty() {
            continue;
        }
        bindings.push(RepoImportBinding {
            local: local.to_string(),
            imported: Some(name.to_string()),
            specifier: format!("crate:{module}"),
        });
    }
    bindings
}

/// Return each parsed call expression together with the nearest indexed
/// function/method that contains it. A `None` caller represents a top-level
/// call and intentionally keeps the historical file-level edge shape.
pub(super) fn extract_call_sites_with_tree_sitter(
    file: &RepoFileSignal,
    content: &str,
) -> Option<Vec<(Option<String>, BTreeSet<String>)>> {
    let mut parser = tree_sitter::Parser::new();
    let language_ref = tree_sitter_language_for_language_name(&file.language)?;
    parser.set_language(&language_ref).ok()?;
    let tree = parser.parse(content, None)?;
    let mut sites = Vec::new();
    collect_ast_call_sites(file, content.as_bytes(), tree.root_node(), None, &mut sites);
    Some(sites)
}

pub(super) fn collect_ast_call_sites(
    file: &RepoFileSignal,
    source: &[u8],
    node: tree_sitter::Node<'_>,
    caller: Option<String>,
    sites: &mut Vec<(Option<String>, BTreeSet<String>)>,
) {
    let node_symbol = symbol_from_ast_node(file, source, node, None);
    let next_caller = node_symbol
        .filter(|symbol| matches!(symbol.kind, RepoSymbolKind::Function))
        .map(|symbol| symbol.name)
        .or(caller);

    if matches!(node.kind(), "call_expression" | "call") {
        let mut names = BTreeSet::new();
        if let Some(function) = node.child_by_field_name("function") {
            collect_call_target_names(source, function, &mut names);
        }
        if !names.is_empty() {
            sites.push((next_caller.clone(), names));
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_ast_call_sites(file, source, child, next_caller.clone(), sites);
    }
}

pub(super) fn collect_call_target_names(
    source: &[u8],
    node: tree_sitter::Node<'_>,
    calls: &mut BTreeSet<String>,
) {
    if matches!(
        node.kind(),
        "identifier"
            | "property_identifier"
            | "field_identifier"
            | "shorthand_field_identifier"
            | "type_identifier"
    ) {
        if let Ok(name) = node.utf8_text(source) {
            if !name.is_empty() {
                calls.insert(name.to_string());
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_call_target_names(source, child, calls);
    }
}

pub(super) fn extract_import_specifiers(content: &str, language: &str) -> Vec<String> {
    let mut specifiers = BTreeSet::new();
    if let Some(ast_specifiers) = extract_import_specifiers_with_tree_sitter(content, language) {
        specifiers.extend(ast_specifiers);
    }
    for line in content.lines() {
        let trimmed = line.trim();
        if matches!(language, "TypeScript" | "JavaScript" | "React") {
            if let Some(specifier) = quoted_import_specifier(trimmed) {
                specifiers.insert(specifier);
            }
        }
        if language == "Rust" {
            if let Some(module) = trimmed
                .strip_prefix("mod ")
                .and_then(|rest| rest.strip_suffix(';'))
            {
                specifiers.insert(format!("./{}", module.trim()));
            }
            if let Some(crate_path) = trimmed.strip_prefix("use crate::") {
                let crate_path = crate_path
                    .trim_end_matches(';')
                    .split([' ', '{'])
                    .next()
                    .unwrap_or("")
                    .trim();
                if !crate_path.is_empty() {
                    specifiers.insert(format!("crate:{crate_path}"));
                }
            }
        }
        if language == "Python" {
            specifiers.extend(python_import_specifiers(trimmed));
        }
        if language == "Shell" {
            specifiers.extend(shell_script_specifiers(trimmed));
        }
    }
    if language == "CSS" {
        specifiers.extend(css_asset_specifiers(content));
    }
    if language == "HTML" {
        specifiers.extend(html_asset_specifiers(content));
    }
    specifiers.into_iter().collect()
}

pub(super) fn extract_import_specifiers_with_tree_sitter(
    content: &str,
    language: &str,
) -> Option<Vec<String>> {
    let mut parser = tree_sitter::Parser::new();
    let language_ref = tree_sitter_language_for_language_name(language)?;
    parser.set_language(&language_ref).ok()?;
    let tree = parser.parse(content, None)?;
    let mut specifiers = BTreeSet::new();
    collect_ast_import_specifiers(
        language,
        content.as_bytes(),
        tree.root_node(),
        &mut specifiers,
    );
    Some(specifiers.into_iter().collect())
}

pub(super) fn tree_sitter_language_for_language_name(
    language: &str,
) -> Option<tree_sitter::Language> {
    match language {
        "TypeScript" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "React" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        "JavaScript" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "Rust" => Some(tree_sitter_rust::LANGUAGE.into()),
        "Python" => Some(tree_sitter_python::LANGUAGE.into()),
        _ => None,
    }
}

pub(super) fn collect_ast_import_specifiers(
    language: &str,
    source: &[u8],
    node: tree_sitter::Node<'_>,
    specifiers: &mut BTreeSet<String>,
) {
    if matches!(language, "TypeScript" | "JavaScript" | "React")
        && matches!(node.kind(), "import_statement" | "export_statement")
    {
        collect_quoted_ast_strings(source, node, specifiers);
    }
    if matches!(language, "TypeScript" | "JavaScript" | "React")
        && node.kind() == "call_expression"
        && is_import_like_call(source, node)
    {
        collect_quoted_ast_strings(source, node, specifiers);
    }
    if language == "Rust" {
        if node.kind() == "mod_item" {
            if let Some(name) = node.child_by_field_name("name").and_then(|name| {
                name.utf8_text(source)
                    .ok()
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            }) {
                specifiers.insert(format!("./{name}"));
            }
        }
        if node.kind() == "use_declaration" {
            if let Ok(text) = node.utf8_text(source) {
                specifiers.extend(rust_use_specifiers(text));
            }
        }
    }
    if language == "Python" && matches!(node.kind(), "import_statement" | "import_from_statement") {
        if let Ok(text) = node.utf8_text(source) {
            specifiers.extend(python_import_specifiers(text));
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_ast_import_specifiers(language, source, child, specifiers);
    }
}

pub(super) fn is_import_like_call(source: &[u8], node: tree_sitter::Node<'_>) -> bool {
    let Some(function) = node.child_by_field_name("function") else {
        return false;
    };
    function
        .utf8_text(source)
        .ok()
        .is_some_and(|text| matches!(text.trim(), "require" | "import"))
}

pub(super) fn collect_quoted_ast_strings(
    source: &[u8],
    node: tree_sitter::Node<'_>,
    specifiers: &mut BTreeSet<String>,
) {
    if matches!(
        node.kind(),
        "string" | "string_fragment" | "raw_string_literal"
    ) {
        if let Ok(text) = node.utf8_text(source) {
            let value = text.trim_matches(['"', '\'', '`']);
            if !value.is_empty() {
                specifiers.insert(value.to_string());
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_quoted_ast_strings(source, child, specifiers);
    }
}

pub(super) fn rust_use_specifiers(statement: &str) -> Vec<String> {
    let Some(rest) = statement
        .trim()
        .strip_prefix("use crate::")
        .or_else(|| statement.trim().strip_prefix("pub use crate::"))
    else {
        return Vec::new();
    };
    let module = rest
        .trim_end_matches(';')
        .split([' ', '{'])
        .next()
        .unwrap_or("")
        .trim();
    if module.is_empty() {
        Vec::new()
    } else {
        vec![format!("crate:{module}")]
    }
}
