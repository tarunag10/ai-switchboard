//! SB-Compress: Switchboard's local, token-aware prompt compression engine.
//!
//! Pipeline: lossless JSON minification, whitespace normalization, repeated
//! line folding, anchor-guarded extractive sentence selection, and an optional
//! reversible identifier alias table. Every pass is deterministic, offline and
//! verified against the anchor set extracted from the original text so model
//! answers keep their numbers, identifiers, code, URLs and quoted literals.

pub mod anchors;
pub mod passes;
#[cfg(test)]
mod tests;
pub mod tokens;

use serde::{Deserialize, Serialize};

pub use tokens::estimate_tokens;

pub const ENGINE_NAME: &str = "SB-Compress";
pub const ENGINE_VERSION: &str = "1.0.0";
pub const PASS_NAMES: &[&str] = &[
    "json_minify",
    "whitespace_normalize",
    "log_fold",
    "alias_table",
    "extractive_anchor_guard",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionMode {
    Lossless,
    Balanced,
    Aggressive,
}

impl Default for CompressionMode {
    fn default() -> Self {
        Self::Balanced
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressionOptions {
    #[serde(default)]
    pub mode: CompressionMode,
    #[serde(default)]
    pub token_budget: Option<u64>,
    #[serde(default)]
    pub keep_phrases: Vec<String>,
}

impl Default for CompressionOptions {
    fn default() -> Self {
        Self {
            mode: CompressionMode::Balanced,
            token_budget: None,
            keep_phrases: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressionVerification {
    pub anchors_preserved: bool,
    pub json_valid: Option<bool>,
    pub numbers_preserved: bool,
    pub identifiers_preserved: bool,
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressionResult {
    pub mode: CompressionMode,
    pub compressed_text: String,
    pub original_chars: u64,
    pub compressed_chars: u64,
    pub original_bytes: u64,
    pub compressed_bytes: u64,
    pub estimated_tokens_before: u64,
    pub estimated_tokens_after: u64,
    pub estimated_token_savings_percent: Option<f64>,
    pub passes_applied: Vec<String>,
    pub omitted_sentences: u64,
    pub verification: CompressionVerification,
    pub legend: Option<String>,
    pub confidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressionEngineInfo {
    pub engine: String,
    pub version: String,
    pub modes: Vec<String>,
    pub passes: Vec<String>,
}

pub fn engine_info() -> CompressionEngineInfo {
    CompressionEngineInfo {
        engine: ENGINE_NAME.to_string(),
        version: ENGINE_VERSION.to_string(),
        modes: vec![
            "lossless".to_string(),
            "balanced".to_string(),
            "aggressive".to_string(),
        ],
        passes: PASS_NAMES.iter().map(|p| p.to_string()).collect(),
    }
}

fn empty_result(text: &str, mode: CompressionMode) -> CompressionResult {
    CompressionResult {
        mode,
        compressed_text: String::new(),
        original_chars: text.chars().count() as u64,
        compressed_chars: 0,
        original_bytes: text.len() as u64,
        compressed_bytes: 0,
        estimated_tokens_before: 0,
        estimated_tokens_after: 0,
        estimated_token_savings_percent: None,
        passes_applied: Vec::new(),
        omitted_sentences: 0,
        verification: CompressionVerification {
            anchors_preserved: true,
            json_valid: None,
            numbers_preserved: true,
            identifiers_preserved: true,
            checks: vec!["input:empty".to_string()],
        },
        legend: None,
        confidence: "estimated".to_string(),
    }
}

fn savings_percent(before: u64, after: u64) -> Option<f64> {
    if before == 0 {
        return None;
    }
    let pct = ((before.saturating_sub(after)) as f64 / before as f64) * 100.0;
    Some((pct.clamp(0.0, 100.0) * 10.0).round() / 10.0)
}

fn prose_ratio(mode: CompressionMode) -> f64 {
    match mode {
        CompressionMode::Lossless => 1.0,
        CompressionMode::Balanced => 0.72,
        CompressionMode::Aggressive => 0.45,
    }
}

enum Block {
    Prose(String),
    Code(String),
}

fn split_blocks(text: &str) -> Vec<Block> {
    let ranges = anchors::fenced_ranges(text);
    let mut blocks = Vec::new();
    let mut cursor = 0usize;
    for (start, end) in ranges {
        if start > cursor {
            blocks.push(Block::Prose(text[cursor..start].to_string()));
        }
        blocks.push(Block::Code(text[start..end].to_string()));
        cursor = end;
    }
    if cursor < text.len() {
        blocks.push(Block::Prose(text[cursor..].to_string()));
    }
    blocks
}

/// Runs the SB-Compress pipeline over `text` and returns the compressed text
/// with verification evidence and estimated token statistics.
pub fn compress_prompt(text: &str, options: CompressionOptions) -> CompressionResult {
    let mode = options.mode;
    if text.trim().is_empty() {
        return empty_result(text, mode);
    }
    let original_tokens = estimate_tokens(text);
    let mut passes_applied: Vec<String> = Vec::new();
    let mut json_valid: Option<bool> = None;

    // Whole-document JSON: lossless semantic minification.
    if let Some(minified) = try_minify_json(text) {
        let compressed = minified;
        passes_applied.push("json_minify".to_string());
        json_valid = Some(true);
        let verification = verify(text, &compressed, &[], &options, json_valid, None);
        let after_tokens = estimate_tokens(&compressed);
        return CompressionResult {
            mode,
            compressed_text: compressed.clone(),
            original_chars: text.chars().count() as u64,
            compressed_chars: compressed.chars().count() as u64,
            original_bytes: text.len() as u64,
            compressed_bytes: compressed.len() as u64,
            estimated_tokens_before: original_tokens,
            estimated_tokens_after: after_tokens,
            estimated_token_savings_percent: savings_percent(original_tokens, after_tokens),
            passes_applied,
            omitted_sentences: 0,
            verification,
            legend: None,
            confidence: "estimated".to_string(),
        };
    }

    let mut blocks = split_blocks(text);
    let keep_lower: Vec<String> = options
        .keep_phrases
        .iter()
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect();

    // Pass 1: whitespace normalization (+ inline space collapse).
    let mut whitespace_changed = false;
    for block in blocks.iter_mut() {
        if let Block::Prose(prose) = block {
            let normalized = passes::normalize_whitespace(prose, mode != CompressionMode::Lossless);
            if normalized != *prose {
                whitespace_changed = true;
                *prose = normalized;
            }
        }
    }
    if whitespace_changed {
        passes_applied.push("whitespace_normalize".to_string());
    }

    // Pass 2: repeated-line folding (balanced/aggressive).
    if mode != CompressionMode::Lossless {
        let mut folded_any = false;
        for block in blocks.iter_mut() {
            if let Block::Prose(prose) = block {
                let (folded, removed) = passes::fold_repeated_lines(prose);
                if removed > 0 {
                    *prose = folded;
                    folded_any = true;
                }
            }
        }
        if folded_any {
            passes_applied.push("log_fold".to_string());
        }
    }

    // Pass 3: anchor-guarded extractive selection (balanced/aggressive).
    let mut omitted_total = 0u64;
    if mode != CompressionMode::Lossless {
        let prose_tokens: u64 = blocks
            .iter()
            .filter_map(|block| match block {
                Block::Prose(prose) => Some(estimate_tokens(prose)),
                Block::Code(_) => None,
            })
            .sum();
        let target_total = options
            .token_budget
            .unwrap_or_else(|| ((original_tokens as f64) * prose_ratio(mode)).round() as u64);
        let ratio = if prose_tokens == 0 {
            1.0
        } else {
            (target_total as f64 / prose_tokens as f64).min(1.0)
        };
        let mut extractive_used = false;
        let mut remaining_budget = target_total;
        let explicit_budget = options.token_budget.is_some();
        for block in blocks.iter_mut() {
            if let Block::Prose(prose) = block {
                if prose.trim().is_empty() {
                    continue;
                }
                let block_tokens = estimate_tokens(prose);
                let block_budget = if explicit_budget {
                    remaining_budget
                } else {
                    ((block_tokens as f64) * ratio).round() as u64
                };
                let sentences = passes::build_sentences(prose, &keep_lower, estimate_tokens);
                let mandatory_tokens: u64 = sentences
                    .iter()
                    .filter(|s| s.mandatory)
                    .map(|s| s.tokens)
                    .sum();
                let budget = if explicit_budget {
                    block_budget
                } else {
                    block_budget.max(mandatory_tokens)
                };
                let (selected, omitted) = passes::select_sentences(sentences, budget);
                if omitted > 0 && budget < block_tokens {
                    extractive_used = true;
                    omitted_total += omitted;
                }
                if explicit_budget {
                    remaining_budget =
                        remaining_budget.saturating_sub(block_tokens.min(remaining_budget));
                }
                if !selected.is_empty() {
                    *prose = selected;
                }
            }
        }
        if extractive_used {
            passes_applied.push("extractive_anchor_guard".to_string());
        }
    }

    let mut compressed = rebuild(&blocks);

    // Pass 4: reversible alias table for aggressive mode (prose only).
    let mut legend: Vec<(String, String)> = Vec::new();
    if mode == CompressionMode::Aggressive {
        let (protected, code_blocks) = protect_code_blocks(&compressed);
        let (aliased, entries) = passes::alias_repeated_identifiers(&protected, 10, 3);
        if !entries.is_empty() {
            let legend_text = passes::legend_line(&entries).unwrap_or_default();
            let candidate = if legend_text.is_empty() {
                restore_code_blocks(&aliased, &code_blocks)
            } else {
                format!(
                    "{legend_text}\n\n{}",
                    restore_code_blocks(&aliased, &code_blocks)
                )
            };
            if estimate_tokens(&candidate) < estimate_tokens(&compressed) {
                compressed = candidate;
                legend = entries;
                passes_applied.push("alias_table".to_string());
            }
        }
    }

    // Never expand the token footprint; fall back to the original when a pass
    // (e.g. an omission marker on tiny inputs) would be counter-productive.
    if estimate_tokens(&compressed) > original_tokens {
        compressed = text.to_string();
        legend.clear();
        omitted_total = 0;
        passes_applied.clear();
    }

    let legend_text = passes::legend_line(&legend);
    let after_tokens = estimate_tokens(&compressed);
    let verification = verify(
        text,
        &compressed,
        &legend,
        &options,
        json_valid,
        legend_text.as_deref(),
    );
    CompressionResult {
        mode,
        original_chars: text.chars().count() as u64,
        compressed_chars: compressed.chars().count() as u64,
        original_bytes: text.len() as u64,
        compressed_bytes: compressed.len() as u64,
        estimated_tokens_before: original_tokens,
        estimated_tokens_after: after_tokens,
        estimated_token_savings_percent: savings_percent(original_tokens, after_tokens),
        passes_applied,
        omitted_sentences: omitted_total,
        verification,
        legend: legend_text,
        compressed_text: compressed,
        confidence: "estimated".to_string(),
    }
}

fn rebuild(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut prev_was_code = false;
    for block in blocks {
        match block {
            Block::Prose(prose) => {
                if prose.is_empty() {
                    continue;
                }
                if prev_was_code && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(prose);
                prev_was_code = false;
            }
            Block::Code(code) => {
                let trimmed = code.trim_start();
                let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
                if is_fence && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(code);
                prev_was_code = true;
            }
        }
    }
    out
}

fn try_minify_json(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    serde_json::to_string(&value).ok()
}

fn protect_code_blocks(text: &str) -> (String, Vec<(String, String)>) {
    let ranges = anchors::fenced_ranges(text);
    if ranges.is_empty() {
        return (text.to_string(), Vec::new());
    }
    let mut protected = String::new();
    let mut blocks = Vec::new();
    let mut cursor = 0usize;
    for (index, (start, end)) in ranges.into_iter().enumerate() {
        protected.push_str(&text[cursor..start]);
        let sentinel = format!("\u{E000}C{index}\u{E001}");
        blocks.push((sentinel.clone(), text[start..end].to_string()));
        protected.push_str(&sentinel);
        cursor = end;
    }
    protected.push_str(&text[cursor..]);
    (protected, blocks)
}

fn restore_code_blocks(text: &str, blocks: &[(String, String)]) -> String {
    let mut restored = text.to_string();
    for (sentinel, code) in blocks {
        restored = restored.replace(sentinel.as_str(), code.as_str());
    }
    restored
}

fn verify(
    original: &str,
    compressed: &str,
    legend: &[(String, String)],
    options: &CompressionOptions,
    json_valid: Option<bool>,
    _legend_text: Option<&str>,
) -> CompressionVerification {
    let anchors = anchors::extract_anchors(original);
    let restored = passes::expand_aliases(compressed, legend);
    let code_ok = anchors
        .code_blocks
        .iter()
        .all(|block| compressed.contains(block.as_str()));
    let urls_ok = anchors
        .urls
        .iter()
        .all(|url| compressed.contains(url.as_str()));
    let quoted_ok = anchors
        .quoted
        .iter()
        .all(|quote| compressed.contains(quote.as_str()));
    let numbers_ok = anchors
        .numbers
        .iter()
        .all(|number| compressed.contains(number.as_str()));
    let identifiers_ok = anchors
        .identifiers
        .iter()
        .all(|identifier| restored.contains(identifier.as_str()));
    let keep_ok = options.keep_phrases.iter().all(|phrase| {
        let phrase = phrase.trim().to_ascii_lowercase();
        phrase.is_empty()
            || !original.to_ascii_lowercase().contains(&phrase)
            || restored.to_ascii_lowercase().contains(&phrase)
    });
    let anchors_preserved = code_ok && urls_ok && quoted_ok && keep_ok;
    let mut checks = Vec::new();
    checks.push(format!(
        "code_blocks:{}",
        if code_ok { "preserved" } else { "missing" }
    ));
    checks.push(format!(
        "urls:{}",
        if urls_ok { "preserved" } else { "missing" }
    ));
    checks.push(format!(
        "quoted_literals:{}",
        if quoted_ok { "preserved" } else { "missing" }
    ));
    checks.push(format!(
        "keep_phrases:{}",
        if keep_ok { "preserved" } else { "missing" }
    ));
    checks.push(format!(
        "numbers:{}",
        if numbers_ok { "preserved" } else { "missing" }
    ));
    checks.push(format!(
        "identifiers:{}",
        if identifiers_ok {
            "preserved"
        } else {
            "missing"
        }
    ));
    checks.push(match json_valid {
        Some(true) => "json:valid".to_string(),
        Some(false) => "json:invalid".to_string(),
        None => "json:not_checked".to_string(),
    });
    checks.push(if legend.is_empty() {
        "alias_table:not_applied".to_string()
    } else {
        "alias_table:reversible".to_string()
    });
    CompressionVerification {
        anchors_preserved,
        json_valid,
        numbers_preserved: numbers_ok,
        identifiers_preserved: identifiers_ok,
        checks,
    }
}
