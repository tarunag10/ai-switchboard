//! SB-Compress: conservative, offline prompt compression.
//!
//! Arbitrary prompt text is not safely classifiable as expendable. All modes
//! therefore preserve it byte-for-byte; a complete, valid JSON object/array
//! may lose only JSON whitespace outside string literals. No heuristic
//! sentence selection, aliasing or log folding is allowed on the prompt path.
//! The legacy mechanical passes remain available as non-authoritative helpers.

pub mod anchors;
pub mod diagnostic_runs;
pub mod passes;
#[cfg(test)]
mod tests;
pub mod tokens;

use serde::{Deserialize, Serialize};

pub use tokens::estimate_tokens;

pub const ENGINE_NAME: &str = "SB-Compress";
pub const ENGINE_VERSION: &str = "2.0.0";
pub const PASS_NAMES: &[&str] = &["json_minify"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionMode {
    #[default]
    Lossless,
    // Wire-compatible historical mode names. They cannot relax preservation.
    Balanced,
    Aggressive,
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
            mode: CompressionMode::Lossless,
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

impl CompressionResult {
    /// Admission decision for a trusted local engine result. Do not use this
    /// to authenticate arbitrary, externally supplied result JSON.
    pub fn is_admitted(&self) -> bool {
        let v = &self.verification;
        let has = |label: &str| v.checks.iter().any(|check| check == label);
        let exact = has("preservation:byte_identical")
            && self.original_bytes == self.compressed_bytes
            && self.passes_applied.is_empty();
        let json = has("preservation:json_lexemes_identical")
            && v.json_valid == Some(true)
            && self.passes_applied == ["json_minify"];
        v.anchors_preserved
            && v.numbers_preserved
            && v.identifiers_preserved
            && v.json_valid != Some(false)
            && self.omitted_sentences == 0
            && self.legend.is_none()
            && self.compressed_bytes <= self.original_bytes
            && self.estimated_tokens_after <= self.estimated_tokens_before
            && (exact || json)
            && !has("preservation:unverified")
            && !has("budget:exceeded")
            && (has("budget:met") || has("budget:not_requested"))
    }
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

fn savings_percent(before: u64, after: u64) -> Option<f64> {
    if before == 0 {
        return None;
    }
    let pct = (before.saturating_sub(after) as f64 / before as f64) * 100.0;
    Some((pct.clamp(0.0, 100.0) * 10.0).round() / 10.0)
}

/// A valid whole JSON object or array, not merely JSON-looking mixed prose.
fn whole_json(text: &str) -> Option<serde_json::Value> {
    let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
    if value.is_object() || value.is_array() {
        Some(value)
    } else {
        None
    }
}

fn json_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t')
}

/// Only remove JSON grammar whitespace, never reserialize a parsed value.
/// In particular, preserve number spellings, escaping, duplicate keys, key
/// order, string contents and Unicode bytes.
fn minify_json_lexically(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if in_string {
            result.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
            result.push(ch);
        } else if !matches!(ch, ' ' | '\n' | '\r' | '\t') {
            result.push(ch);
        }
    }
    result
}

/// Independent verifier: tokenize validated JSON into ordered raw lexeme
/// slices. Whitespace within a string, numbers, escapes and punctuation never
/// disappear. This does not depend on the minifier or on parsed map equality.
fn json_lexemes(text: &str) -> impl Iterator<Item = &[u8]> {
    let source = text.as_bytes();
    let mut index = 0;
    std::iter::from_fn(move || {
        while index < source.len() && json_whitespace(source[index]) {
            index += 1;
        }
        if index == source.len() {
            return None;
        }
        let start = index;
        let punctuation = |b| matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',');
        match source[index] {
            b'"' => {
                index += 1;
                while index < source.len() {
                    match source[index] {
                        b'\\' => index = (index + 2).min(source.len()),
                        b'"' => {
                            index += 1;
                            break;
                        }
                        _ => index += 1,
                    }
                }
            }
            b if punctuation(b) => index += 1,
            _ => {
                index += 1;
                while index < source.len()
                    && !json_whitespace(source[index])
                    && !punctuation(source[index])
                    && source[index] != b'"'
                {
                    index += 1;
                }
            }
        }
        Some(&source[start..index])
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proof {
    Exact,
    JsonLexemes,
    Unverified,
}

impl Proof {
    fn label(self) -> &'static str {
        match self {
            Self::Exact => "preservation:byte_identical",
            Self::JsonLexemes => "preservation:json_lexemes_identical",
            Self::Unverified => "preservation:unverified",
        }
    }
}

/// This proof deliberately does not claim equivalence of model responses.
/// It establishes only exact source bytes or exact ordered JSON lexical units.
fn prove(original: &str, candidate: &str, original_json: Option<&serde_json::Value>) -> Proof {
    if original == candidate {
        return Proof::Exact;
    }
    if let Some(expected) = original_json {
        if whole_json(candidate).as_ref() == Some(expected)
            && json_lexemes(original).eq(json_lexemes(candidate))
        {
            return Proof::JsonLexemes;
        }
    }
    Proof::Unverified
}

fn verify(
    original: &str,
    candidate: &str,
    options: &CompressionOptions,
    original_json: Option<&serde_json::Value>,
) -> CompressionVerification {
    let proof = prove(original, candidate, original_json);
    let content_ok = proof != Proof::Unverified;
    // Keep phrases are case-insensitive as in v1. Do not normalize internal
    // whitespace: a phrase crossing a line or JSON formatting remains exact.
    let original_lower = if options.keep_phrases.is_empty() {
        String::new()
    } else {
        original.to_ascii_lowercase()
    };
    let candidate_lower = if options.keep_phrases.is_empty() {
        String::new()
    } else {
        candidate.to_ascii_lowercase()
    };
    let mut absent = false;
    let mut missing = false;
    for phrase in &options.keep_phrases {
        let phrase = phrase.trim().to_ascii_lowercase();
        if phrase.is_empty() {
            continue;
        }
        if !original_lower.contains(&phrase) {
            absent = true;
        } else if !candidate_lower.contains(&phrase) {
            missing = true;
        }
    }
    let keep_ok = !absent && !missing;
    // The stronger ordered lexical/byte proof subsumes presence-only anchor
    // checks, including multiplicity, ordering and protected literals.
    let json_valid = original_json.map(|_| whole_json(candidate).is_some());
    let keep_check = if absent {
        "keep_phrases:absent_in_input"
    } else if missing {
        "keep_phrases:missing"
    } else {
        "keep_phrases:preserved"
    };
    let preserved = if content_ok {
        "preserved"
    } else {
        "unverified"
    };
    let checks = vec![
        proof.label().to_string(),
        format!("code_blocks:{preserved}"),
        format!("urls:{preserved}"),
        format!("quoted_literals:{preserved}"),
        format!("critical_constraints:{preserved}"),
        format!("numbers:{preserved}"),
        format!("identifiers:{preserved}"),
        keep_check.to_string(),
        match json_valid {
            Some(true) => "json:valid",
            Some(false) => "json:invalid",
            None => "json:not_checked",
        }
        .to_string(),
        "alias_table:not_applied".to_string(),
        "task_meaning:not_evaluated".to_string(),
    ];
    CompressionVerification {
        anchors_preserved: content_ok && keep_ok,
        json_valid,
        numbers_preserved: content_ok,
        identifiers_preserved: content_ok,
        checks,
    }
}

/// Final admission gate shared by every mode. A failed candidate is never
/// returned, even if smaller. Metadata and checks describe the returned text,
/// not the discarded candidate. The budget is advisory, never a deletion rule.
fn finish_candidate(
    original: &str,
    mut candidate: String,
    options: CompressionOptions,
    original_json: Option<&serde_json::Value>,
) -> CompressionResult {
    let original_tokens = estimate_tokens(original);
    let mut verification = verify(original, &candidate, &options, original_json);
    let mut reason = None;
    if !verification.anchors_preserved
        || !verification.numbers_preserved
        || !verification.identifiers_preserved
        || verification.json_valid == Some(false)
    {
        reason = Some("fallback:preservation_requirements_unverified");
    } else if candidate.len() > original.len() || estimate_tokens(&candidate) > original_tokens {
        reason = Some("fallback:expansion");
    }
    if reason.is_some() {
        candidate = original.to_string();
        verification = verify(original, &candidate, &options, original_json);
    }
    if let Some(reason) = reason {
        verification.checks.push(reason.to_string());
    }
    if original_json.is_none() && options.mode != CompressionMode::Lossless {
        verification
            .checks
            .push("lossy_passes:disabled_for_unverified_context".to_string());
    }
    let after_tokens = estimate_tokens(&candidate);
    verification.checks.push(
        match options.token_budget {
            Some(budget) if after_tokens > budget => "budget:exceeded",
            Some(_) => "budget:met",
            None => "budget:not_requested",
        }
        .to_string(),
    );
    let passes_applied = if original != candidate {
        vec!["json_minify".to_string()]
    } else {
        Vec::new()
    };
    CompressionResult {
        mode: options.mode,
        original_chars: original.chars().count() as u64,
        compressed_chars: candidate.chars().count() as u64,
        original_bytes: original.len() as u64,
        compressed_bytes: candidate.len() as u64,
        estimated_tokens_before: original_tokens,
        estimated_tokens_after: after_tokens,
        estimated_token_savings_percent: savings_percent(original_tokens, after_tokens),
        passes_applied,
        omitted_sentences: 0,
        verification,
        legend: None,
        compressed_text: candidate,
        confidence: "estimated".to_string(),
    }
}

/// Compress only what can be verified structurally without inference.
/// Arbitrary prose, logs, legal clauses, code, and mixed-format content are
/// returned unchanged in all modes. Use the separate SBZ1 codec for reversible
/// storage/transport compression; never send the framed bytes as a prompt.
pub fn compress_prompt(text: &str, options: CompressionOptions) -> CompressionResult {
    let original_json = whole_json(text);
    let candidate = if original_json.is_some() {
        minify_json_lexically(text)
    } else {
        text.to_string()
    };
    finish_candidate(text, candidate, options, original_json.as_ref())
}
