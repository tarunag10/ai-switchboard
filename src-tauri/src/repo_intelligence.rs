use std::collections::{hash_map::DefaultHasher, BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::models::{
    RepoAgentConfigReadiness, RepoAgentConfigReadinessDossier, RepoAgentConfigReadinessGate,
    RepoAgentConfigReadinessNextGate, RepoAgentHandoffAgent, RepoAgentHandoffResponse,
    RepoAgentHandoffSafety, RepoContextPackGraphBrief, RepoContextPackResponse,
    RepoContextPackSafety, RepoDependentsResponse, RepoFileIndexEntry, RepoFileRole,
    RepoFileSignal, RepoGraphEdge, RepoGraphEdgeKind, RepoGraphInputEntry, RepoGraphNode,
    RepoGraphSummary, RepoIndexFreshnessResponse, RepoIndexFreshnessStatus, RepoIndexMetadata,
    RepoIntelligenceManifestResponse, RepoIntelligenceSummary, RepoManifestPackSummary,
    RepoManifestQuery, RepoManifestTotals, RepoSkippedIndexEntry, RepoSymbol, RepoSymbolKind,
    RepoSymbolSearchResponse,
};
use crate::storage::{app_data_dir, config_file, ensure_data_dirs};

mod ranking;

use ranking::build_context_pack;

const MAX_SCAN_FILES: usize = 2_500;
const MAX_INDEXED_FILE_BYTES: u64 = 1_000_000;
const MAX_PACK_FILES: usize = 40;
const TASK_PACK_BUDGET_TOKENS: u64 = 8_000;
const INDEXER_VERSION: &str = "path-graph-v13";
const INDEX_METADATA_SCHEMA_VERSION: u64 = 1;
const PARSER_VERSION: &str = "tree-sitter-graph-v2";
const DEFAULT_SYMBOL_SEARCH_LIMIT: usize = 25;
const MAX_SYMBOL_SEARCH_LIMIT: usize = 100;
const DEFAULT_DEPENDENTS_LIMIT: usize = 25;
const MAX_DEPENDENTS_LIMIT: usize = 100;
const IGNORED_DIRS: [&str; 12] = [
    ".git",
    "node_modules",
    "dist",
    "build",
    "coverage",
    "target",
    ".next",
    ".turbo",
    "vendor",
    ".venv",
    "__pycache__",
    ".pytest_cache",
];

pub fn current_indexer_version() -> &'static str {
    INDEXER_VERSION
}
const SECRET_FILE_NAMES: [&str; 13] = [
    ".env",
    ".env.local",
    ".env.production",
    ".envrc",
    ".git-credentials",
    ".netrc",
    "settings.local.json",
    "credentials.toml",
    ".npmrc",
    ".pypirc",
    "headroom_memory.db",
    "id_rsa",
    "id_ed25519",
];
const SECRET_EXTENSIONS: [&str; 10] = [
    ".pem", ".p8", ".p12", ".key", ".crt", ".cer", ".db", ".sqlite", ".sqlite3", ".log",
];
const SECRET_PATH_SEGMENTS: [&str; 14] = [
    "secret",
    ".secret",
    "secrets",
    ".secrets",
    "private_key",
    ".private_key",
    "private_keys",
    ".private_keys",
    ".aws",
    ".azure",
    ".config/gh",
    ".gnupg",
    ".playwright-mcp",
    ".ssh",
];

fn repo_context_safety() -> RepoContextPackSafety {
    RepoContextPackSafety {
        read_only: true,
        excludes_secret_like_paths: true,
        modifies_repository: false,
    }
}

struct AgentHandoffProfile {
    id: &'static str,
    label: &'static str,
    tool_kind: &'static str,
    default_pack_id: &'static str,
    guidance: &'static str,
    manual_provider_routing: bool,
}

const AGENT_HANDOFF_PROFILES: [AgentHandoffProfile; 13] = [
    AgentHandoffProfile {
        id: "claude",
        label: "Claude Code",
        tool_kind: "cli",
        default_pack_id: "implementation",
        guidance: "Paste before task in Claude Code when you want bounded repo context without re-scanning the whole tree.",
        manual_provider_routing: false,
    },
    AgentHandoffProfile {
        id: "codex",
        label: "Codex",
        tool_kind: "cli",
        default_pack_id: "verification",
        guidance: "Paste before Codex verification or implementation work to avoid repeated broad repo discovery.",
        manual_provider_routing: false,
    },
    AgentHandoffProfile {
        id: "gemini",
        label: "Gemini CLI",
        tool_kind: "cli",
        default_pack_id: "implementation",
        guidance: "Paste this before the task. Gemini CLI can use managed Switchboard routing when its connector is enabled.",
        manual_provider_routing: false,
    },
    AgentHandoffProfile {
        id: "opencode",
        label: "OpenCode",
        tool_kind: "cli",
        default_pack_id: "implementation",
        guidance: "Paste this into the session as bounded repo context before editing. OpenCode can use managed Switchboard routing when its connector is enabled.",
        manual_provider_routing: false,
    },
    AgentHandoffProfile {
        id: "aider",
        label: "Aider",
        tool_kind: "cli",
        default_pack_id: "implementation",
        guidance: "Use this to choose files intentionally before adding them to an Aider chat.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "goose",
        label: "Goose",
        tool_kind: "cli",
        default_pack_id: "verification",
        guidance: "Use this for test, build, and release-check tasks with minimal context.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "cursor",
        label: "Cursor",
        tool_kind: "editor",
        default_pack_id: "handoff",
        guidance: "Paste into the editor assistant as read-only project context.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "continue",
        label: "Continue",
        tool_kind: "editor",
        default_pack_id: "handoff",
        guidance: "Paste into Continue chat as read-only context; do not auto-write config.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "grok",
        label: "Grok / xAI CLI",
        tool_kind: "chat",
        default_pack_id: "implementation",
        guidance: "Use this as compact task context where local CLI integration remains manual.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "qwen",
        label: "Qwen Code",
        tool_kind: "cli",
        default_pack_id: "implementation",
        guidance: "Paste into Qwen Code as bounded repo context; keep provider and account routing manual.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "amazonq",
        label: "Amazon Q Developer CLI",
        tool_kind: "cli",
        default_pack_id: "verification",
        guidance: "Paste verification packs for build, test, and AWS-adjacent repo questions without exposing account state.",
        manual_provider_routing: true,
    },
    AgentHandoffProfile {
        id: "windsurf",
        label: "Windsurf",
        tool_kind: "editor",
        default_pack_id: "handoff",
        guidance: "Paste into Windsurf chat as read-only project context; managed editor settings routing is handled by the Switchboard connector.",
        manual_provider_routing: false,
    },
    AgentHandoffProfile {
        id: "zed",
        label: "Zed AI",
        tool_kind: "editor",
        default_pack_id: "handoff",
        guidance: "Paste into Zed assistant as read-only context; managed assistant settings routing is handled by the Switchboard connector.",
        manual_provider_routing: false,
    },
];

struct PlannedConnectorDossier {
    id: &'static str,
    name: &'static str,
    config_path_strategy: &'static str,
    account_caveat: &'static str,
    rollback_strategy: &'static str,
}

struct PlannedConfigGate {
    id: &'static str,
    label: &'static str,
    required_evidence: &'static [&'static str],
}

const PLANNED_CONFIG_GATES: [PlannedConfigGate; 7] = [
    PlannedConfigGate {
        id: "detect",
        label: "Detect config surface",
        required_evidence: &[
            "Read-only binary or app detection result.",
            "Detected config, settings, profile, or environment surface documented without writes.",
        ],
    },
    PlannedConfigGate {
        id: "dryRunDiff",
        label: "Show dry-run diff",
        required_evidence: &[
            "User-visible dry-run diff artifact showing target, before/after local proxy/provider change, managed marker boundary, rollback preview, and confirmation phrase.",
            "No files, profiles, credentials, or account state changed by the preview.",
        ],
    },
    PlannedConfigGate {
        id: "backup",
        label: "Create backup",
        required_evidence: &[
            "Timestamped backup path or environment-wrapper restore point.",
            "Fixture-home restore test proving unknown fields and unrelated provider entries are preserved.",
        ],
    },
    PlannedConfigGate {
        id: "apply",
        label: "Apply with consent",
        required_evidence: &[
            "Explicit user consent captured for the connector and config surface.",
            "Managed marker or wrapper boundary proving only Switchboard-owned routing was applied.",
        ],
    },
    PlannedConfigGate {
        id: "verify",
        label: "Verify in Doctor",
        required_evidence: &[
            "Doctor check confirming account/model guardrails without storing secrets.",
            "Compatibility or caveat message visible before routing is considered supported.",
        ],
    },
    PlannedConfigGate {
        id: "rollback",
        label: "Rollback safely",
        required_evidence: &[
            "Fixture-home rollback test restoring the exact backup or removing only managed wrapper state.",
            "Post-rollback diff proving unrelated user settings are unchanged.",
        ],
    },
    PlannedConfigGate {
        id: "offCleanup",
        label: "Clean up in Off mode",
        required_evidence: &[
            "Fixture-home Off-mode cleanup showing managed routing removed.",
            "Doctor verification that the connector returns to manual or RTK-only mode.",
        ],
    },
];

mod config_readiness;
mod edges;
mod graph_hubs;
mod import_bindings;
mod index_build;
mod index_metadata;
mod references;
mod responses;
mod specifiers;
mod symbols;

pub use config_readiness::*;
pub use edges::*;
pub use graph_hubs::*;
pub use import_bindings::*;
pub use index_build::*;
pub use index_metadata::*;
pub use references::*;
pub use responses::*;
pub use specifiers::*;
pub use symbols::*;

#[cfg(test)]
#[path = "repo_intelligence_tests.rs"]
mod tests;
