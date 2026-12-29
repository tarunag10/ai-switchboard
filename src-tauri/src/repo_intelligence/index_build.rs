use super::*;

pub(super) fn build_index_metadata_from_previous(
    repo_root: &Path,
    files: &[RepoFile],
    signals: &[RepoFileSignal],
    previous_metadata: Option<&RepoIndexMetadata>,
    previous_indexed_at: Option<String>,
) -> RepoIndexMetadata {
    let include_by_path = signals
        .iter()
        .map(|signal| (signal.path.as_str(), signal.include_by_default))
        .collect::<BTreeMap<_, _>>();
    let mut file_fingerprints = files
        .iter()
        .filter(|file| {
            include_by_path
                .get(file.relative_path.as_str())
                .copied()
                .unwrap_or(false)
        })
        .map(|file| RepoFileIndexEntry {
            path: file.relative_path.clone(),
            bytes: file.bytes,
            modified_unix_ms: file.modified_unix_ms,
            fingerprint: file.fingerprint.clone(),
        })
        .collect::<Vec<_>>();
    file_fingerprints.sort_by(|a, b| a.path.cmp(&b.path));
    let fingerprint_by_path = file_fingerprints
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect::<BTreeMap<_, _>>();
    let mut skipped_files = signals
        .iter()
        .filter(|signal| !signal.include_by_default)
        .map(|signal| RepoSkippedIndexEntry {
            path: if signal
                .reasons
                .iter()
                .any(|reason| reason == "secret-like path excluded default packs")
            {
                "<secret-like path>".to_string()
            } else {
                signal.path.clone()
            },
            role: signal.role.clone(),
            reasons: if signal.reasons.is_empty() {
                vec!["not included in default repo index".to_string()]
            } else {
                signal.reasons.clone()
            },
        })
        .collect::<Vec<_>>();
    skipped_files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut graph_inputs = signals
        .iter()
        .filter(|signal| {
            signal.include_by_default
                && matches!(
                    signal.role,
                    RepoFileRole::Source | RepoFileRole::Test | RepoFileRole::Config
                )
        })
        .map(|signal| {
            let fingerprint = fingerprint_by_path.get(signal.path.as_str());
            RepoGraphInputEntry {
                path: signal.path.clone(),
                role: signal.role.clone(),
                language: signal.language.clone(),
                bytes: fingerprint.map(|entry| entry.bytes).unwrap_or(0),
                fingerprint: fingerprint
                    .map(|entry| entry.fingerprint.clone())
                    .unwrap_or_default(),
            }
        })
        .collect::<Vec<_>>();
    graph_inputs.sort_by(|a, b| a.path.cmp(&b.path));

    let cache_key = build_cache_key(repo_root, &file_fingerprints, &graph_inputs);
    let schema_or_parser_mismatch = previous_metadata.is_some_and(|metadata| {
        metadata.schema_version != INDEX_METADATA_SCHEMA_VERSION
            || metadata.indexer_version != INDEXER_VERSION
            || metadata.parser_version != PARSER_VERSION
    });
    let cache_state = previous_metadata
        .map(|metadata| {
            if metadata.cache_key == cache_key
                && metadata.indexer_version == INDEXER_VERSION
                && metadata.parser_version == PARSER_VERSION
            {
                "unchanged"
            } else {
                "changed"
            }
        })
        .unwrap_or("new")
        .to_string();
    let previous_fingerprints = previous_metadata
        .map(|metadata| {
            metadata
                .file_fingerprints
                .iter()
                .map(|entry| (entry.path.as_str(), entry.fingerprint.as_str()))
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let current_paths = file_fingerprints
        .iter()
        .map(|entry| entry.path.as_str())
        .collect::<BTreeSet<_>>();
    let reused_file_count = file_fingerprints
        .iter()
        .filter(|entry| {
            previous_fingerprints
                .get(entry.path.as_str())
                .is_some_and(|fingerprint| *fingerprint == entry.fingerprint)
        })
        .count() as u64;
    let changed_file_count = file_fingerprints.len() as u64 - reused_file_count;
    let removed_file_count = previous_fingerprints
        .keys()
        .filter(|path| !current_paths.contains(*path))
        .count() as u64;
    let (index_mode, rebuild_reason) = if schema_or_parser_mismatch {
        (
            "full_rebuild".to_string(),
            Some("schema_or_parser_version_mismatch".to_string()),
        )
    } else if previous_metadata.is_some() {
        ("incremental_reuse".to_string(), None)
    } else {
        (
            "full_rebuild".to_string(),
            Some("no_prior_metadata".to_string()),
        )
    };

    RepoIndexMetadata {
        schema_version: INDEX_METADATA_SCHEMA_VERSION,
        indexer_version: INDEXER_VERSION.to_string(),
        parser_version: PARSER_VERSION.to_string(),
        cache_key,
        cache_state,
        index_mode,
        reused_file_count,
        changed_file_count,
        removed_file_count,
        rebuild_reason,
        generated_at: Utc::now().to_rfc3339(),
        previous_indexed_at,
        file_count: files.len() as u64,
        indexed_file_count: signals
            .iter()
            .filter(|signal| signal.include_by_default)
            .count() as u64,
        skipped_file_count: signals
            .iter()
            .filter(|signal| !signal.include_by_default)
            .count() as u64,
        file_fingerprints,
        skipped_files,
        graph_inputs,
    }
}

pub(super) fn build_cache_key(
    repo_root: &Path,
    file_fingerprints: &[RepoFileIndexEntry],
    graph_inputs: &[RepoGraphInputEntry],
) -> String {
    let mut hasher = DefaultHasher::new();
    INDEX_METADATA_SCHEMA_VERSION.hash(&mut hasher);
    INDEXER_VERSION.hash(&mut hasher);
    PARSER_VERSION.hash(&mut hasher);
    repo_root.to_string_lossy().hash(&mut hasher);
    for entry in file_fingerprints {
        entry.path.hash(&mut hasher);
        entry.bytes.hash(&mut hasher);
        entry.modified_unix_ms.hash(&mut hasher);
        entry.fingerprint.hash(&mut hasher);
    }
    for entry in graph_inputs {
        entry.path.hash(&mut hasher);
        entry.role.hash(&mut hasher);
        entry.language.hash(&mut hasher);
        entry.bytes.hash(&mut hasher);
        entry.fingerprint.hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

pub(super) fn classify_file(path: &str, bytes: u64) -> RepoFileSignal {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = path.to_lowercase();
    let extension = Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .map(|extension| format!(".{}", extension.to_lowercase()))
        .unwrap_or_default();
    let mut reasons = Vec::new();
    let role = if is_secret_like_path(path, name, &extension) {
        reasons.push("secret-like path excluded from default packs".to_string());
        RepoFileRole::Generated
    } else if bytes > MAX_INDEXED_FILE_BYTES {
        reasons.push("large file skipped from default packs".to_string());
        RepoFileRole::Generated
    } else if is_ignored_path(path) {
        reasons.push("generated or dependency output".to_string());
        RepoFileRole::Generated
    } else if lockfile_name(name) {
        reasons.push("package lockfile".to_string());
        RepoFileRole::Lockfile
    } else if lower.contains(".test.") || lower.contains(".spec.") || lower.contains("/tests/") {
        reasons.push("test path".to_string());
        RepoFileRole::Test
    } else if lower.ends_with(".md") || lower.starts_with("docs/") || lower.contains("/docs/") {
        reasons.push("documentation".to_string());
        RepoFileRole::Docs
    } else if name.starts_with('.')
        || matches!(extension.as_str(), ".toml" | ".json" | ".yml" | ".yaml")
    {
        reasons.push("configuration".to_string());
        RepoFileRole::Config
    } else if matches!(
        extension.as_str(),
        ".png" | ".jpg" | ".jpeg" | ".gif" | ".svg" | ".ico" | ".webp"
    ) {
        reasons.push("static asset".to_string());
        RepoFileRole::Asset
    } else if language_for_extension(&extension) != "Unknown" {
        reasons.push("source file".to_string());
        RepoFileRole::Source
    } else {
        RepoFileRole::Unknown
    };
    let include_by_default = matches!(
        role,
        RepoFileRole::Source | RepoFileRole::Test | RepoFileRole::Config | RepoFileRole::Docs
    );

    RepoFileSignal {
        path: path.to_string(),
        role,
        language: language_for_extension(&extension).to_string(),
        estimated_tokens: estimate_tokens(bytes),
        include_by_default,
        reasons,
    }
}

pub(super) fn is_ignored_path(path: &str) -> bool {
    path.replace('\\', "/").split('/').any(|segment| {
        let normalized = segment.to_ascii_lowercase();
        IGNORED_DIRS.iter().any(|ignored| *ignored == normalized)
    })
}

pub(super) fn build_repo_graph_summary(
    repo_root: &Path,
    files: &[RepoFileSignal],
) -> RepoGraphSummary {
    let included = files
        .iter()
        .filter(|signal| signal.include_by_default)
        .cloned()
        .collect::<Vec<_>>();
    let source_and_config = included
        .iter()
        .filter(|signal| matches!(signal.role, RepoFileRole::Source | RepoFileRole::Config))
        .cloned()
        .collect::<Vec<_>>();
    let mut import_edges = build_repo_graph_edges(&included);
    import_edges.extend(build_import_reference_edges(repo_root, &included));
    import_edges.extend(build_package_dependency_edges(repo_root, &included));
    import_edges.extend(build_package_script_edges(repo_root, &included));
    let symbols = build_repo_symbols(repo_root, &included);
    let mut symbol_edges = build_symbol_edges(&included, &symbols);
    symbol_edges.extend(build_call_reference_edges(repo_root, &included, &symbols));
    // Name-only call matching remains useful as a bounded fallback, but
    // imported aliases need language-aware binding resolution to avoid both
    // missed edges (`import { run as execute }`) and same-name false positives.
    symbol_edges.extend(build_semantic_call_reference_edges(
        repo_root, &included, &symbols,
    ));

    RepoGraphSummary {
        top_directories: summarize_graph_nodes(&included, top_directory, 6),
        top_languages: summarize_graph_nodes(
            &included
                .iter()
                .filter(|signal| signal.language != "Unknown")
                .cloned()
                .collect::<Vec<_>>(),
            |signal| signal.language.clone(),
            6,
        ),
        entrypoints: source_and_config
            .iter()
            .filter(|signal| is_likely_entrypoint(signal))
            .take(12)
            .cloned()
            .collect(),
        likely_tests: included
            .iter()
            .filter(|signal| matches!(signal.role, RepoFileRole::Test))
            .take(12)
            .cloned()
            .collect(),
        config_hubs: included
            .iter()
            .filter(|signal| matches!(signal.role, RepoFileRole::Config))
            .take(12)
            .cloned()
            .collect(),
        dependency_hubs: files
            .iter()
            .filter(|signal| is_dependency_hub(signal))
            .take(12)
            .cloned()
            .collect(),
        reverse_dependency_hubs: build_reverse_dependency_hubs(&included, &import_edges),
        symbols,
        symbol_edges,
        import_edges,
    }
}

pub(super) fn build_repo_symbols(repo_root: &Path, files: &[RepoFileSignal]) -> Vec<RepoSymbol> {
    let mut symbols = Vec::new();
    for file in files.iter().filter(|file| {
        let symbol_language = matches!(
            file.language.as_str(),
            "TypeScript" | "JavaScript" | "React" | "Rust" | "Python" | "Swift" | "CSS" | "HTML"
        );
        let markdown_docs = matches!(file.role, RepoFileRole::Docs) && file.language == "Markdown";
        (matches!(file.role, RepoFileRole::Source | RepoFileRole::Test) || markdown_docs)
            && (symbol_language || markdown_docs)
    }) {
        if symbols.len() >= 200 {
            break;
        }
        let Ok(content) = std::fs::read_to_string(repo_root.join(&file.path)) else {
            continue;
        };
        symbols.extend(extract_file_symbols(file, &content, 200 - symbols.len()));
    }
    symbols
}

pub(super) fn extract_file_symbols(
    file: &RepoFileSignal,
    content: &str,
    remaining: usize,
) -> Vec<RepoSymbol> {
    if file.language == "Markdown" {
        return extract_markdown_heading_symbols(file, content, remaining);
    }
    if let Some(symbols) = extract_file_symbols_with_tree_sitter(file, content, remaining) {
        return symbols;
    }

    let mut symbols = Vec::new();
    let mut parents: Vec<(usize, String)> = Vec::new();
    for (index, line) in content.lines().enumerate() {
        if symbols.len() >= remaining {
            break;
        }
        let indent = line.chars().take_while(|ch| ch.is_whitespace()).count();
        while parents
            .last()
            .is_some_and(|(parent_indent, _)| indent <= *parent_indent)
        {
            parents.pop();
        }
        let trimmed = line.trim_start();
        let Some((kind, name)) = extract_symbol_from_line(&file.language, trimmed) else {
            continue;
        };
        let parent = parents.last().map(|(_, parent)| parent.clone());
        if matches!(
            kind,
            RepoSymbolKind::Class
                | RepoSymbolKind::Struct
                | RepoSymbolKind::Enum
                | RepoSymbolKind::Trait
        ) {
            parents.push((indent, name.clone()));
        }
        symbols.push(RepoSymbol {
            name,
            kind,
            file: file.path.clone(),
            line: (index + 1) as u64,
            parent,
        });
    }
    symbols
}
