use super::super::*;
use super::*;
use serde_json::json;

#[test]
fn managed_block_upsert_replaces_existing_block_without_duplication() {
    let root = unique_temp_dir("headroom-managed-block");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join(".zshrc");
    fs::write(&path, "export PATH=/usr/bin\n").expect("write shell file");

    let first = upsert_managed_block(
        &path,
        "claude_code",
        "export ANTHROPIC_BASE_URL=http://127.0.0.1:6767",
    )
    .expect("insert managed block");
    assert!(first.0);
    assert!(first.1.is_some());

    upsert_managed_block(
        &path,
        "claude_code",
        "export ANTHROPIC_BASE_URL=http://127.0.0.1:6767\nexport HEADROOM=1",
    )
    .expect("replace managed block");

    let content = fs::read_to_string(&path).expect("read updated shell file");
    assert_eq!(
        content
            .matches("# >>> ai-switchboard:claude_code >>>")
            .count(),
        1
    );
    assert!(content.contains("export PATH=/usr/bin"));
    assert!(content.contains("export HEADROOM=1"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn remove_managed_block_keeps_surrounding_shell_content_intact() {
    let root = unique_temp_dir("headroom-remove-block");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join(".zprofile");
    fs::write(
            &path,
            "export PATH=/usr/bin\n# >>> ai-switchboard:claude_code >>>\nexport ANTHROPIC_BASE_URL=http://127.0.0.1:6767\n# <<< ai-switchboard:claude_code <<<\nexport EDITOR=vim\n",
        )
        .expect("write shell file");

    let removed = remove_managed_block(&path, "claude_code").expect("remove managed block");

    assert!(removed);
    assert_eq!(
        fs::read_to_string(&path).expect("read cleaned shell file"),
        "export PATH=/usr/bin\nexport EDITOR=vim\n"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn shell_block_helpers_only_match_content_inside_the_named_block() {
    let root = unique_temp_dir("headroom-shell-match");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join(".bashrc");
    fs::write(
            &path,
            "export ANTHROPIC_BASE_URL=https://example.com\n# >>> ai-switchboard:claude_code >>>\nexport ANTHROPIC_BASE_URL=http://127.0.0.1:6767\nexport PATH=/tmp/headroom:$PATH\n# <<< ai-switchboard:claude_code <<<\n",
        )
        .expect("write shell file");

    assert!(shell_block_contains_in_files(
        &[path.clone()],
        "claude_code",
        "ANTHROPIC_BASE_URL",
        "http://127.0.0.1:6767",
    )
    .expect("detect managed export"));
    assert!(
        shell_block_contains_text_in_files(&[path.clone()], "claude_code", "export PATH=",)
            .expect("detect managed text")
    );
    assert!(!shell_block_contains_in_files(
        &[path],
        "managed_rtk",
        "ANTHROPIC_BASE_URL",
        "http://127.0.0.1:6767",
    )
    .expect("ignore other block ids"));

    let _ = fs::remove_dir_all(root);
}

#[test]
// lifecycle-intent: backup
fn write_file_if_changed_skips_backups_when_content_is_unchanged() {
    let root = unique_temp_dir("headroom-write-file");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join("headroom-rtk-rewrite.sh");
    fs::write(&path, "#!/bin/sh\necho headroom\n").expect("write hook file");

    let changed = write_file_if_changed(&path, "#!/bin/sh\necho headroom\n", false)
        .expect("skip unchanged write");

    assert_eq!(changed, (false, None));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn managed_block_round_trip_preserves_realistic_zshrc_content() {
    let root = unique_temp_dir("headroom-zshrc-roundtrip");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join(".zshrc");
    let original = r#"export NVM_DIR="$HOME/.nvm"
[ -s "$NVM_DIR/nvm.sh" ] && \. "$NVM_DIR/nvm.sh"

# pnpm
export PNPM_HOME="/Users/test/Library/pnpm"
case ":$PATH:" in
  *":$PNPM_HOME:"*) ;;
  *) export PATH="$PNPM_HOME:$PATH" ;;
esac

export BUN_INSTALL="$HOME/.bun"
export PATH="$BUN_INSTALL/bin:$PATH"
"#;
    fs::write(&path, original).expect("write zshrc");

    upsert_managed_block(
        &path,
        "managed_rtk",
        "export PATH=\"/tmp/headroom/bin:$PATH\"",
    )
    .expect("add managed rtk block");
    upsert_managed_block(
        &path,
        "claude_code",
        "export ANTHROPIC_BASE_URL=http://127.0.0.1:6767",
    )
    .expect("add claude block");

    remove_managed_block(&path, "claude_code").expect("remove claude block");
    remove_managed_block(&path, "managed_rtk").expect("remove managed rtk block");

    let final_content = fs::read_to_string(&path).expect("read round-tripped zshrc");
    assert_eq!(final_content, original);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn updating_one_managed_block_does_not_touch_other_blocks_or_user_content() {
    let root = unique_temp_dir("headroom-multi-block-update");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join(".zprofile");
    let original = r#"eval "$(/opt/homebrew/bin/brew shellenv)"

# >>> ai-switchboard:managed_rtk >>>
export PATH="/old/headroom/bin:$PATH"
# <<< ai-switchboard:managed_rtk <<<

# >>> ai-switchboard:claude_code >>>
export ANTHROPIC_BASE_URL=http://127.0.0.1:6767
# <<< ai-switchboard:claude_code <<<

eval "$(/opt/homebrew/bin/rbenv init - zsh)"
"#;
    fs::write(&path, original).expect("write zprofile");

    upsert_managed_block(
        &path,
        "managed_rtk",
        "export PATH=\"/new/headroom/bin:$PATH\"",
    )
    .expect("update managed rtk block");

    let updated = fs::read_to_string(&path).expect("read updated zprofile");
    assert!(updated.contains("eval \"$(/opt/homebrew/bin/brew shellenv)\""));
    assert!(updated.contains("eval \"$(/opt/homebrew/bin/rbenv init - zsh)\""));
    assert!(updated.contains("export PATH=\"/new/headroom/bin:$PATH\""));
    assert!(updated.contains("export ANTHROPIC_BASE_URL=http://127.0.0.1:6767"));
    assert_eq!(
        updated
            .matches("# >>> ai-switchboard:managed_rtk >>>")
            .count(),
        1
    );
    assert_eq!(
        updated
            .matches("# >>> ai-switchboard:claude_code >>>")
            .count(),
        1
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn removing_one_managed_block_leaves_other_managed_blocks_and_user_content() {
    let root = unique_temp_dir("headroom-remove-single-block");
    fs::create_dir_all(&root).expect("create root");
    let path = root.join(".zshrc");
    fs::write(
        &path,
        r#"export NVM_DIR="$HOME/.nvm"
[ -s "$NVM_DIR/nvm.sh" ] && \. "$NVM_DIR/nvm.sh"

# >>> ai-switchboard:managed_rtk >>>
export PATH="/tmp/headroom/bin:$PATH"
# <<< ai-switchboard:managed_rtk <<<

# >>> ai-switchboard:claude_code >>>
export ANTHROPIC_BASE_URL=http://127.0.0.1:6767
# <<< ai-switchboard:claude_code <<<
"#,
    )
    .expect("write zshrc");

    remove_managed_block(&path, "claude_code").expect("remove claude block");

    let updated = fs::read_to_string(&path).expect("read cleaned zshrc");
    assert!(updated.contains("export NVM_DIR=\"$HOME/.nvm\""));
    assert!(updated.contains("[ -s \"$NVM_DIR/nvm.sh\" ] && \\. \"$NVM_DIR/nvm.sh\""));
    assert!(updated.contains("# >>> ai-switchboard:managed_rtk >>>"));
    assert!(updated.contains("export PATH=\"/tmp/headroom/bin:$PATH\""));
    assert!(!updated.contains("# >>> ai-switchboard:claude_code >>>"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn strip_hook_returns_false_when_file_missing() {
    let root = unique_temp_dir("headroom-strip-missing");
    let settings = root.join("does-not-exist.json");
    let changed = strip_headroom_hook_from_settings(&settings).expect("strip should succeed");
    assert!(!changed, "missing file should report no change");
    assert!(!settings.exists(), "should not create the file");
}

#[test]
fn strip_hook_removes_headroom_entry_and_leaves_other_entries() {
    let root = unique_temp_dir("headroom-strip-mixed");
    fs::create_dir_all(&root).expect("create root");
    let settings = root.join("settings.json");
    let content = json!({
        "env": { "SOME_KEY": "keep-me" },
        "hooks": {
            "PreToolUse": [
                {
                    "matcher": "Bash",
                    "hooks": [
                        { "type": "command", "command": "/other/tool/script.sh" }
                    ]
                },
                {
                    "matcher": "Bash",
                    "hooks": [
                        {
                            "type": "command",
                            "command": "/Users/test/.claude/hooks/headroom-rtk-rewrite.sh"
                        }
                    ]
                }
            ]
        }
    });
    fs::write(&settings, serde_json::to_string_pretty(&content).unwrap()).expect("write settings");

    let changed = strip_headroom_hook_from_settings(&settings).expect("strip should succeed");
    assert!(changed, "should report change");

    let raw = fs::read_to_string(&settings).expect("read settings");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse settings");
    let entries = parsed
        .get("hooks")
        .and_then(|v| v.get("PreToolUse"))
        .and_then(|v| v.as_array())
        .expect("PreToolUse preserved");
    assert_eq!(entries.len(), 1, "only the non-headroom entry remains");
    assert!(
        entry_contains_hook(&entries[0], "other/tool/script.sh"),
        "unrelated entry preserved"
    );
    assert_eq!(
        parsed.get("env").and_then(|v| v.get("SOME_KEY")),
        Some(&json!("keep-me")),
        "unrelated top-level keys untouched"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn strip_hook_drops_empty_pre_tool_use_and_hooks_keys() {
    let root = unique_temp_dir("headroom-strip-empty");
    fs::create_dir_all(&root).expect("create root");
    let settings = root.join("settings.json");
    let content = json!({
        "hooks": {
            "PreToolUse": [
                {
                    "matcher": "Bash",
                    "hooks": [
                        {
                            "type": "command",
                            "command": "/path/to/headroom-rtk-rewrite.sh"
                        }
                    ]
                }
            ]
        }
    });
    fs::write(&settings, serde_json::to_string_pretty(&content).unwrap()).expect("write settings");

    let changed = strip_headroom_hook_from_settings(&settings).expect("strip should succeed");
    assert!(changed);

    let raw = fs::read_to_string(&settings).expect("read settings");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse settings");
    assert!(
        parsed.get("hooks").is_none(),
        "empty hooks object should be removed, got {parsed}"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn strip_hook_leaves_file_untouched_when_no_headroom_entry_present() {
    let root = unique_temp_dir("headroom-strip-noop");
    fs::create_dir_all(&root).expect("create root");
    let settings = root.join("settings.json");
    let original = serde_json::to_string_pretty(&json!({
        "hooks": {
            "PreToolUse": [
                {
                    "matcher": "Bash",
                    "hooks": [
                        { "type": "command", "command": "/unrelated.sh" }
                    ]
                }
            ]
        }
    }))
    .unwrap();
    fs::write(&settings, &original).expect("write settings");

    let changed = strip_headroom_hook_from_settings(&settings).expect("strip should succeed");
    assert!(!changed, "should report no change");

    let after = fs::read_to_string(&settings).expect("read settings");
    assert_eq!(after, original, "file should be byte-identical");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn strip_hook_tolerates_empty_file() {
    let root = unique_temp_dir("headroom-strip-empty-file");
    fs::create_dir_all(&root).expect("create root");
    let settings = root.join("settings.json");
    fs::write(&settings, "").expect("write empty file");

    let changed = strip_headroom_hook_from_settings(&settings).expect("strip should succeed");
    assert!(!changed, "empty file should report no change");

    let _ = fs::remove_dir_all(root);
}
