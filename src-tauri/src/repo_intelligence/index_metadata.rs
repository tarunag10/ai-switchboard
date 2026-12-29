use super::*;

pub fn build_manifest_response(
    summary: &RepoIntelligenceSummary,
) -> RepoIntelligenceManifestResponse {
    let repo_root = summary.repo_root.clone();

    RepoIntelligenceManifestResponse {
        schema_version: 1,
        kind: "mac_ai_switchboard.repo_intelligence_manifest".to_string(),
        repo_root: repo_root.clone(),
        indexed_at: summary.indexed_at.clone(),
        totals: RepoManifestTotals {
            total_files: summary.total_files,
            indexed_files: summary.indexed_files,
            skipped_files: summary.skipped_files,
            estimated_full_scan_tokens: summary.estimated_full_scan_tokens,
            indexer_version: summary
                .indexer_version
                .clone()
                .unwrap_or_else(|| "unknown".to_string()),
        },
        graph_brief: build_graph_brief(summary),
        packs: summary
            .packs
            .iter()
            .map(|pack| RepoManifestPackSummary {
                id: pack.id.clone(),
                title: pack.title.clone(),
                purpose: pack.purpose.clone(),
                file_count: pack.files.len(),
                estimated_tokens: pack.estimated_tokens,
                savings_vs_full_scan_pct: pack.savings_vs_full_scan_pct,
            })
            .collect(),
        queries: vec![
            RepoManifestQuery {
                id: "repo_manifest".to_string(),
                description: "Read the latest saved Repo Intelligence manifest.".to_string(),
                command: "get_repo_manifest".to_string(),
            },
            RepoManifestQuery {
                id: "context_pack".to_string(),
                description: "Read one bounded context pack from the latest saved index."
                    .to_string(),
                command: "get_repo_pack".to_string(),
            },
            RepoManifestQuery {
                id: "agent_handoff".to_string(),
                description: "Read a bounded agent-specific handoff from the latest saved index."
                    .to_string(),
                command: "get_agent_handoff".to_string(),
            },
            RepoManifestQuery {
                id: "index_freshness".to_string(),
                description: "Read index freshness and parser metadata without rescanning."
                    .to_string(),
                command: "get_index_freshness".to_string(),
            },
            RepoManifestQuery {
                id: "clear_repo_index".to_string(),
                description: "Clear the saved Repo Intelligence index metadata.".to_string(),
                command: "clear_repo_index".to_string(),
            },
            RepoManifestQuery {
                id: "symbol_search".to_string(),
                description: "Search symbols in the latest saved index without rescanning."
                    .to_string(),
                command: "search_repo_intelligence_symbols".to_string(),
            },
            RepoManifestQuery {
                id: "dependents".to_string(),
                description: "Find import and symbol edges related to a target path or symbol."
                    .to_string(),
                command: "get_repo_intelligence_dependents".to_string(),
            },
        ],
        safety: RepoContextPackSafety {
            read_only: true,
            excludes_secret_like_paths: true,
            modifies_repository: false,
        },
    }
}

pub fn latest_summary_path() -> PathBuf {
    config_file(&app_data_dir(), "repo-intelligence-latest.json")
}

pub(super) fn index_metadata_cache_path() -> PathBuf {
    config_file(&app_data_dir(), "repo-intelligence-index-metadata.json")
}

/// This cache contains only paths, sizes, modification times, fingerprints,
/// parser/index versions, and index counters. It intentionally stores no file
/// bodies or excerpts, so it is safe to retain outside the repository.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IndexMetadataCache {
    #[serde(default)]
    pub(crate) entries: Vec<StoredIndexMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredIndexMetadata {
    pub(crate) repo_root: String,
    pub(crate) indexed_at: String,
    pub(crate) metadata: RepoIndexMetadata,
}

impl IndexMetadataCache {
    pub(crate) fn entry_for(&self, repo_root: &Path) -> Option<&StoredIndexMetadata> {
        let root = repo_root.to_string_lossy();
        self.entries.iter().find(|entry| entry.repo_root == root)
    }

    pub(crate) fn upsert(&mut self, entry: StoredIndexMetadata) {
        self.entries
            .retain(|existing| existing.repo_root != entry.repo_root);
        self.entries.push(entry);
        // Bound local metadata growth without removing the current repo.
        self.entries.sort_by(|a, b| b.indexed_at.cmp(&a.indexed_at));
        self.entries.truncate(50);
    }
}

pub(super) fn load_index_metadata_cache() -> Result<IndexMetadataCache> {
    let path = index_metadata_cache_path();
    if !path.exists() {
        return Ok(IndexMetadataCache::default());
    }
    let raw = std::fs::read(&path)
        .with_context(|| format!("reading repo index metadata cache {}", path.display()))?;
    serde_json::from_slice(&raw)
        .with_context(|| format!("parsing repo index metadata cache {}", path.display()))
}

pub(super) fn save_index_metadata_cache(cache: &IndexMetadataCache) -> Result<()> {
    let path = index_metadata_cache_path();
    let parent = path
        .parent()
        .context("repo index metadata cache has no parent")?;
    std::fs::create_dir_all(parent).with_context(|| {
        format!(
            "creating repo index metadata directory {}",
            parent.display()
        )
    })?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(cache)?)
        .with_context(|| format!("writing repo index metadata cache {}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .with_context(|| format!("saving repo index metadata cache {}", path.display()))
}

pub(super) fn normalize_repo_root(path: &Path) -> Result<PathBuf> {
    let expanded = expand_home(path);
    let canonical = expanded
        .canonicalize()
        .with_context(|| format!("repo path not found: {}", expanded.display()))?;
    if !canonical.is_dir() {
        return Err(anyhow!(
            "repo path must be a directory: {}",
            canonical.display()
        ));
    }
    Ok(canonical)
}

pub(super) fn expand_home(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if raw == "~" {
        return dirs::home_dir().unwrap_or_else(|| path.to_path_buf());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    path.to_path_buf()
}

#[derive(Debug)]
pub(super) struct RepoFile {
    pub(crate) relative_path: String,
    pub(crate) bytes: u64,
    pub(crate) modified_unix_ms: u64,
    pub(crate) fingerprint: String,
}

pub(super) fn walk_repo(root: &Path, dir: &Path, files: &mut Vec<RepoFile>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        let name = entry.file_name();
        if file_type.is_dir() {
            if should_skip_dir(&name) {
                continue;
            }
            walk_repo(root, &path, files)?;
        } else if file_type.is_file() {
            let metadata = entry.metadata()?;
            let relative_path = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            files.push(RepoFile {
                relative_path,
                bytes: metadata.len(),
                modified_unix_ms: metadata_modified_unix_ms(&metadata),
                fingerprint: fingerprint_file_metadata(&path, &metadata),
            });
        }
    }

    Ok(())
}

pub(super) fn should_skip_dir(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return true;
    };
    let normalized = name.to_ascii_lowercase();
    IGNORED_DIRS.iter().any(|ignored| *ignored == normalized)
}

pub(super) fn metadata_modified_unix_ms(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

pub(super) fn fingerprint_file_metadata(path: &Path, metadata: &std::fs::Metadata) -> String {
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    metadata.len().hash(&mut hasher);
    metadata_modified_unix_ms(metadata).hash(&mut hasher);
    if let Ok(mut file) = std::fs::File::open(path) {
        let mut buffer = [0_u8; 8192];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => buffer[..read].hash(&mut hasher),
                Err(_) => break,
            }
        }
    }
    format!("{:016x}", hasher.finish())
}

pub(super) fn build_index_metadata(
    repo_root: &Path,
    files: &[RepoFile],
    signals: &[RepoFileSignal],
    previous_summary: Option<&RepoIntelligenceSummary>,
) -> RepoIndexMetadata {
    let previous_summary =
        previous_summary.filter(|summary| summary.repo_root == repo_root.to_string_lossy());
    build_index_metadata_from_previous(
        repo_root,
        files,
        signals,
        previous_summary.and_then(|summary| summary.index_metadata.as_ref()),
        previous_summary.map(|summary| summary.indexed_at.clone()),
    )
}
