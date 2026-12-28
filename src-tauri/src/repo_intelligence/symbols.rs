use super::*;

pub(super) fn extract_markdown_heading_symbols(
    file: &RepoFileSignal,
    content: &str,
    remaining: usize,
) -> Vec<RepoSymbol> {
    let mut symbols = Vec::new();
    let mut parents: Vec<(usize, String)> = Vec::new();
    for (index, line) in content.lines().enumerate() {
        if symbols.len() >= remaining {
            break;
        }
        let trimmed = line.trim_end();
        let level = trimmed.chars().take_while(|ch| *ch == '#').count();
        if !(1..=6).contains(&level) || !trimmed[level..].starts_with(' ') {
            continue;
        }
        let name = trimmed[level..].trim().trim_end_matches('#').trim();
        if name.is_empty() {
            continue;
        }
        while parents
            .last()
            .map(|(parent_level, _)| *parent_level >= level)
            .unwrap_or(false)
        {
            parents.pop();
        }
        let parent = parents.last().map(|(_, parent)| parent.clone());
        symbols.push(RepoSymbol {
            name: name.to_string(),
            kind: RepoSymbolKind::Heading,
            file: file.path.clone(),
            line: (index + 1) as u64,
            parent,
        });
        parents.push((level, name.to_string()));
    }
    symbols
}

pub(super) fn extract_file_symbols_with_tree_sitter(
    file: &RepoFileSignal,
    content: &str,
    remaining: usize,
) -> Option<Vec<RepoSymbol>> {
    let mut parser = tree_sitter::Parser::new();
    let language = tree_sitter_language_for_file(file)?;
    parser.set_language(&language).ok()?;
    let tree = parser.parse(content, None)?;
    let mut symbols = Vec::new();
    collect_ast_symbols(
        file,
        content.as_bytes(),
        tree.root_node(),
        None,
        remaining,
        &mut symbols,
    );
    Some(symbols)
}

pub(super) fn tree_sitter_language_for_file(
    file: &RepoFileSignal,
) -> Option<tree_sitter::Language> {
    tree_sitter_language_for_language_name(&file.language)
}

pub(super) fn collect_ast_symbols(
    file: &RepoFileSignal,
    source: &[u8],
    node: tree_sitter::Node<'_>,
    parent: Option<String>,
    remaining: usize,
    symbols: &mut Vec<RepoSymbol>,
) {
    if symbols.len() >= remaining {
        return;
    }

    let symbol = symbol_from_ast_node(file, source, node, parent.clone());
    let child_parent = symbol
        .as_ref()
        .filter(|symbol| {
            matches!(
                symbol.kind,
                RepoSymbolKind::Class
                    | RepoSymbolKind::Struct
                    | RepoSymbolKind::Enum
                    | RepoSymbolKind::Trait
            )
        })
        .map(|symbol| symbol.name.clone())
        .or(parent);
    if let Some(symbol) = symbol {
        symbols.push(symbol);
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_ast_symbols(
            file,
            source,
            child,
            child_parent.clone(),
            remaining,
            symbols,
        );
        if symbols.len() >= remaining {
            break;
        }
    }
}

pub(super) fn symbol_from_ast_node(
    file: &RepoFileSignal,
    source: &[u8],
    node: tree_sitter::Node<'_>,
    parent: Option<String>,
) -> Option<RepoSymbol> {
    let kind = match (file.language.as_str(), node.kind()) {
        ("TypeScript" | "JavaScript" | "React", "function_declaration")
        | ("TypeScript" | "JavaScript" | "React", "method_definition")
        | ("TypeScript" | "JavaScript" | "React", "function_signature") => RepoSymbolKind::Function,
        ("TypeScript" | "JavaScript" | "React", "class_declaration") => RepoSymbolKind::Class,
        ("TypeScript" | "React", "interface_declaration")
        | ("TypeScript" | "React", "type_alias_declaration") => RepoSymbolKind::Trait,
        ("TypeScript" | "JavaScript" | "React", "variable_declarator") => {
            if node.child_by_field_name("value").is_some_and(|value| {
                matches!(
                    value.kind(),
                    "arrow_function" | "function" | "function_expression"
                )
            }) {
                RepoSymbolKind::Function
            } else {
                RepoSymbolKind::Const
            }
        }
        ("Rust", "function_item") => RepoSymbolKind::Function,
        ("Rust", "struct_item") => RepoSymbolKind::Struct,
        ("Rust", "enum_item") => RepoSymbolKind::Enum,
        ("Rust", "trait_item") => RepoSymbolKind::Trait,
        ("Rust", "const_item") => RepoSymbolKind::Const,
        ("Python", "function_definition") => RepoSymbolKind::Function,
        ("Python", "class_definition") => RepoSymbolKind::Class,
        _ => return None,
    };
    let name_node = node.child_by_field_name("name")?;
    let name = name_node.utf8_text(source).ok()?.to_string();
    if name.is_empty() {
        return None;
    }
    Some(RepoSymbol {
        name,
        kind,
        file: file.path.clone(),
        line: (node.start_position().row + 1) as u64,
        parent,
    })
}

pub(super) fn extract_symbol_from_line(
    language: &str,
    line: &str,
) -> Option<(RepoSymbolKind, String)> {
    let line = line
        .trim_start_matches("public ")
        .trim_start_matches("private ")
        .trim_start_matches("internal ")
        .trim_start_matches("open ")
        .trim_start_matches("fileprivate ")
        .trim_start_matches("final ")
        .trim_start_matches("static ")
        .trim_start_matches("mutating ")
        .trim_start_matches("pub ")
        .trim_start_matches("async ")
        .trim_start_matches("export ")
        .trim_start_matches("default ");
    if matches!(language, "TypeScript" | "JavaScript" | "React") {
        if let Some(name) = symbol_name_after(line, "function ") {
            return Some((RepoSymbolKind::Function, name));
        }
        if let Some(name) = exported_assignment_symbol_name(line) {
            return Some((RepoSymbolKind::Function, name));
        }
        if let Some(name) = symbol_name_after(line, "class ") {
            return Some((RepoSymbolKind::Class, name));
        }
        if let Some(name) = symbol_name_after(line, "interface ") {
            return Some((RepoSymbolKind::Trait, name));
        }
        if let Some(name) = symbol_name_after(line, "type ") {
            return Some((RepoSymbolKind::Trait, name));
        }
        if let Some(name) = symbol_name_after(line, "const ") {
            return Some((RepoSymbolKind::Const, name));
        }
    }
    if language == "Rust" {
        if let Some(name) = symbol_name_after(line, "fn ") {
            return Some((RepoSymbolKind::Function, name));
        }
        if let Some(name) = symbol_name_after(line, "struct ") {
            return Some((RepoSymbolKind::Struct, name));
        }
        if let Some(name) = symbol_name_after(line, "enum ") {
            return Some((RepoSymbolKind::Enum, name));
        }
        if let Some(name) = symbol_name_after(line, "trait ") {
            return Some((RepoSymbolKind::Trait, name));
        }
        if let Some(name) = symbol_name_after(line, "const ") {
            return Some((RepoSymbolKind::Const, name));
        }
    }
    if language == "Python" {
        if let Some(name) = symbol_name_after(line, "async def ") {
            return Some((RepoSymbolKind::Function, name));
        }
        if let Some(name) = symbol_name_after(line, "def ") {
            return Some((RepoSymbolKind::Function, name));
        }
        if let Some(name) = symbol_name_after(line, "class ") {
            return Some((RepoSymbolKind::Class, name));
        }
    }
    if language == "Swift" {
        if let Some(name) = symbol_name_after(line, "func ") {
            return Some((RepoSymbolKind::Function, name));
        }
        if let Some(name) = symbol_name_after(line, "class ") {
            return Some((RepoSymbolKind::Class, name));
        }
        if let Some(name) = symbol_name_after(line, "struct ") {
            return Some((RepoSymbolKind::Struct, name));
        }
        if let Some(name) = symbol_name_after(line, "enum ") {
            return Some((RepoSymbolKind::Enum, name));
        }
        if let Some(name) = symbol_name_after(line, "protocol ") {
            return Some((RepoSymbolKind::Trait, name));
        }
        if let Some(name) = symbol_name_after(line, "let ") {
            return Some((RepoSymbolKind::Const, name));
        }
        if let Some(name) = symbol_name_after(line, "var ") {
            return Some((RepoSymbolKind::Const, name));
        }
    }
    if language == "CSS" {
        if let Some(name) = css_symbol_name(line) {
            return Some((RepoSymbolKind::Const, name));
        }
    }
    if language == "HTML" {
        if let Some(name) = html_symbol_name(line) {
            return Some((RepoSymbolKind::Const, name));
        }
    }
    None
}

pub(super) fn symbol_name_after(line: &str, prefix: &str) -> Option<String> {
    let rest = line.strip_prefix(prefix)?;
    let name = rest
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '$')
        .collect::<String>();
    (!name.is_empty()).then_some(name)
}

pub(super) fn css_symbol_name(line: &str) -> Option<String> {
    let mut chars = line.chars();
    let first = chars.next()?;
    if !matches!(first, '.' | '#') {
        return None;
    }
    let name = std::iter::once(first)
        .chain(chars.take_while(|ch| ch.is_ascii_alphanumeric() || matches!(*ch, '_' | '-')))
        .collect::<String>();
    (name.len() > 1).then_some(name)
}

pub(super) fn html_symbol_name(line: &str) -> Option<String> {
    let tag_body = line.strip_prefix('<')?.split('>').next()?;
    let lower = tag_body.to_ascii_lowercase();
    if let Some(id_start) = lower.find("id=\"").or_else(|| lower.find("id='")) {
        let quote = lower.as_bytes().get(id_start + 3).copied()? as char;
        let value = &tag_body[id_start + 4..];
        let id = value
            .chars()
            .take_while(|ch| *ch != quote)
            .collect::<String>();
        if !id.is_empty()
            && id
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        {
            return Some(id);
        }
    }
    let tag = tag_body
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
        .collect::<String>();
    (!tag.is_empty()).then_some(tag)
}

pub(super) fn exported_assignment_symbol_name(line: &str) -> Option<String> {
    let line = line
        .trim_start_matches("export ")
        .trim_start_matches("const ")
        .trim_start_matches("let ")
        .trim_start_matches("var ");
    let (name, rest) = line.split_once('=')?;
    let name = name.trim();
    let rhs = rest.trim_start();
    let is_function_like = rhs.starts_with("async ")
        || rhs.starts_with('(')
        || rhs.starts_with('<')
        || rhs.contains("=>");
    if !is_function_like {
        return None;
    }
    let name = name
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '$')
        .collect::<String>();
    (!name.is_empty()).then_some(name)
}

pub(super) fn build_symbol_edges(
    files: &[RepoFileSignal],
    symbols: &[RepoSymbol],
) -> Vec<RepoGraphEdge> {
    let mut edges = Vec::new();
    for symbol in symbols.iter().take(80) {
        for file in files.iter().filter(|file| file.path != symbol.file) {
            if edges.len() >= 80 {
                return edges;
            }
            if file
                .path
                .to_ascii_lowercase()
                .contains(&symbol.name.to_ascii_lowercase())
            {
                push_graph_edge(
                    &mut edges,
                    RepoGraphEdge {
                        from: file.path.clone(),
                        to: format!("{}#{}", symbol.file, symbol.name),
                        kind: RepoGraphEdgeKind::SymbolReference,
                        reason: "file path references indexed symbol name".into(),
                    },
                );
            }
        }
    }
    edges
}

pub(super) fn build_import_reference_edges(
    repo_root: &Path,
    files: &[RepoFileSignal],
) -> Vec<RepoGraphEdge> {
    let mut edges = Vec::new();
    for file in files.iter().filter(|file| {
        matches!(file.role, RepoFileRole::Source | RepoFileRole::Test)
            && matches!(
                file.language.as_str(),
                "TypeScript"
                    | "JavaScript"
                    | "React"
                    | "Rust"
                    | "Python"
                    | "Shell"
                    | "CSS"
                    | "HTML"
            )
    }) {
        let Ok(content) = std::fs::read_to_string(repo_root.join(&file.path)) else {
            continue;
        };
        for specifier in extract_import_specifiers(&content, &file.language) {
            if !specifier.starts_with('.')
                && !specifier.starts_with("crate:")
                && !specifier.starts_with("py:")
                && !specifier.starts_with("repo:")
            {
                continue;
            }
            let Some(target) = resolve_import_specifier(&file.path, &specifier, files) else {
                continue;
            };
            let display_specifier = specifier
                .strip_prefix("repo:")
                .unwrap_or(&specifier)
                .to_string();
            push_unbounded_graph_edge(
                &mut edges,
                RepoGraphEdge {
                    from: file.path.clone(),
                    to: target.path.clone(),
                    kind: RepoGraphEdgeKind::ImportReference,
                    reason: if file.language == "Shell" {
                        format!("script invokes {display_specifier}")
                    } else {
                        format!("source imports {display_specifier}")
                    },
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
