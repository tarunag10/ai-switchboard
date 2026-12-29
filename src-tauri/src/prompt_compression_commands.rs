//! Tauri commands for SB-Compress: Switchboard's local, token-aware prompt
//! compression engine (distinct from Headroom's runtime compression profiles).

use switchboard_core::prompt_compression::{
    self, CompressionEngineInfo, CompressionOptions, CompressionResult,
};

#[tauri::command]
pub fn compress_text(text: String, options: CompressionOptions) -> Result<String, String> {
    let result = compress_prompt_local(&text, options);
    serde_json::to_string(&result)
        .map_err(|error| format!("compression result encode failed: {error}"))
}

#[tauri::command]
pub fn estimate_switchboard_tokens(text: String) -> u64 {
    prompt_compression::estimate_tokens(&text)
}

#[tauri::command]
pub fn get_compression_engine_info() -> CompressionEngineInfo {
    prompt_compression::engine_info()
}

fn compress_prompt_local(text: &str, options: CompressionOptions) -> CompressionResult {
    prompt_compression::compress_prompt(text, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use switchboard_core::prompt_compression::CompressionMode;

    #[test]
    fn compress_text_returns_parseable_result_json() {
        let json = compress_text(
            "Filler sentence one. Call loadUserProfile on port 8080. Filler two.".to_string(),
            CompressionOptions {
                mode: CompressionMode::Balanced,
                token_budget: Some(30),
                keep_phrases: vec!["loadUserProfile".to_string()],
            },
        )
        .expect("compress");
        let result: CompressionResult = serde_json::from_str(&json).expect("parse");
        assert!(result.compressed_text.contains("8080"));
        assert!(result.verification.anchors_preserved);
        assert!(result.verification.numbers_preserved);
        assert_eq!(result.confidence, "estimated");
    }

    #[test]
    fn compress_text_accepts_camel_case_options_from_frontend() {
        let options: CompressionOptions = serde_json::from_str(
            r#"{"mode":"aggressive","tokenBudget":64,"keepPhrases":["important detail"]}"#,
        )
        .expect("options");
        assert_eq!(options.mode, CompressionMode::Aggressive);
        assert_eq!(options.token_budget, Some(64));
        assert_eq!(options.keep_phrases, vec!["important detail".to_string()]);
        let json = compress_text("Plain sentence only.".to_string(), options).expect("compress");
        let result: CompressionResult = serde_json::from_str(&json).expect("parse");
        assert!(result.estimated_tokens_after <= result.estimated_tokens_before);
    }

    #[test]
    fn estimate_command_matches_core_estimator() {
        let text = "Estimate these tokens consistently.";
        assert_eq!(
            estimate_switchboard_tokens(text.to_string()),
            prompt_compression::estimate_tokens(text)
        );
        assert_eq!(estimate_switchboard_tokens(String::new()), 0);
    }

    #[test]
    fn engine_info_command_exposes_modes_and_passes() {
        let info = get_compression_engine_info();
        assert_eq!(info.engine, "SB-Compress");
        assert_eq!(info.modes, vec!["lossless", "balanced", "aggressive"]);
        assert!(info.passes.contains(&"alias_table".to_string()));
    }

    #[test]
    fn empty_text_is_handled_without_error() {
        let json = compress_text(String::new(), CompressionOptions::default()).expect("compress");
        let result: CompressionResult = serde_json::from_str(&json).expect("parse");
        assert_eq!(result.compressed_text, "");
        assert_eq!(result.estimated_token_savings_percent, None);
    }
}
