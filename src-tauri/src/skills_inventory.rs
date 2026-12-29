//! Read-only inventory of agent skills, slash commands, sub-agents, and prompt
//! files (inspired by cc-switch's Skills/Prompts panels). Only file names,
//! kinds, sizes, and timestamps are collected; file contents are never read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_INVENTORY_ITEMS: usize = 500;

/// `(client, kind, relative directory parts)` scanned under the user's home.
const SOURCES: &[(&str, &str, &[&str])] = &[
    ("claude_code", "skill", &[".claude", "skills"]),
    ("claude_code", "command", &[".claude", "commands"]),
    ("claude_code", "agent", &[".claude", "agents"]),
    ("codex", "prompt", &[".codex", "prompts"]),
    ("opencode", "command", &[".config", "opencode", "command"]),
    ("opencode", "skill", &[".config", "opencode", "skill"]),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkillPromptItem {
    pub client: String,
    /// `skill`, `command`, `agent`, or `prompt`.
    pub kind: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkillsInventorySnapshot {
    pub scanned_at: DateTime<Utc>,
    pub items: Vec<SkillPromptItem>,
    pub counts_by_kind: BTreeMap<String, usize>,
    pub counts_by_client: BTreeMap<String, usize>,
    /// True when more entries existed than `MAX_INVENTORY_ITEMS`.
    pub truncated: bool,
}

fn modified_at_ms(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    modified
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_millis() as u64)
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn markdown_file_item(client: &str, kind: &str, file: &Path) -> Option<SkillPromptItem> {
    let name = file.file_stem()?.to_str()?.to_string();
    if name.is_empty() {
        return None;
    }
    Some(SkillPromptItem {
        client: client.to_string(),
        kind: kind.to_string(),
        name: name.chars().take(128).collect(),
        path: file.display().to_string(),
        size_bytes: file_size(file),
        modified_at_ms: modified_at_ms(file),
    })
}

fn directory_skill_item(client: &str, kind: &str, dir: &Path) -> Option<SkillPromptItem> {
    let skill_file: PathBuf = dir.join("SKILL.md");
    if !skill_file.is_file() {
        return None;
    }
    let name = dir.file_name()?.to_str()?.to_string();
    if name.is_empty() {
        return None;
    }
    Some(SkillPromptItem {
        client: client.to_string(),
        kind: kind.to_string(),
        name: name.chars().take(128).collect(),
        path: dir.display().to_string(),
        size_bytes: file_size(&skill_file),
        modified_at_ms: modified_at_ms(&skill_file),
    })
}

fn scan_source(
    home: &Path,
    client: &str,
    kind: &str,
    parts: &[&str],
    items: &mut Vec<SkillPromptItem>,
    truncated: &mut bool,
) {
    let mut dir = home.to_path_buf();
    for part in parts {
        dir = dir.join(part);
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if items.len() >= MAX_INVENTORY_ITEMS {
            *truncated = true;
            return;
        }
        if path.is_dir() {
            if let Some(item) = directory_skill_item(client, kind, &path) {
                items.push(item);
            }
            continue;
        }
        let is_markdown = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("md"))
            .unwrap_or(false);
        if !is_markdown {
            continue;
        }
        if let Some(item) = markdown_file_item(client, kind, &path) {
            items.push(item);
        }
    }
}

/// Build a read-only inventory snapshot from the user's home directory.
pub(crate) fn build_snapshot(home: &Path) -> SkillsInventorySnapshot {
    let mut items: Vec<SkillPromptItem> = Vec::new();
    let mut truncated = false;
    for (client, kind, parts) in SOURCES {
        scan_source(home, client, kind, parts, &mut items, &mut truncated);
    }
    items.sort_by(|a, b| {
        a.client
            .cmp(&b.client)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut counts_by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut counts_by_client: BTreeMap<String, usize> = BTreeMap::new();
    for item in &items {
        *counts_by_kind.entry(item.kind.clone()).or_insert(0) += 1;
        *counts_by_client.entry(item.client.clone()).or_insert(0) += 1;
    }
    SkillsInventorySnapshot {
        scanned_at: Utc::now(),
        items,
        counts_by_kind,
        counts_by_client,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
        std::fs::write(path, content).expect("write");
    }

    #[test]
    fn empty_home_yields_empty_inventory() {
        let home = tempfile::tempdir().expect("tempdir");
        let snapshot = build_snapshot(home.path());
        assert!(snapshot.items.is_empty());
        assert!(!snapshot.truncated);
        assert!(snapshot.counts_by_kind.is_empty());
        assert!(snapshot.counts_by_client.is_empty());
    }

    #[test]
    fn collects_markdown_commands_prompts_agents_and_skill_directories() {
        let home = tempfile::tempdir().expect("tempdir");
        let root = home.path();
        write(&root.join(".claude/skills/my-skill/SKILL.md"), "# skill\n");
        write(
            &root.join(".claude/skills/not-a-skill/readme.txt"),
            "ignored",
        );
        write(&root.join(".claude/commands/review.md"), "review prompt");
        write(&root.join(".claude/commands/notes.txt"), "ignored");
        write(&root.join(".claude/agents/tester.md"), "agent prompt");
        write(&root.join(".codex/prompts/refactor.md"), "codex prompt");
        write(
            &root.join(".config/opencode/command/deploy.md"),
            "opencode command",
        );
        write(
            &root.join(".config/opencode/skill/ctx/SKILL.md"),
            "opencode skill",
        );

        let snapshot = build_snapshot(root);
        let names: Vec<(String, String, String)> = snapshot
            .items
            .iter()
            .map(|item| (item.client.clone(), item.kind.clone(), item.name.clone()))
            .collect();
        assert!(names.contains(&("claude_code".into(), "skill".into(), "my-skill".into())));
        assert!(names.contains(&("claude_code".into(), "command".into(), "review".into())));
        assert!(names.contains(&("claude_code".into(), "agent".into(), "tester".into())));
        assert!(names.contains(&("codex".into(), "prompt".into(), "refactor".into())));
        assert!(names.contains(&("opencode".into(), "command".into(), "deploy".into())));
        assert!(names.contains(&("opencode".into(), "skill".into(), "ctx".into())));
        assert_eq!(snapshot.items.len(), 6);
        assert_eq!(snapshot.counts_by_kind.get("skill"), Some(&2));
        assert_eq!(snapshot.counts_by_kind.get("command"), Some(&2));
        assert_eq!(snapshot.counts_by_client.get("claude_code"), Some(&3));
        assert_eq!(snapshot.counts_by_client.get("codex"), Some(&1));
        assert_eq!(snapshot.counts_by_client.get("opencode"), Some(&2));
        let skill = snapshot
            .items
            .iter()
            .find(|item| item.name == "my-skill")
            .expect("skill item");
        assert!(skill.size_bytes > 0);
        assert!(skill.modified_at_ms.is_some());
        assert!(skill.path.ends_with("my-skill"));
    }

    #[test]
    fn inventory_is_capped_and_flags_truncation() {
        let home = tempfile::tempdir().expect("tempdir");
        let dir = home.path().join(".claude/commands");
        std::fs::create_dir_all(&dir).expect("mkdir");
        for index in 0..(MAX_INVENTORY_ITEMS + 5) {
            std::fs::write(dir.join(format!("cmd-{index:04}.md")), "x").expect("write");
        }
        let snapshot = build_snapshot(home.path());
        assert_eq!(snapshot.items.len(), MAX_INVENTORY_ITEMS);
        assert!(snapshot.truncated);
    }
}
