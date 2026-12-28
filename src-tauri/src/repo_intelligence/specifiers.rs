use super::*;

pub(super) fn css_asset_specifiers(content: &str) -> Vec<String> {
    let mut specifiers = BTreeSet::new();
    for line in content.lines() {
        for specifier in css_line_asset_specifiers(line) {
            specifiers.insert(specifier);
        }
    }
    specifiers.into_iter().collect()
}

pub(super) fn css_line_asset_specifiers(line: &str) -> Vec<String> {
    let mut specifiers = Vec::new();
    let trimmed = line.trim();
    if let Some(import_tail) = trimmed.strip_prefix("@import") {
        if let Some(specifier) = first_css_asset_value(import_tail) {
            specifiers.push(specifier);
        }
    }

    let mut rest = trimmed;
    while let Some(start) = rest.find("url(") {
        let after_start = &rest[start + 4..];
        let Some(end) = after_start.find(')') else {
            break;
        };
        if let Some(specifier) = normalize_asset_specifier(&after_start[..end]) {
            specifiers.push(specifier);
        }
        rest = &after_start[end + 1..];
    }
    specifiers
}

pub(super) fn first_css_asset_value(value: &str) -> Option<String> {
    let value = value
        .trim()
        .trim_end_matches(';')
        .trim()
        .strip_prefix("url(")
        .unwrap_or(value.trim().trim_end_matches(';').trim())
        .trim_end_matches(')');
    normalize_asset_specifier(value)
}

pub(super) fn html_asset_specifiers(content: &str) -> Vec<String> {
    let mut specifiers = BTreeSet::new();
    for attribute in ["src", "href"] {
        for specifier in html_attribute_values(content, attribute) {
            if let Some(specifier) = normalize_asset_specifier(&specifier) {
                specifiers.insert(specifier);
            }
        }
    }
    specifiers.into_iter().collect()
}

pub(super) fn html_attribute_values(content: &str, attribute: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut rest = content;
    let needle = format!("{attribute}=");
    while let Some(start) = rest.to_ascii_lowercase().find(&needle) {
        let after = &rest[start + needle.len()..];
        let Some(quote) = after
            .chars()
            .next()
            .filter(|quote| *quote == '"' || *quote == '\'')
        else {
            rest = after;
            continue;
        };
        let value_start = quote.len_utf8();
        let Some(value_end) = after[value_start..].find(quote) else {
            break;
        };
        values.push(after[value_start..value_start + value_end].to_string());
        rest = &after[value_start + value_end + quote.len_utf8()..];
    }
    values
}

pub(super) fn normalize_asset_specifier(raw_specifier: &str) -> Option<String> {
    let specifier = raw_specifier.trim().trim_matches(['"', '\'']);
    if specifier.is_empty()
        || specifier.starts_with('#')
        || specifier.starts_with("http://")
        || specifier.starts_with("https://")
        || specifier.starts_with("data:")
        || specifier.starts_with("mailto:")
        || specifier.starts_with("tel:")
    {
        return None;
    }
    Some(
        specifier
            .strip_prefix('/')
            .map(|path| format!("repo:{path}"))
            .unwrap_or_else(|| specifier.to_string()),
    )
}

pub(super) fn shell_script_specifiers(line: &str) -> Vec<String> {
    let line = line.split('#').next().unwrap_or("").trim();
    if line.is_empty() {
        return Vec::new();
    }
    line.split([' ', '\t', ';', '&', '|', '(', ')'])
        .filter_map(|token| {
            let token = token.trim_matches(['"', '\'']);
            if !token.ends_with(".sh") {
                return None;
            }
            if token.starts_with("./") || token.starts_with("../") {
                return Some(token.to_string());
            }
            if token.starts_with("scripts/")
                || token.starts_with("bin/")
                || token.starts_with("tools/")
            {
                return Some(format!("repo:{token}"));
            }
            None
        })
        .collect()
}

pub(super) fn python_import_specifiers(line: &str) -> Vec<String> {
    let line = line.split('#').next().unwrap_or("").trim();
    if line.is_empty() {
        return Vec::new();
    }
    if let Some(rest) = line.strip_prefix("import ") {
        return rest
            .split(',')
            .filter_map(|part| part.split_whitespace().next())
            .filter(|name| !name.is_empty())
            .map(|name| format!("py:{}", name.replace('.', "/")))
            .collect();
    }
    if let Some(rest) = line.strip_prefix("from ") {
        let Some((module, _imports)) = rest.split_once(" import ") else {
            return Vec::new();
        };
        let module = module.trim();
        if module.is_empty() {
            return Vec::new();
        }
        let relative_prefix_len = module.chars().take_while(|ch| *ch == '.').count();
        let module_path = module[relative_prefix_len..].replace('.', "/");
        if relative_prefix_len == 0 {
            return vec![format!("py:{module_path}")];
        }
        let prefix = ".".repeat(relative_prefix_len);
        return vec![format!("py:{prefix}{module_path}")];
    }
    Vec::new()
}

pub(super) fn quoted_import_specifier(line: &str) -> Option<String> {
    if let Some(require_start) = line.find("require(") {
        let argument = line[require_start + "require(".len()..].trim_start();
        let quote = argument.chars().next()?;
        if !matches!(quote, '"' | '\'') {
            return None;
        }
        let value = argument[quote.len_utf8()..].split(quote).next()?.trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    if !(line.starts_with("import ") || line.starts_with("export ")) {
        return None;
    }
    for quote in ['"', '\''] {
        let Some(start) = line.rfind(quote) else {
            continue;
        };
        let before = &line[..start];
        let Some(second) = before.rfind(quote) else {
            continue;
        };
        let value = before[second + 1..].trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

pub(super) fn resolve_import_specifier<'a>(
    from_path: &str,
    specifier: &str,
    files: &'a [RepoFileSignal],
) -> Option<&'a RepoFileSignal> {
    let base_dir = from_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    let normalized = if let Some(crate_path) = specifier.strip_prefix("crate:") {
        normalize_repo_path(&format!(
            "{}/{}",
            crate_source_root(from_path),
            crate_path.replace("::", "/")
        ))
    } else if let Some(python_path) = specifier.strip_prefix("py:") {
        normalize_python_import_path(from_path, python_path)
    } else if let Some(repo_path) = specifier.strip_prefix("repo:") {
        normalize_repo_path(repo_path)
    } else {
        normalize_repo_path(&format!("{base_dir}/{specifier}"))
    };
    let crate_parent = specifier.strip_prefix("crate:").and_then(|_| {
        normalized
            .rsplit_once('/')
            .map(|(parent, _)| parent.to_string())
    });
    let mut candidates = vec![
        normalized.clone(),
        format!("{normalized}.ts"),
        format!("{normalized}.tsx"),
        format!("{normalized}.js"),
        format!("{normalized}.jsx"),
        format!("{normalized}.mjs"),
        format!("{normalized}.py"),
        format!("{normalized}.sh"),
        format!("{normalized}.rs"),
        format!("{normalized}.css"),
        format!("{normalized}.html"),
        format!("{normalized}.swift"),
        format!("{normalized}/index.ts"),
        format!("{normalized}/index.tsx"),
        format!("{normalized}/index.js"),
        format!("{normalized}/__init__.py"),
        format!("{normalized}/mod.rs"),
    ];
    if let Some(crate_parent) = crate_parent {
        candidates.push(crate_parent.clone());
        candidates.push(format!("{crate_parent}.rs"));
        candidates.push(format!("{crate_parent}/mod.rs"));
    }
    candidates
        .iter()
        .find_map(|candidate| files.iter().find(|file| file.path == *candidate))
}

pub(super) fn normalize_python_import_path(from_path: &str, python_path: &str) -> String {
    let base_dir = from_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    if python_path.starts_with('.') {
        let dot_count = python_path.chars().take_while(|ch| *ch == '.').count();
        let module_path = &python_path[dot_count..];
        let mut relative_base = base_dir.to_string();
        for _ in 1..dot_count {
            relative_base.push_str("/..");
        }
        return normalize_repo_path(&format!("{relative_base}/{module_path}"));
    }
    let Some(package_root) = python_package_root(from_path) else {
        return normalize_repo_path(python_path);
    };
    normalize_repo_path(&format!("{package_root}/{python_path}"))
}

pub(super) fn python_package_root(from_path: &str) -> Option<String> {
    let parts = from_path.split('/').collect::<Vec<_>>();
    parts
        .iter()
        .rposition(|part| matches!(*part, "src" | "app" | "apps" | "lib" | "server" | "backend"))
        .map(|index| parts[..=index].join("/"))
}

pub(super) fn crate_source_root(from_path: &str) -> String {
    let parts = from_path.split('/').collect::<Vec<_>>();
    parts
        .iter()
        .rposition(|part| *part == "src")
        .map(|index| parts[..=index].join("/"))
        .unwrap_or_else(|| "src".to_string())
}

pub(super) fn normalize_repo_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop();
            continue;
        }
        parts.push(part);
    }
    parts.join("/")
}

pub(super) fn contains_call_reference(content: &str, symbol_name: &str) -> bool {
    let needle = format!("{symbol_name}(");
    content.contains(&needle)
        || content.contains(&format!("{symbol_name} ("))
        || content.contains(&format!(".{needle}"))
}

pub(super) fn contains_member_call_reference(content: &str, symbol_name: &str) -> bool {
    content.contains(&format!(".{symbol_name}(")) || content.contains(&format!(".{symbol_name} ("))
}

pub(super) fn namespace_member_call_names(content: &str, local: &str) -> BTreeSet<String> {
    let prefix = format!("{local}.");
    let mut names = BTreeSet::new();
    for (index, _) in content.match_indices(&prefix) {
        let suffix = &content[index + prefix.len()..];
        let member = suffix
            .chars()
            .take_while(|character| {
                character.is_ascii_alphanumeric() || *character == '_' || *character == '$'
            })
            .collect::<String>();
        if member.is_empty() {
            continue;
        }
        let remainder = &suffix[member.len()..];
        if remainder.trim_start().starts_with('(') {
            names.insert(member);
        }
    }
    names
}

pub(super) fn push_unbounded_graph_edge(
    edges: &mut Vec<RepoGraphEdge>,
    edge: RepoGraphEdge,
    limit: usize,
) {
    if edge.from == edge.to || edges.len() >= limit {
        return;
    }
    if edges.iter().any(|existing| {
        existing.from == edge.from && existing.to == edge.to && existing.kind == edge.kind
    }) {
        return;
    }
    edges.push(edge);
}

pub(super) fn build_repo_graph_edges(files: &[RepoFileSignal]) -> Vec<RepoGraphEdge> {
    let dependency_hubs = files
        .iter()
        .filter(|signal| is_dependency_hub(signal))
        .cloned()
        .collect::<Vec<_>>();
    let config_hubs = files
        .iter()
        .filter(|signal| matches!(signal.role, RepoFileRole::Config))
        .cloned()
        .collect::<Vec<_>>();
    let mut edges = Vec::new();

    for file in files {
        if matches!(file.role, RepoFileRole::Test) {
            if let Some(target) = find_test_target(file, files) {
                push_graph_edge(
                    &mut edges,
                    RepoGraphEdge {
                        from: file.path.clone(),
                        to: target.path.clone(),
                        kind: RepoGraphEdgeKind::TestToSource,
                        reason: "test filename matches source module".into(),
                    },
                );
            }
        }

        if is_likely_entrypoint(file) {
            if let Some(config) = find_nearest_config_hub(file, &config_hubs) {
                push_graph_edge(
                    &mut edges,
                    RepoGraphEdge {
                        from: file.path.clone(),
                        to: config.path.clone(),
                        kind: RepoGraphEdgeKind::EntrypointToConfig,
                        reason: "entrypoint shares closest config surface".into(),
                    },
                );
            }
        }

        if matches!(file.role, RepoFileRole::Source) {
            if let Some(dependency_hub) = find_nearest_dependency_hub(file, &dependency_hubs) {
                push_graph_edge(
                    &mut edges,
                    RepoGraphEdge {
                        from: file.path.clone(),
                        to: dependency_hub.path.clone(),
                        kind: RepoGraphEdgeKind::SourceToDependencyHub,
                        reason: "source file belongs to dependency hub scope".into(),
                    },
                );
            }
        }
    }

    edges
}

pub(super) fn push_graph_edge(edges: &mut Vec<RepoGraphEdge>, edge: RepoGraphEdge) {
    if edge.from == edge.to || edges.len() >= 24 {
        return;
    }
    if edges.iter().any(|existing| {
        existing.from == edge.from && existing.to == edge.to && existing.kind == edge.kind
    }) {
        return;
    }
    edges.push(edge);
}
