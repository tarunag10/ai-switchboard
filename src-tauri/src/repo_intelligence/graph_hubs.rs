use super::*;

pub(super) fn build_reverse_dependency_hubs(
    files: &[RepoFileSignal],
    edges: &[RepoGraphEdge],
) -> Vec<RepoGraphNode> {
    let mut inbound: BTreeMap<String, RepoGraphNode> = BTreeMap::new();
    for edge in edges {
        let target = files.iter().find(|file| file.path == edge.to);
        let node = inbound
            .entry(edge.to.clone())
            .or_insert_with(|| RepoGraphNode {
                label: edge.to.clone(),
                count: 0,
                estimated_tokens: target.map(|file| file.estimated_tokens).unwrap_or(0),
                examples: Vec::new(),
            });
        node.count += 1;
        if node.examples.len() < 4 {
            node.examples.push(edge.from.clone());
        }
    }

    let mut nodes = inbound.into_values().collect::<Vec<_>>();
    nodes.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.estimated_tokens.cmp(&a.estimated_tokens))
            .then_with(|| a.label.cmp(&b.label))
    });
    nodes.truncate(12);
    nodes
}

pub(super) fn find_test_target(
    file: &RepoFileSignal,
    files: &[RepoFileSignal],
) -> Option<RepoFileSignal> {
    test_target_candidates(&file.path)
        .into_iter()
        .find_map(|candidate| files.iter().find(|file| file.path == candidate).cloned())
}

pub(super) fn test_target_candidates(path: &str) -> Vec<String> {
    let extension = extension_for_path(path);
    let base = extension
        .strip_prefix('.')
        .and_then(|_| path.strip_suffix(&extension))
        .unwrap_or(path);
    let Some(base) = base
        .strip_suffix(".test")
        .or_else(|| base.strip_suffix(".spec"))
    else {
        return Vec::new();
    };
    let mut extensions = vec![
        extension,
        ".tsx".into(),
        ".ts".into(),
        ".jsx".into(),
        ".js".into(),
        ".rs".into(),
    ];
    extensions.sort();
    extensions.dedup();
    extensions
        .into_iter()
        .filter(|extension| !extension.is_empty())
        .map(|extension| format!("{base}{extension}"))
        .collect()
}

pub(super) fn find_nearest_config_hub(
    file: &RepoFileSignal,
    config_hubs: &[RepoFileSignal],
) -> Option<RepoFileSignal> {
    nearest_scoped_file(file, config_hubs).or_else(|| {
        config_hubs
            .iter()
            .find(|candidate| !candidate.path.contains('/'))
            .cloned()
    })
}

pub(super) fn find_nearest_dependency_hub(
    file: &RepoFileSignal,
    dependency_hubs: &[RepoFileSignal],
) -> Option<RepoFileSignal> {
    nearest_scoped_file(file, dependency_hubs).or_else(|| {
        dependency_hubs
            .iter()
            .find(|candidate| !candidate.path.contains('/'))
            .cloned()
    })
}

pub(super) fn nearest_scoped_file(
    file: &RepoFileSignal,
    candidates: &[RepoFileSignal],
) -> Option<RepoFileSignal> {
    candidates
        .iter()
        .filter(|candidate| candidate.path != file.path)
        .filter_map(|candidate| {
            let score = shared_path_prefix_score(&file.path, &candidate.path);
            (score > 0).then_some((candidate, score))
        })
        .min_by(|(left, left_score), (right, right_score)| {
            right_score
                .cmp(left_score)
                .then_with(|| {
                    left.path
                        .split('/')
                        .count()
                        .cmp(&right.path.split('/').count())
                })
                .then_with(|| left.path.cmp(&right.path))
        })
        .map(|(candidate, _)| candidate.clone())
}

pub(super) fn shared_path_prefix_score(left: &str, right: &str) -> usize {
    if !right.contains('/') && left.contains('/') {
        return 1;
    }
    left.split('/')
        .zip(right.split('/'))
        .take_while(|(left, right)| left == right)
        .count()
}

pub(super) fn extension_for_path(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(OsStr::to_str)
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default()
}

pub(super) fn summarize_graph_nodes<F>(
    files: &[RepoFileSignal],
    label_for_file: F,
    limit: usize,
) -> Vec<RepoGraphNode>
where
    F: Fn(&RepoFileSignal) -> String,
{
    let mut nodes: BTreeMap<String, RepoGraphNode> = BTreeMap::new();

    for file in files {
        let label = label_for_file(file);
        let node = nodes.entry(label.clone()).or_insert_with(|| RepoGraphNode {
            label,
            count: 0,
            estimated_tokens: 0,
            examples: Vec::new(),
        });
        node.count += 1;
        node.estimated_tokens += file.estimated_tokens;
        if node.examples.len() < 4 {
            node.examples.push(file.path.clone());
        }
    }

    let mut nodes = nodes.into_values().collect::<Vec<_>>();
    nodes.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.estimated_tokens.cmp(&a.estimated_tokens))
            .then_with(|| a.label.cmp(&b.label))
    });
    nodes.truncate(limit);
    nodes
}

pub(super) fn top_directory(file: &RepoFileSignal) -> String {
    file.path
        .split_once('/')
        .map(|(first, _)| first.to_string())
        .unwrap_or_else(|| ".".to_string())
}

pub(super) fn is_likely_entrypoint(file: &RepoFileSignal) -> bool {
    if !matches!(file.role, RepoFileRole::Source) {
        return false;
    }
    let normalized = file.path.to_lowercase();
    let name = normalized.rsplit('/').next().unwrap_or(&normalized);
    matches!(
        name,
        "main.ts"
            | "main.tsx"
            | "main.js"
            | "index.ts"
            | "index.tsx"
            | "index.js"
            | "app.tsx"
            | "app.ts"
            | "lib.rs"
            | "main.rs"
    ) || normalized.ends_with("/src-tauri/src/lib.rs")
}

pub(super) fn estimate_tokens(bytes: u64) -> u64 {
    std::cmp::max(1, bytes.saturating_add(3) / 4)
}

pub(super) fn lockfile_name(name: &str) -> bool {
    matches!(
        name,
        "Cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "bun.lockb"
    )
}

pub(super) fn is_dependency_hub(file: &RepoFileSignal) -> bool {
    let name = file
        .path
        .rsplit('/')
        .next()
        .unwrap_or(file.path.as_str())
        .to_lowercase();
    matches!(file.role, RepoFileRole::Lockfile)
        || matches!(
            name.as_str(),
            "package.json"
                | "pyproject.toml"
                | "requirements.txt"
                | "cargo.toml"
                | "go.mod"
                | "gemfile"
                | "podfile"
        )
}

pub(super) fn is_secret_like_path(path: &str, name: &str, extension: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let lower_path = normalized.to_lowercase();
    let lower_name = name.to_lowercase();

    SECRET_FILE_NAMES
        .iter()
        .any(|secret_name| lower_name == *secret_name)
        || SECRET_EXTENSIONS
            .iter()
            .any(|secret_extension| extension == *secret_extension)
        || lower_path == ".cargo/credentials"
        || lower_path == ".cargo/credentials.toml"
        || lower_path.ends_with("/.cargo/credentials")
        || lower_path.ends_with("/.cargo/credentials.toml")
        || lower_path == ".config/gh/hosts.yml"
        || lower_path.contains("/.config/gh/")
        || lower_name.starts_with("authkey_") && extension == ".p8"
        || lower_path.split('/').any(|segment| {
            SECRET_PATH_SEGMENTS
                .iter()
                .any(|secret_segment| segment == *secret_segment)
        })
}

pub(super) fn language_for_extension(extension: &str) -> &'static str {
    match extension {
        ".css" => "CSS",
        ".html" => "HTML",
        ".js" | ".mjs" => "JavaScript",
        ".json" => "JSON",
        ".jsx" | ".tsx" => "React",
        ".md" => "Markdown",
        ".py" => "Python",
        ".rs" => "Rust",
        ".sh" => "Shell",
        ".swift" => "Swift",
        ".toml" => "TOML",
        ".ts" => "TypeScript",
        ".yml" | ".yaml" => "YAML",
        _ => "Unknown",
    }
}

pub(super) fn role_key(role: &RepoFileRole) -> &'static str {
    match role {
        RepoFileRole::Source => "source",
        RepoFileRole::Test => "test",
        RepoFileRole::Config => "config",
        RepoFileRole::Docs => "docs",
        RepoFileRole::Asset => "asset",
        RepoFileRole::Lockfile => "lockfile",
        RepoFileRole::Generated => "generated",
        RepoFileRole::Unknown => "unknown",
    }
}
