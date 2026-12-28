//! Read-only MCP server registry across managed coding clients (inspired by
//! cc-switch's MCP manager). This module only *reads* client MCP definitions
//! and redacts everything except names, transport, executable basenames, and
//! URL hosts. Commands, args, env blocks, headers, and tokens are never
//! exported; writes stay in the existing managed-config pipeline.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct McpServerEntry {
    pub client: String,
    pub name: String,
    /// `stdio`, `http`, `sse`, or `unknown`.
    pub transport: String,
    /// Basename of the configured command only (no arguments, no interpreter path).
    pub command: Option<String>,
    /// Host of the configured URL only (no path, query, or credentials).
    pub url_host: Option<String>,
    pub source_path: String,
    pub managed_by_switchboard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct McpRegistrySnapshot {
    pub scanned_at: DateTime<Utc>,
    pub clients_scanned: Vec<String>,
    pub servers: Vec<McpServerEntry>,
    pub notes: Vec<String>,
}

fn command_basename(command: &str) -> Option<String> {
    let first = command.split_whitespace().next()?.trim();
    if first.is_empty() {
        return None;
    }
    let basename = Path::new(first)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(first);
    Some(basename.chars().take(64).collect())
}

fn url_host(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    parsed
        .host_str()
        .map(|host| host.chars().take(128).collect())
}

fn is_managed_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("repo-memory") || lower.contains("ai-switchboard") || lower.contains("headroom")
}

fn entry_from_object(
    client: &str,
    name: &str,
    object: &Value,
    source_path: &str,
) -> Option<McpServerEntry> {
    let command = object
        .get("command")
        .and_then(|value| value.as_str())
        .and_then(command_basename);
    let url = object
        .get("url")
        .and_then(|value| value.as_str())
        .and_then(url_host);
    let declared_type = object
        .get("type")
        .and_then(|value| value.as_str())
        .map(|value| value.to_ascii_lowercase());
    let transport = if let Some(kind) = declared_type.as_deref() {
        match kind {
            "stdio" | "local" => "stdio".to_string(),
            "sse" => "sse".to_string(),
            "http" | "streamable-http" | "streamable_http" | "remote" => "http".to_string(),
            _ => "unknown".to_string(),
        }
    } else if command.is_some() {
        "stdio".to_string()
    } else if url.is_some() {
        "http".to_string()
    } else {
        "unknown".to_string()
    };
    if command.is_none() && url.is_none() && transport == "unknown" {
        return None;
    }
    Some(McpServerEntry {
        client: client.to_string(),
        name: name.chars().take(128).collect(),
        transport,
        command,
        url_host: url,
        source_path: source_path.to_string(),
        managed_by_switchboard: is_managed_name(name),
    })
}

/// Parse a Claude-style `mcpServers` object map from a JSON document.
fn parse_mcp_servers_object(
    root: &Value,
    map_key: &str,
    client: &str,
    source_path: &str,
    out: &mut Vec<McpServerEntry>,
) {
    let Some(map) = root.get(map_key).and_then(|value| value.as_object()) else {
        return;
    };
    let mut names: Vec<&String> = map.keys().collect();
    names.sort();
    for name in names {
        let Some(object) = map.get(name) else {
            continue;
        };
        if let Some(entry) = entry_from_object(client, name, object, source_path) {
            out.push(entry);
        }
    }
}

/// Parse OpenCode's `mcp` map: `{ name: { type: "local", command: [...] } }`
/// or `{ name: { type: "remote", url } }`.
fn parse_opencode(root: &Value, source_path: &str, out: &mut Vec<McpServerEntry>) {
    let Some(map) = root.get("mcp").and_then(|value| value.as_object()) else {
        return;
    };
    let mut names: Vec<&String> = map.keys().collect();
    names.sort();
    for name in names {
        let Some(object) = map.get(name) else {
            continue;
        };
        let command = object
            .get("command")
            .and_then(|value| {
                value.as_str().map(|single| single.to_string()).or_else(|| {
                    value
                        .as_array()
                        .and_then(|items| items.first())
                        .and_then(|first| first.as_str())
                        .map(|first| first.to_string())
                })
            })
            .and_then(|command| command_basename(&command));
        let host = object
            .get("url")
            .and_then(|value| value.as_str())
            .and_then(url_host);
        let transport = match object.get("type").and_then(|value| value.as_str()) {
            Some("local") => "stdio",
            Some("remote") => "http",
            _ if command.is_some() => "stdio",
            _ if host.is_some() => "http",
            _ => "unknown",
        }
        .to_string();
        if command.is_none() && host.is_none() && transport == "unknown" {
            continue;
        }
        out.push(McpServerEntry {
            client: "opencode".to_string(),
            name: name.chars().take(128).collect(),
            transport,
            command,
            url_host: host,
            source_path: source_path.to_string(),
            managed_by_switchboard: is_managed_name(name),
        });
    }
}

fn first_quoted_value(line: &str) -> Option<String> {
    let start = line.find('"')?;
    let rest = &line[start + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Minimal parser for Codex's `[mcp_servers.<name>]` TOML tables. Extracts
/// only `command` and `url` string values; nested tables (`env`, `args`) are
/// ignored on purpose.
fn parse_codex_mcp_servers(content: &str) -> Vec<(String, Option<String>, Option<String>)> {
    let mut servers: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut current: Option<usize> = None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let section = line.trim_start_matches('[').trim_end_matches(']').trim();
            if let Some(rest) = section.strip_prefix("mcp_servers.") {
                let name_part = rest.split('.').next().unwrap_or_default();
                let name = name_part.trim().trim_matches('"').trim_matches('\'');
                if !name.is_empty() && rest == name_part {
                    servers.push((name.to_string(), None, None));
                    current = Some(servers.len() - 1);
                } else if rest.starts_with(name_part) && rest.len() > name_part.len() {
                    // Nested table (e.g. [mcp_servers.repo-memory.env]) belongs to the
                    // current server when names match; otherwise clear.
                    let matches_current = current
                        .and_then(|index| servers.get(index))
                        .map(|(existing, _, _)| existing == name)
                        .unwrap_or(false);
                    if !matches_current {
                        current = None;
                    }
                } else {
                    current = None;
                }
            } else {
                current = None;
            }
            continue;
        }
        let Some(index) = current else { continue };
        if line.starts_with("command") && line.contains('=') {
            if let Some(value) = first_quoted_value(line) {
                servers[index].1 = command_basename(&value);
            }
        } else if line.starts_with("url") && line.contains('=') {
            if let Some(value) = first_quoted_value(line) {
                servers[index].2 = url_host(&value);
            }
        }
    }
    servers
}

fn read_json(path: &Path, notes: &mut Vec<String>) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(&raw) {
        Ok(value) => Some(value),
        Err(err) => {
            notes.push(format!("could not parse {}: {err}", path.display()));
            None
        }
    }
}

/// Build a redacted registry snapshot from the user's home directory.
pub(crate) fn build_snapshot(home: &Path) -> McpRegistrySnapshot {
    let mut servers: Vec<McpServerEntry> = Vec::new();
    let mut clients_scanned: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    let claude_json: PathBuf = home.join(".claude.json");
    if claude_json.exists() {
        let source = claude_json.display().to_string();
        let before = servers.len();
        if let Some(value) = read_json(&claude_json, &mut notes) {
            parse_mcp_servers_object(&value, "mcpServers", "claude_code", &source, &mut servers);
            // Project-scoped servers live under projects.<path>.mcpServers.
            if let Some(projects) = value.get("projects").and_then(|p| p.as_object()) {
                let mut keys: Vec<&String> = projects.keys().collect();
                keys.sort();
                for key in keys {
                    if let Some(project) = projects.get(key) {
                        parse_mcp_servers_object(
                            project,
                            "mcpServers",
                            "claude_code",
                            &source,
                            &mut servers,
                        );
                    }
                }
            }
        }
        clients_scanned.push("claude_code".to_string());
        let _ = before;
    }
    let claude_settings = home.join(".claude").join("settings.json");
    if claude_settings.exists() {
        let source = claude_settings.display().to_string();
        if let Some(value) = read_json(&claude_settings, &mut notes) {
            parse_mcp_servers_object(&value, "mcpServers", "claude_code", &source, &mut servers);
        }
        if !clients_scanned.iter().any(|c| c == "claude_code") {
            clients_scanned.push("claude_code".to_string());
        }
    }

    let codex_config = home.join(".codex").join("config.toml");
    if codex_config.exists() {
        let source = codex_config.display().to_string();
        match std::fs::read_to_string(&codex_config) {
            Ok(content) => {
                for (name, command, host) in parse_codex_mcp_servers(&content) {
                    let transport = if command.is_some() {
                        "stdio"
                    } else if host.is_some() {
                        "http"
                    } else {
                        "unknown"
                    }
                    .to_string();
                    servers.push(McpServerEntry {
                        client: "codex".to_string(),
                        name: name.chars().take(128).collect(),
                        transport,
                        command,
                        url_host: host,
                        source_path: source.clone(),
                        managed_by_switchboard: is_managed_name(&name),
                    });
                }
            }
            Err(err) => notes.push(format!("could not read {}: {err}", codex_config.display())),
        }
        clients_scanned.push("codex".to_string());
    }

    let opencode_config = home.join(".config").join("opencode").join("opencode.json");
    if opencode_config.exists() {
        let source = opencode_config.display().to_string();
        if let Some(value) = read_json(&opencode_config, &mut notes) {
            parse_opencode(&value, &source, &mut servers);
        }
        clients_scanned.push("opencode".to_string());
    }

    // Deduplicate by (client, name), keeping the first (most specific) source.
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    servers.retain(|entry| seen.insert((entry.client.clone(), entry.name.clone())));
    servers.sort_by(|a, b| a.client.cmp(&b.client).then_with(|| a.name.cmp(&b.name)));

    McpRegistrySnapshot {
        scanned_at: Utc::now(),
        clients_scanned,
        servers,
        notes,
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
    fn empty_home_produces_empty_snapshot_with_no_clients() {
        let home = tempfile::tempdir().expect("tempdir");
        let snapshot = build_snapshot(home.path());
        assert!(snapshot.servers.is_empty());
        assert!(snapshot.clients_scanned.is_empty());
        assert!(snapshot.notes.is_empty());
    }

    #[test]
    fn parses_claude_global_and_project_servers_with_redaction() {
        let home = tempfile::tempdir().expect("tempdir");
        write(
            &home.path().join(".claude.json"),
            r#"{
  "mcpServers": {
    "repo-memory": { "command": "/usr/local/bin/node", "args": ["server.js", "--token", "secret"] },
    "remote-docs": { "type": "sse", "url": "https://user:pass@docs.example.com/sse?key=secret" }
  },
  "projects": {
    "/work/app": {
      "mcpServers": {
        "project-tool": { "command": "npx", "args": ["-y", "some-mcp"] }
      }
    }
  }
}"#,
        );
        let snapshot = build_snapshot(home.path());
        assert_eq!(snapshot.clients_scanned, vec!["claude_code".to_string()]);
        assert_eq!(snapshot.servers.len(), 3);
        let repo_memory = snapshot
            .servers
            .iter()
            .find(|s| s.name == "repo-memory")
            .expect("managed entry");
        assert_eq!(repo_memory.transport, "stdio");
        assert_eq!(repo_memory.command.as_deref(), Some("node"));
        assert!(repo_memory.managed_by_switchboard);
        assert_eq!(repo_memory.url_host, None);

        let remote = snapshot
            .servers
            .iter()
            .find(|s| s.name == "remote-docs")
            .expect("remote entry");
        assert_eq!(remote.transport, "sse");
        assert_eq!(remote.url_host.as_deref(), Some("docs.example.com"));
        assert_eq!(remote.command, None);
        assert!(!remote.managed_by_switchboard);

        let project = snapshot
            .servers
            .iter()
            .find(|s| s.name == "project-tool")
            .expect("project entry");
        assert_eq!(project.command.as_deref(), Some("npx"));

        // No secrets or full URLs leak into the serialized snapshot.
        let json = serde_json::to_string(&snapshot).expect("serialize");
        assert!(!json.contains("secret"));
        assert!(!json.contains("user:pass"));
        assert!(!json.contains("docs.example.com/sse"));
    }

    #[test]
    fn parses_codex_toml_tables_and_ignores_nested_tables() {
        let content = r#"
model = "gpt-5-codex"

[mcp_servers.repo-memory]
command = "/opt/homebrew/bin/node"
args = ["server.js"]
url = "https://ignored.example.com"

[mcp_servers.repo-memory.env]
TOKEN = "super-secret"

[mcp_servers.docs_remote]
url = "https://mcp.example.org/v1"

[profiles.fast]
model = "gpt-5-mini"
"#;
        let servers = parse_codex_mcp_servers(content);
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].0, "repo-memory");
        assert_eq!(servers[0].1.as_deref(), Some("node"));
        assert_eq!(servers[0].2.as_deref(), Some("ignored.example.com"));
        assert_eq!(servers[1].0, "docs_remote");
        assert_eq!(servers[1].1, None);
        assert_eq!(servers[1].2.as_deref(), Some("mcp.example.org"));
    }

    #[test]
    fn parses_opencode_local_and_remote_servers() {
        let home = tempfile::tempdir().expect("tempdir");
        write(
            &home.path().join(".config/opencode/opencode.json"),
            r#"{
  "mcp": {
    "ai-switchboard-repo-memory": { "type": "local", "command": ["node", "/x/server.js"] },
    "remote": { "type": "remote", "url": "https://mcp.example.net/api" }
  }
}"#,
        );
        let snapshot = build_snapshot(home.path());
        assert_eq!(snapshot.clients_scanned, vec!["opencode".to_string()]);
        let local = snapshot
            .servers
            .iter()
            .find(|s| s.name == "ai-switchboard-repo-memory")
            .unwrap();
        assert_eq!(local.transport, "stdio");
        assert_eq!(local.command.as_deref(), Some("node"));
        assert!(local.managed_by_switchboard);
        let remote = snapshot
            .servers
            .iter()
            .find(|s| s.name == "remote")
            .unwrap();
        assert_eq!(remote.transport, "http");
        assert_eq!(remote.url_host.as_deref(), Some("mcp.example.net"));
    }

    #[test]
    fn deduplicates_client_servers_and_records_parse_notes() {
        let home = tempfile::tempdir().expect("tempdir");
        write(&home.path().join(".claude.json"), "{ broken");
        write(
            &home.path().join(".claude/settings.json"),
            r#"{"mcpServers": {"dup": {"command": "node"}}}"#,
        );
        let snapshot = build_snapshot(home.path());
        assert_eq!(snapshot.servers.len(), 1);
        assert!(snapshot
            .notes
            .iter()
            .any(|note| note.contains("could not parse")));
        assert_eq!(snapshot.clients_scanned, vec!["claude_code".to_string()]);
    }

    #[test]
    fn command_basename_and_url_host_sanitize_inputs() {
        assert_eq!(
            command_basename("/usr/bin/env node server.js").as_deref(),
            Some("env")
        );
        assert_eq!(command_basename("").as_deref(), None);
        assert_eq!(
            url_host("https://user:pw@host.example:8443/path?q=1").as_deref(),
            Some("host.example")
        );
        assert_eq!(url_host("not a url"), None);
    }
}
