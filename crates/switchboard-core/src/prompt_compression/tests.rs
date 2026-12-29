use super::*;

fn plain_opts(mode: CompressionMode) -> CompressionOptions {
    CompressionOptions {
        mode,
        token_budget: None,
        keep_phrases: Vec::new(),
    }
}

#[test]
fn empty_input_has_stable_shape() {
    let result = compress_prompt("   \n\t ", CompressionOptions::default());
    assert_eq!(result.compressed_text, "");
    assert_eq!(result.estimated_tokens_before, 0);
    assert_eq!(result.estimated_token_savings_percent, None);
    assert!(result.verification.anchors_preserved);
    assert_eq!(result.verification.checks, vec!["input:empty"]);
    assert_eq!(result.confidence, "estimated");
}

#[test]
fn tokens_module_unit_estimates_are_deterministic() {
    let text = "estimate tokens reliably for switchboard compression";
    assert_eq!(estimate_tokens(text), estimate_tokens(text));
    assert!(estimate_tokens(text) > 3);
}

#[test]
fn lossless_whitespace_pass_preserves_word_sequence() {
    let text = "  First   sentence here. \r\n\r\n\r\n\r\nSecond    line   with  spaces.  \n";
    let result = compress_prompt(text, plain_opts(CompressionMode::Lossless));
    let words_before: Vec<&str> = text.split_whitespace().collect();
    let words_after: Vec<&str> = result.compressed_text.split_whitespace().collect();
    assert_eq!(words_before, words_after);
    assert!(result
        .passes_applied
        .contains(&"whitespace_normalize".to_string()));
    assert!(result.estimated_tokens_after <= result.estimated_tokens_before);
    assert!(result.verification.anchors_preserved);
}

#[test]
fn lossless_compression_is_idempotent() {
    let text = "Alpha  beta. \r\n\r\n\r\nGamma   delta.  ";
    let first = compress_prompt(text, plain_opts(CompressionMode::Lossless));
    let second = compress_prompt(
        &first.compressed_text,
        plain_opts(CompressionMode::Lossless),
    );
    assert_eq!(first.compressed_text, second.compressed_text);
    assert_eq!(second.estimated_token_savings_percent, Some(0.0));
}

#[test]
fn json_documents_are_minified_semantically() {
    let json = "{\n  \"name\": \"userProfile\",\n  \"count\": 42,\n  \"items\": [1, 2, 3],\n  \"nested\": {\"active\": true}\n}";
    let result = compress_prompt(json, plain_opts(CompressionMode::Balanced));
    assert!(result.passes_applied.contains(&"json_minify".to_string()));
    assert_eq!(result.verification.json_valid, Some(true));
    assert!(result.verification.numbers_preserved);
    assert!(result.verification.identifiers_preserved);
    let before: serde_json::Value = serde_json::from_str(json).unwrap();
    let after: serde_json::Value = serde_json::from_str(&result.compressed_text).unwrap();
    assert_eq!(before, after);
    assert!(result.estimated_tokens_after < result.estimated_tokens_before);
    assert_eq!(result.omitted_sentences, 0);
}

#[test]
fn balanced_compression_drops_filler_but_keeps_anchors_and_keep_phrases() {
    let text = concat!(
        "This is a pleasant introductory filler sentence about many general things. ",
        "Call loadUserProfile from snake_case_handler on port 8080 at 09:30 with 12.5% headroom. ",
        "Another filler sentence elaborates vaguely on the previous general idea. ",
        "Visit https://example.com/docs?x=1 and read \"quoted literal\" carefully. ",
        "The release checklist must mention the migration step for all users. ",
        "A final filler sentence wraps up the discussion in a wordy way."
    );
    let options = CompressionOptions {
        mode: CompressionMode::Balanced,
        token_budget: Some(60),
        keep_phrases: vec!["release checklist".to_string()],
    };
    let result = compress_prompt(text, options);
    let compressed = &result.compressed_text;
    for anchor in [
        "loadUserProfile",
        "snake_case_handler",
        "8080",
        "09:30",
        "12.5%",
        "https://example.com/docs?x=1",
        "\"quoted literal\"",
        "release checklist",
    ] {
        assert!(
            compressed.contains(anchor),
            "missing {anchor} in: {compressed}"
        );
    }
    assert!(result.verification.anchors_preserved);
    assert!(result.verification.numbers_preserved);
    assert!(result.verification.identifiers_preserved);
    assert!(result.omitted_sentences > 0);
    assert!(result
        .passes_applied
        .contains(&"extractive_anchor_guard".to_string()));
    assert!(result.estimated_tokens_after < result.estimated_tokens_before);
    assert!(result
        .verification
        .checks
        .iter()
        .any(|c| c.starts_with("keep_phrases:preserved")));
}

#[test]
fn code_blocks_are_preserved_verbatim_through_all_modes() {
    let code = "```rust\nfn main() {\n    let total = 42;\n    let name = \"camelCaseValue\";\n    println!(\"{total} {name}\");\n}\n```";
    let text = format!(
        "Filler before the code block explains things loosely. Set value 42 here.\n{code}\nFiller after the block continues with more general remarks."
    );
    for mode in [
        CompressionMode::Lossless,
        CompressionMode::Balanced,
        CompressionMode::Aggressive,
    ] {
        let options = CompressionOptions {
            mode,
            token_budget: Some(25),
            keep_phrases: Vec::new(),
        };
        let result = compress_prompt(&text, options);
        assert!(
            result.compressed_text.contains(code),
            "code lost in {mode:?}"
        );
        assert!(result.verification.anchors_preserved);
        assert!(result.verification.numbers_preserved);
    }
}

#[test]
fn aggressive_alias_table_is_reversible_and_saves_tokens() {
    let text = "longIdentifierName longIdentifierName longIdentifierName longIdentifierName longIdentifierName longIdentifierName pads out a line with filler words and plenty of ordinary prose so the alias legend pays for itself.";
    let options = CompressionOptions {
        mode: CompressionMode::Aggressive,
        token_budget: Some(500),
        keep_phrases: Vec::new(),
    };
    let result = compress_prompt(text, options);
    assert!(result.passes_applied.contains(&"alias_table".to_string()));
    let legend = result.legend.as_ref().expect("legend");
    assert!(legend.contains("longIdentifierName"));
    assert!(result.verification.identifiers_preserved);
    assert!(result
        .verification
        .checks
        .iter()
        .any(|c| c == "alias_table:reversible"));
    assert!(result.estimated_tokens_after < result.estimated_tokens_before);
}

#[test]
fn repeated_log_lines_fold_and_reduce_tokens() {
    let mut text = String::new();
    for _ in 0..120 {
        text.push_str("processing request\n");
    }
    text.push_str("done\n");
    let result = compress_prompt(&text, plain_opts(CompressionMode::Balanced));
    assert!(result.passes_applied.contains(&"log_fold".to_string()));
    assert!(result.compressed_text.contains("[x120]"));
    assert!(result.estimated_tokens_after < result.estimated_tokens_before / 4);
    assert!(result.verification.anchors_preserved);
}

#[test]
fn huge_budget_keeps_every_sentence() {
    let text = "First plain sentence. Second plain sentence. Third plain sentence.";
    let options = CompressionOptions {
        mode: CompressionMode::Balanced,
        token_budget: Some(10_000),
        keep_phrases: Vec::new(),
    };
    let result = compress_prompt(text, options);
    assert_eq!(result.omitted_sentences, 0);
    assert!(result.compressed_text.contains("Third plain sentence"));
}

#[test]
fn result_never_grows_tokens_on_non_empty_input() {
    let text = "Tiny sentence.";
    for mode in [
        CompressionMode::Lossless,
        CompressionMode::Balanced,
        CompressionMode::Aggressive,
    ] {
        let options = CompressionOptions {
            mode,
            token_budget: Some(1),
            keep_phrases: vec!["missing phrase".to_string()],
        };
        let result = compress_prompt(text, options);
        assert!(!result.compressed_text.is_empty());
        assert!(result.estimated_tokens_after <= result.estimated_tokens_before);
    }
}

#[test]
fn result_serializes_with_camel_case_contract_keys() {
    let result = compress_prompt(
        "A sentence with loadUserProfile and 42.",
        plain_opts(CompressionMode::Balanced),
    );
    let json = serde_json::to_string(&result).expect("serialize");
    for key in [
        "compressedText",
        "originalChars",
        "compressedChars",
        "originalBytes",
        "compressedBytes",
        "estimatedTokensBefore",
        "estimatedTokensAfter",
        "estimatedTokenSavingsPercent",
        "passesApplied",
        "omittedSentences",
        "verification",
        "anchorsPreserved",
        "jsonValid",
        "numbersPreserved",
        "identifiersPreserved",
    ] {
        assert!(json.contains(&format!("\"{key}\"")), "missing {key}");
    }
    let roundtrip: CompressionResult = serde_json::from_str(&json).expect("roundtrip");
    assert_eq!(roundtrip, result);
}

#[test]
fn engine_info_matches_documented_contract() {
    let info = engine_info();
    assert_eq!(info.engine, "SB-Compress");
    assert_eq!(info.version, "1.0.0");
    assert_eq!(info.modes, vec!["lossless", "balanced", "aggressive"]);
    assert!(info.passes.contains(&"extractive_anchor_guard".to_string()));
    let json = serde_json::to_string(&info).unwrap();
    assert!(json.contains("\"engine\":\"SB-Compress\""));
}

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, upper: usize) -> usize {
        (self.next() % upper as u64) as usize
    }
}

fn synthetic_document(rng: &mut XorShift) -> String {
    const FILLERS: &[&str] = &[
        "This filler sentence discusses general background information without specifics.",
        "Another optional sentence elaborates on the topic in a wordy manner.",
        "A closing remark wraps things up pleasantly for the reader.",
        "Some more prose is included purely for token budget testing purposes.",
    ];
    const ANCHORS: &[&str] = &[
        "Call loadUserProfile on snake_case_handler with 42 items at 12.5% for 09:30.",
        "Visit https://example.com/path?x=1 and keep \"quoted value\" intact.",
        "Set port 8080 and timeout 3000ms for httpServerConfig.",
        "The release checklist must include hex mask 0xFF and value 1,000,000.",
    ];
    let mut doc = String::new();
    let parts = 3 + rng.range(5);
    for _ in 0..parts {
        match rng.range(10) {
            0 => doc.push_str("\n```rust\nfn work() { let value = 42; }\n```\n"),
            1 => {
                for _ in 0..(1 + rng.range(4)) {
                    doc.push_str("repeated log line\n");
                }
            }
            2 => doc.push_str("{\"camelKey\": [1, 2, {\"nestedKey\": \"value\"}]}\n"),
            _ => {
                let pool = if rng.range(2) == 0 { FILLERS } else { ANCHORS };
                doc.push_str(pool[rng.range(pool.len())]);
                doc.push(' ');
            }
        }
    }
    doc
}

#[test]
fn property_random_documents_preserve_verification_invariants() {
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    for case in 0..80 {
        let doc = synthetic_document(&mut rng);
        let budget = match rng.range(3) {
            0 => None,
            1 => Some((rng.range(80) + 10) as u64),
            _ => Some((rng.range(400) + 40) as u64),
        };
        let keep = if rng.range(3) == 0 {
            vec!["release checklist".to_string()]
        } else {
            Vec::new()
        };
        for mode in [
            CompressionMode::Lossless,
            CompressionMode::Balanced,
            CompressionMode::Aggressive,
        ] {
            let result = compress_prompt(
                &doc,
                CompressionOptions {
                    mode,
                    token_budget: budget,
                    keep_phrases: keep.clone(),
                },
            );
            assert!(!result.compressed_text.is_empty(), "case {case}");
            assert!(
                result.verification.anchors_preserved,
                "case {case} {mode:?}"
            );
            assert!(
                result.verification.numbers_preserved,
                "case {case} {mode:?}"
            );
            assert!(
                result.verification.identifiers_preserved,
                "case {case} {mode:?}"
            );
            assert!(
                result.estimated_tokens_after <= result.estimated_tokens_before,
                "case {case} {mode:?}"
            );
            if mode == CompressionMode::Lossless {
                let before: Vec<&str> = doc.split_whitespace().collect();
                let after: Vec<&str> = result.compressed_text.split_whitespace().collect();
                assert_eq!(before, after, "lossless words changed in case {case}");
            }
        }
    }
}

#[test]
fn property_random_json_always_roundtrips() {
    let mut rng = XorShift(0xDEAD_BEEF_CAFE_F00D);
    for case in 0..40 {
        let value = serde_json::json!({
            "id": rng.next(),
            "label": format!("item_{}", rng.range(1000)),
            "flags": [true, false, rng.range(2) == 0],
            "nested": {"count": rng.range(500), "ratio": (rng.range(1000) as f64) / 10.0}
        });
        let pretty = serde_json::to_string_pretty(&value).unwrap();
        let result = compress_prompt(&pretty, plain_opts(CompressionMode::Aggressive));
        assert_eq!(result.verification.json_valid, Some(true), "case {case}");
        let parsed: serde_json::Value = serde_json::from_str(&result.compressed_text).unwrap();
        assert_eq!(parsed, value, "case {case}");
    }
}

#[test]
fn property_estimator_never_underflows_and_compression_ratio_is_positive() {
    let mut rng = XorShift(0x1234_5678_9ABC_DEF0);
    for _ in 0..30 {
        let words = 5 + rng.range(40);
        let mut text = String::new();
        for _ in 0..words {
            text.push_str("token ");
        }
        text.push('7');
        let estimate = estimate_tokens(&text);
        assert!(estimate >= words as u64 / 2);
        let result = compress_prompt(&text, plain_opts(CompressionMode::Balanced));
        assert!(result.estimated_tokens_after <= result.estimated_tokens_before);
    }
}

#[test]
fn repeated_anchored_log_lines_fold_in_balanced_mode() {
    let mut text = String::new();
    for _ in 0..80 {
        text.push_str("processing request id=worker_loop_batch port 8080\n");
    }
    text.push_str("done at 09:30\n");
    let result = compress_prompt(&text, plain_opts(CompressionMode::Balanced));
    assert!(result.passes_applied.contains(&"log_fold".to_string()));
    assert!(result.compressed_text.contains("[x80]"));
    assert!(result.compressed_text.contains("worker_loop_batch"));
    assert!(result.compressed_text.contains("8080"));
    assert!(result.verification.anchors_preserved);
    assert!(result.verification.numbers_preserved);
    assert!(result.verification.identifiers_preserved);
    assert!(result.estimated_tokens_after < result.estimated_tokens_before / 5);
}
