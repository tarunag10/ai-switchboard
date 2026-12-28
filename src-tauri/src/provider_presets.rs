//! Built-in provider preset catalogue (inspired by cc-switch/OpenRouter
//! preset libraries). Data only: presets describe base URLs, env var names,
//! and model hints. They never read or write credentials or client config; the
//! existing managed-config preview/apply/rollback pipeline remains the only
//! writer for provider settings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderPreset {
    pub id: String,
    pub name: String,
    /// Protocol family the endpoint speaks: `anthropic_messages`, `openai_chat`,
    /// `openai_responses`, or `gemini`.
    pub protocols: Vec<String>,
    pub base_url: String,
    /// Environment variable name that conventionally carries this provider's
    /// API key. Never a key value.
    pub api_key_env: String,
    pub default_model: String,
    pub alternate_models: Vec<String>,
    pub local_only: bool,
    pub docs_url: String,
    pub notes: String,
}

fn preset(
    id: &str,
    name: &str,
    protocols: &[&str],
    base_url: &str,
    api_key_env: &str,
    default_model: &str,
    alternate_models: &[&str],
    local_only: bool,
    docs_url: &str,
    notes: &str,
) -> ProviderPreset {
    ProviderPreset {
        id: id.to_string(),
        name: name.to_string(),
        protocols: protocols.iter().map(|p| p.to_string()).collect(),
        base_url: base_url.to_string(),
        api_key_env: api_key_env.to_string(),
        default_model: default_model.to_string(),
        alternate_models: alternate_models.iter().map(|m| m.to_string()).collect(),
        local_only,
        docs_url: docs_url.to_string(),
        notes: notes.to_string(),
    }
}

/// Curated, offline catalogue of provider presets. Loopback entries are the
/// only ones marked `local_only`.
pub(crate) fn builtin_provider_presets() -> Vec<ProviderPreset> {
    vec![
        preset(
            "anthropic",
            "Anthropic",
            &["anthropic_messages"],
            "https://api.anthropic.com",
            "ANTHROPIC_API_KEY",
            "claude-sonnet-4-5",
            &["claude-opus-4-1", "claude-haiku-4-5"],
            false,
            "https://docs.anthropic.com",
            "Direct Anthropic Messages API. Switchboard's Headroom proxy normally sits in front of this endpoint.",
        ),
        preset(
            "openai",
            "OpenAI",
            &["openai_responses", "openai_chat"],
            "https://api.openai.com/v1",
            "OPENAI_API_KEY",
            "gpt-5-codex",
            &["gpt-5", "gpt-5-mini"],
            false,
            "https://platform.openai.com/docs",
            "Direct OpenAI Responses/Chat API, used for Codex-family clients.",
        ),
        preset(
            "openrouter",
            "OpenRouter",
            &["openai_chat", "anthropic_messages"],
            "https://openrouter.ai/api/v1",
            "OPENROUTER_API_KEY",
            "anthropic/claude-sonnet-4.5",
            &["openai/gpt-5", "google/gemini-2.5-pro"],
            false,
            "https://openrouter.ai/docs",
            "Aggregator with per-model routing; set provider order in the OpenRouter dashboard.",
        ),
        preset(
            "deepseek",
            "DeepSeek",
            &["openai_chat"],
            "https://api.deepseek.com/v1",
            "DEEPSEEK_API_KEY",
            "deepseek-chat",
            &["deepseek-reasoner"],
            false,
            "https://api-docs.deepseek.com",
            "OpenAI-compatible chat completions endpoint.",
        ),
        preset(
            "moonshot",
            "Moonshot (Kimi)",
            &["openai_chat"],
            "https://api.moonshot.ai/v1",
            "MOONSHOT_API_KEY",
            "kimi-k2-0905-preview",
            &["kimi-k2-turbo-preview"],
            false,
            "https://platform.moonshot.ai/docs",
            "OpenAI-compatible endpoint with long-context models.",
        ),
        preset(
            "ollama",
            "Ollama (local)",
            &["openai_chat"],
            "http://127.0.0.1:11434/v1",
            "OLLAMA_API_KEY",
            "qwen3-coder:30b",
            &["gpt-oss:20b", "llama3.3:70b"],
            true,
            "https://ollama.com/blog/openai-compatibility",
            "Loopback OpenAI-compatible server; the API key value is ignored by Ollama.",
        ),
        preset(
            "vllm",
            "vLLM (local)",
            &["openai_chat", "openai_responses"],
            "http://127.0.0.1:8000/v1",
            "VLLM_API_KEY",
            "Qwen/Qwen3-Coder-30B-A3B-Instruct",
            &["meta-llama/Llama-3.3-70B-Instruct"],
            true,
            "https://docs.vllm.ai",
            "Loopback OpenAI-compatible inference server; pass `--api-key` to require a bearer token.",
        ),
        preset(
            "llama_cpp",
            "llama.cpp server (local)",
            &["openai_chat"],
            "http://127.0.0.1:8080/v1",
            "LLAMA_CPP_API_KEY",
            "local-model",
            &[],
            true,
            "https://github.com/ggml-org/llama.cpp/tree/master/tools/server",
            "Loopback llama-server; model name is whatever the server was started with.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalogue_ids_are_unique_and_well_formed() {
        let presets = builtin_provider_presets();
        assert!(presets.len() >= 8);
        let mut ids = BTreeSet::new();
        for preset in &presets {
            assert!(ids.insert(preset.id.clone()), "duplicate id {}", preset.id);
            assert!(!preset.name.is_empty());
            assert!(!preset.default_model.is_empty());
            assert!(!preset.protocols.is_empty());
            assert!(!preset.api_key_env.is_empty());
            assert!(
                preset.docs_url.starts_with("https://"),
                "docs url for {}",
                preset.id
            );
        }
    }

    #[test]
    fn only_loopback_presets_are_marked_local_only() {
        for preset in builtin_provider_presets() {
            let loopback = preset.base_url.starts_with("http://127.0.0.1:")
                || preset.base_url.starts_with("http://localhost:");
            assert_eq!(
                preset.local_only, loopback,
                "local_only flag mismatch for {}",
                preset.id
            );
            if !loopback {
                assert!(
                    preset.base_url.starts_with("https://"),
                    "remote preset {} must use https",
                    preset.id
                );
            }
        }
    }
}
