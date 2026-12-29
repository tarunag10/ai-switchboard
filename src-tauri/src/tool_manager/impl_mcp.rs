use super::*;

impl ToolManager {
    pub(crate) fn write_bootstrap_receipt(&self) -> Result<()> {
        let receipt = self.runtime.root_dir.join("bootstrap-receipt.json");
        std::fs::write(
            &receipt,
            serde_json::to_vec_pretty(&json!({
                "managedBy": "Headroom",
                "runtime": "python",
                "scope": "self-contained",
                "downloadsDir": self.runtime.downloads_dir,
                "managedBinDir": self.runtime.bin_dir,
                "pythonDistribution": self.runtime.standalone_python(),
                "managedPython": self.runtime.managed_python(),
                "managedPip": self.runtime.managed_pip(),
                "toolsDir": self.runtime.tools_dir
            }))
            .context("serializing bootstrap receipt")?,
        )
        .with_context(|| format!("writing {}", receipt.display()))?;
        Ok(())
    }

    pub(crate) fn write_ready_flag(&self) -> Result<()> {
        let ready_flag = self.runtime.ready_flag();
        std::fs::write(
            &ready_flag,
            json!({
                "managedPython": self.runtime.managed_python(),
                "managedPip": self.runtime.managed_pip(),
                "scope": "self-contained"
            })
            .to_string(),
        )
        .with_context(|| format!("writing {}", ready_flag.display()))?;
        Ok(())
    }

    pub(super) fn write_tool_receipt(
        &self,
        tool_id: &str,
        payload: serde_json::Value,
    ) -> Result<()> {
        let path = self.runtime.tools_dir.join(format!("{tool_id}.json"));
        crate::managed_files::atomic_write_bytes(
            &path,
            &serde_json::to_vec_pretty(&payload).context("serializing managed tool receipt")?,
        )
        .with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }

    pub(super) fn read_tool_receipt(&self, tool_id: &str) -> Option<Value> {
        let path = self.runtime.tools_dir.join(format!("{tool_id}.json"));
        let bytes = std::fs::read(path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub(super) fn read_tool_receipt_checked(&self, tool_id: &str) -> Result<Option<Value>> {
        let path = self.runtime.tools_dir.join(format!("{tool_id}.json"));
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", path.display()));
            }
        };
        let receipt = serde_json::from_slice(&bytes)
            .with_context(|| format!("decoding managed tool receipt {}", path.display()))?;
        Ok(Some(receipt))
    }

    /// Optional tools persist an `enabled` flag in their receipt. Required core
    /// tools (headroom, rtk) are always enabled. Missing flag defaults to true.
    pub fn tool_enabled(&self, tool_id: &str) -> bool {
        self.read_tool_receipt(tool_id)
            .and_then(|receipt| receipt.get("enabled").and_then(Value::as_bool))
            .unwrap_or(true)
    }

    pub fn install_repo_memory_mcp(&self) -> Result<()> {
        let script = repo_memory_script_path("repo-intelligence.mjs")?;
        let node_command = resolve_command_path("node")
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "node".to_string());
        let command = format!("{} {} --mcp-serve", node_command, script.display());
        write_mcp_server_to_claude_json(
            REPO_MEMORY_MCP_NAME,
            json!({
                "command": node_command,
                "args": [script, "--mcp-serve"],
                "env": { "MAC_AI_SWITCHBOARD_REPO_MEMORY_READ_ONLY": "1" },
            }),
        )?;
        self.write_tool_receipt(
            "repo-memory",
            json!({
                "version": REPO_MEMORY_DISPLAY_VERSION,
                "mcp": {
                    "configured": true,
                    "serverName": REPO_MEMORY_MCP_NAME,
                    "readOnly": true,
                    "transport": "stdio",
                    "command": command,
                    "descriptorPath": self.runtime.tools_dir.join("repo-memory.json"),
                },
            }),
        )?;
        Ok(())
    }

    pub fn repo_memory_mcp_service_status(&self) -> Option<RepoMemoryMcpServiceStatus> {
        let descriptor_path = self.runtime.tools_dir.join("repo-memory.json");
        let script = repo_memory_script_path("repo-intelligence.mjs").ok()?;
        let descriptor_present = descriptor_path.exists();
        let script_present = script.exists();
        let node_command = resolve_command_path("node")
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "node".to_string());
        let node_available = resolve_command_path("node").is_some();
        let healthy = descriptor_present && script_present && node_available;
        let mut issues = Vec::new();
        if !descriptor_present {
            issues.push("descriptor_missing".to_string());
        }
        if !script_present {
            issues.push("script_missing".to_string());
        }
        if !node_available {
            issues.push("node_missing".to_string());
        }
        Some(RepoMemoryMcpServiceStatus {
            managed_by_app: true,
            read_only: true,
            transport: "stdio".to_string(),
            command: format!("{} {} --mcp-serve", node_command, script.display()),
            descriptor_path: descriptor_path.display().to_string(),
            descriptor_present,
            script_path: script.display().to_string(),
            script_present,
            node_available,
            healthy,
            issues,
        })
    }

    pub fn ensure_repo_memory_mcp_configured(&self) -> Result<()> {
        if self.repo_memory_mcp_configured() == Some(true) {
            return Ok(());
        }
        self.install_repo_memory_mcp()
    }

    pub fn verify_repo_memory_mcp_smoke(&self) -> Result<()> {
        let script = repo_memory_script_path("check-repo-memory-mcp.mjs")?;
        let cwd = script
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let script_arg = script.to_string_lossy().to_string();
        run_command_with_timeout(
            Path::new("node"),
            &[script_arg.as_str()],
            &cwd,
            REPO_MEMORY_MCP_SMOKE_TEST_TIMEOUT,
        )
        .context("verifying repo-memory MCP read-only smoke contract")?;
        Ok(())
    }

    /// Starts an app-owned read-only stdio instance for lifecycle supervision.
    /// External agents continue to spawn the same descriptor independently;
    /// this child never receives a broader environment or any write-capable
    /// tool configuration.
    pub fn spawn_repo_memory_mcp(&self) -> Result<Child> {
        let script = repo_memory_script_path("repo-intelligence.mjs")?;
        let node = resolve_command_path("node").unwrap_or_else(|| PathBuf::from("node"));
        // The supervised child exists for lifecycle evidence, not as a second
        // user-facing repository indexer. Keep its startup scan bounded to the
        // bundled script directory; agents still launch their descriptor in
        // their chosen repository.
        let cwd = script.parent().unwrap_or_else(|| Path::new("."));
        Command::new(node)
            .arg(&script)
            .arg("--mcp-serve")
            .current_dir(cwd)
            .env("MAC_AI_SWITCHBOARD_REPO_MEMORY_READ_ONLY", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("starting app-owned repo-memory MCP stdio child")
    }

    pub fn repo_memory_mcp_configured(&self) -> Option<bool> {
        if !self.runtime.tools_dir.join("repo-memory.json").exists() {
            return Some(false);
        }
        Some(claude_code_has_mcp_server(REPO_MEMORY_MCP_NAME))
    }

    pub fn repo_memory_mcp_error(&self) -> Option<String> {
        match self.repo_memory_mcp_configured() {
            Some(true) => None,
            Some(false) => Some("repo-memory missing from Claude MCP config".to_string()),
            None => Some("Repo Memory MCP configuration could not be verified".to_string()),
        }
    }

    pub(crate) fn detect_status(&self, tool_id: &str) -> ToolStatus {
        if tool_id == "caveman" {
            // Pure receipt-backed guidance tool: presence of the receipt means
            // installed. Managed-block drift is surfaced by Doctor, not here.
            return if self.caveman_receipt_exists() {
                ToolStatus::Healthy
            } else {
                ToolStatus::NotInstalled
            };
        }
        if tool_id == "ponytail" {
            return self.ponytail_status();
        }
        let installed_path = self.runtime.tools_dir.join(format!("{tool_id}.json"));
        if installed_path.exists() && self.python_runtime_installed() {
            ToolStatus::Healthy
        } else {
            ToolStatus::NotInstalled
        }
    }
}
