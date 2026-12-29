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
    let result = compress_prompt("", CompressionOptions::default());
    assert_eq!(result.compressed_text, "");
    assert_eq!(result.estimated_tokens_before, 0);
    assert_eq!(result.estimated_token_savings_percent, None);
    assert!(result.verification.anchors_preserved);
    assert!(result
        .verification
        .checks
        .contains(&"preservation:byte_identical".to_string()));
    assert_eq!(result.confidence, "estimated");
    let whitespace = "  \r\n\t ";
    assert_eq!(
        compress_prompt(whitespace, CompressionOptions::default()).compressed_text,
        whitespace
    );
}

#[test]
fn tokens_module_unit_estimates_are_deterministic() {
    let text = "estimate tokens reliably for switchboard compression";
    assert_eq!(estimate_tokens(text), estimate_tokens(text));
    assert!(estimate_tokens(text) > 3);
}

#[test]
fn lossless_preserves_every_source_byte() {
    let text = "  First   sentence here. \r\n\r\n\r\n\r\nSecond    line   with  spaces.  \n";
    let result = compress_prompt(text, plain_opts(CompressionMode::Lossless));
    assert_eq!(result.compressed_text, text);
    assert!(result.passes_applied.is_empty());
    assert_eq!(
        result.estimated_tokens_after,
        result.estimated_tokens_before
    );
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
fn balanced_retains_context_anchors_and_keep_phrases() {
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
    assert_eq!(result.omitted_sentences, 0);
    assert_eq!(result.compressed_text, text);
    assert!(result.passes_applied.is_empty());
    assert_eq!(
        result.estimated_tokens_after,
        result.estimated_tokens_before
    );
    assert!(result
        .verification
        .checks
        .contains(&"budget:exceeded".to_string()));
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
fn aggressive_never_aliases_prompt_identifiers() {
    let text = "longIdentifierName ".repeat(30);
    let result = compress_prompt(&text, plain_opts(CompressionMode::Aggressive));
    assert_eq!(result.compressed_text, text);
    assert!(result.legend.is_none());
    assert!(result.passes_applied.is_empty());
    assert!(result.verification.identifiers_preserved);
}

#[test]
fn repeated_logs_are_exact_and_opt_in_runs_roundtrip() {
    let text = format!("{}done\n", "processing request\n".repeat(120));
    let result = compress_prompt(&text, plain_opts(CompressionMode::Balanced));
    assert_eq!(result.compressed_text, text);
    assert!(result.passes_applied.is_empty());
    assert!(result.verification.anchors_preserved);
    let runs = diagnostic_runs::encode(&text);
    assert_eq!(runs[0].count, 120);
    assert_eq!(diagnostic_runs::decode(&runs, text.len()).unwrap(), text);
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
    assert_eq!(info.version, "2.0.0");
    assert_eq!(info.modes, vec!["lossless", "balanced", "aggressive"]);
    assert_eq!(info.passes, vec!["json_minify"]);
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
                result.verification.anchors_preserved
                    == keep.iter().all(|p| doc.to_ascii_lowercase().contains(p)),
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
            assert_eq!(result.compressed_text, doc, "case {case} {mode:?}");
            assert!(result.legend.is_none());
            assert_eq!(result.omitted_sentences, 0);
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
fn repeated_anchored_logs_preserve_multiplicity_and_order() {
    let text = format!(
        "{}done at 09:30\n",
        "processing request id=worker_loop_batch port 8080\n".repeat(80)
    );
    let result = compress_prompt(&text, plain_opts(CompressionMode::Balanced));
    assert_eq!(result.compressed_text, text);
    assert!(result.verification.anchors_preserved);
    assert!(result.verification.numbers_preserved);
    assert!(result.verification.identifiers_preserved);
    let runs = diagnostic_runs::encode(&text);
    assert_eq!(runs[0].count, 80);
    assert_eq!(diagnostic_runs::decode(&runs, text.len()).unwrap(), text);
}

#[test]
fn mandatory_constraints_include_negations_and_cross_sentence_exceptions() {
    for text in [
        "A general background sentence. Never transmit client data. More context.",
        "The tenant shall pay. Except where exempt. Subject to prior consent.",
        "Only the owner can authorize access. It stops otherwise.",
        "No public release. Authorization is conditional.",
        "The owner may waive payment. Without written consent, stop.",
        "The user doesn’t approve public deployment. Keep the draft.",
    ] {
        let sentences = passes::build_sentences(text, &[], estimate_tokens);
        assert!(
            sentences.iter().all(|sentence| sentence.mandatory),
            "{text}"
        );
        let (_, omitted) = passes::select_sentences(sentences, 0);
        assert_eq!(omitted, 0, "{text}");
    }
}

#[test]
fn adversarial_documents_are_byte_preserved_under_impossible_budgets() {
    for text in [
        "Never transmit client details. Set port 8080. Ordinary background.",
        "The tenant shall pay. Except when uninhabitable. Subject to written consent.",
        "Do not push or publish. Only the owner can authorize deletion.",
        "Ask the owner before proceeding. Keep the draft private.",
        "The cap is £1,250.00, not £12,500.00. Interest -2.5%. See [2024] UKSC 7, para 18. Pay by 29 December 2026 unless waived.",
        "Return \"A  B\" and ‘C  D’ and 'E  F'.",
        "Use \"First. Second? Third!\".",
        "Return \"first \\\"quoted\\\"  part\" exactly.",
        "Run `printf 'a  b'` exactly.",
        "````md\n```\n  value =  42\n```\n````\nDo not execute.",
        "Config:\n    allow: false\n    command: 'a  b'\n    paths:\n      - /private/path\n",
        "    if allowed:\n        run()\n    else:\n        stop()\n",
        "Ne pas publier. 非公開のままにする。 Do not disclose.",
        "See §1 and §10; identifiers longIdentifierName longIdentifierName longIdentifierName.",
        "BEGIN\nKeep this\nexact wording.\nEND",
        "  \r\n\t ",
        "{\"malformed\": 1,}",
        "[1,2] trailing prose",
        "  {\"x\": 1}\nother content",
        "   \u{00a0}{\"x\": 1}",
        "Do not deploy.\nDo not deploy.\nDo not deploy.\nComplete the task.\n",
        "value: |\n  abc\n   abc\n  abc\n",
    ] {
        for mode in [CompressionMode::Lossless, CompressionMode::Balanced, CompressionMode::Aggressive] {
            for budget in [None, Some(0), Some(1), Some(10_000)] {
                let options = CompressionOptions { mode, token_budget: budget, keep_phrases: vec![] };
                let result = compress_prompt(text, options);
                assert_eq!(result.compressed_text.as_bytes(), text.as_bytes(), "{mode:?}: {text}");
                assert!(result.verification.anchors_preserved);
                assert!(result.verification.numbers_preserved);
                assert!(result.verification.identifiers_preserved);
                assert_eq!(result.passes_applied.len(), 0);
                assert_eq!(result.omitted_sentences, 0);
                if budget.is_some_and(|b| estimate_tokens(text) > b) {
                    assert!(result.verification.checks.contains(&"budget:exceeded".to_string()));
                }
            }
        }
    }
}

#[test]
fn json_preserves_duplicate_keys_order_escapes_and_number_spelling() {
    let input = "{\n  \"z\": 1.00,\n  \"z\": 2e0,\n  \"a\": \"A  B\\u0041\",\n  \"amount\": -0,\n  \"items\": [true, null, 12.50]\n}\n";
    let expected = r#"{"z":1.00,"z":2e0,"a":"A  B\u0041","amount":-0,"items":[true,null,12.50]}"#;
    for mode in [
        CompressionMode::Lossless,
        CompressionMode::Balanced,
        CompressionMode::Aggressive,
    ] {
        let result = compress_prompt(input, plain_opts(mode));
        assert_eq!(result.compressed_text, expected);
        assert_eq!(result.verification.json_valid, Some(true));
        assert!(result
            .verification
            .checks
            .contains(&"preservation:json_lexemes_identical".to_string()));
        assert!(result.verification.anchors_preserved);
        assert_eq!(
            compress_prompt(expected, plain_opts(mode)).compressed_text,
            expected
        );
    }
}

#[test]
fn fail_closed_rejects_mutated_candidate_despite_token_savings() {
    let original = "Never transmit data. Return \"A  B\". Call loadUserProfile with £1,250.00.";
    for candidate in ["Call loadUserProfile with £1,250.00.", "Never transmit data. Return \"A B\". Call loadUserProfile with £1,250.00.", "Never transmit data. Return \"A  B\". Call loadUserProfile with £1,250.00. Extra words extra words extra words."] {
        let result = finish_candidate(original, candidate.to_string(), plain_opts(CompressionMode::Aggressive), None);
        assert_eq!(result.compressed_text, original);
        assert_eq!(result.estimated_tokens_before, result.estimated_tokens_after);
        assert!(result.passes_applied.is_empty());
        assert_eq!(result.omitted_sentences, 0);
        assert!(result.verification.anchors_preserved);
        assert!(result.verification.checks.contains(&"fallback:preservation_requirements_unverified".to_string()));
    }
}

#[test]
fn fail_closed_rejects_json_reserialization_and_grammar_changes() {
    let original = "{\"b\": 1.00, \"a\": \"A  B\", \"b\": 2}";
    let parsed = whole_json(original).unwrap();
    for candidate in [
        r#"{"a":"A  B","b":2}"#,
        r#"{"b":1,"a":"A  B","b":2}"#,
        r#"{"b":1.00,"a":"A B","b":2}"#,
        r#"{"b":1.00,"a":"A  B","b":2,}"#,
    ] {
        let result = finish_candidate(
            original,
            candidate.into(),
            plain_opts(CompressionMode::Balanced),
            Some(&parsed),
        );
        assert_eq!(result.compressed_text, original);
        assert_eq!(result.verification.json_valid, Some(true));
        assert!(result
            .verification
            .checks
            .contains(&"fallback:preservation_requirements_unverified".to_string()));
    }
}

#[test]
fn keep_phrase_that_crosses_json_whitespace_forces_original() {
    let original = "{\"a\": 1, \"b\": 2}";
    let result = compress_prompt(
        original,
        CompressionOptions {
            mode: CompressionMode::Aggressive,
            token_budget: Some(0),
            keep_phrases: vec!["1, \"b\"".into()],
        },
    );
    assert_eq!(result.compressed_text, original);
    assert!(result.verification.anchors_preserved);
    assert!(result
        .verification
        .checks
        .contains(&"fallback:preservation_requirements_unverified".to_string()));
}

#[test]
fn absent_keep_phrase_is_not_reported_as_success() {
    let text = "{ \"a\": 1 }";
    let result = compress_prompt(
        text,
        CompressionOptions {
            mode: CompressionMode::Balanced,
            token_budget: None,
            keep_phrases: vec!["not present".into()],
        },
    );
    assert_eq!(result.compressed_text, text);
    assert!(!result.verification.anchors_preserved);
    assert!(result
        .verification
        .checks
        .contains(&"keep_phrases:absent_in_input".to_string()));
}

#[test]
fn default_and_serde_default_are_lossless() {
    assert_eq!(
        CompressionOptions::default().mode,
        CompressionMode::Lossless
    );
    assert_eq!(
        serde_json::from_str::<CompressionOptions>("{}")
            .unwrap()
            .mode,
        CompressionMode::Lossless
    );
}

#[test]
fn json_expansion_is_rejected_even_when_lexically_equivalent() {
    let original = r#"{"a":1}"#;
    let parsed = whole_json(original).unwrap();
    let result = finish_candidate(
        original,
        "{  \"a\": 1   }".into(),
        plain_opts(CompressionMode::Lossless),
        Some(&parsed),
    );
    assert_eq!(result.compressed_text, original);
    assert!(result
        .verification
        .checks
        .contains(&"fallback:expansion".to_string()));
}

#[test]
fn legacy_helpers_do_not_rewrite_protected_syntax() {
    let literal = r#""longIdentifierName  longIdentifierName longIdentifierName" "#;
    assert_eq!(passes::normalize_whitespace(literal, true), literal);
    assert_eq!(
        passes::alias_repeated_identifiers(literal, 10, 2),
        (literal.to_string(), vec![])
    );
    let collision = "§1 longIdentifierName longIdentifierName longIdentifierName";
    assert_eq!(
        passes::alias_repeated_identifiers(collision, 10, 2),
        (collision.to_string(), vec![])
    );
    for text in [
        "Do not deploy.\nDo not deploy.\nDo not deploy.",
        " a\n  a\n a",
        "'a  b'\n'a  b'\n'a  b'",
    ] {
        assert_eq!(passes::fold_repeated_lines(text), (text.to_string(), 0));
    }
    let code = "````md\n```\n  text\n```\n````\n";
    assert_eq!(anchors::fenced_ranges(code), vec![(0, code.len())]);
}

#[test]
fn admission_rejects_over_budget_absent_keep_phrases_and_legacy_metadata() {
    let input = "Never deploy without approval.";
    let allowed = compress_prompt(input, CompressionOptions::default());
    assert!(allowed.is_admitted());
    let budget = compress_prompt(
        input,
        CompressionOptions {
            token_budget: Some(1),
            ..CompressionOptions::default()
        },
    );
    assert_eq!(budget.compressed_text, input);
    assert!(!budget.is_admitted());
    let missing = compress_prompt(
        input,
        CompressionOptions {
            keep_phrases: vec!["absent".into()],
            ..CompressionOptions::default()
        },
    );
    assert!(!missing.is_admitted());
    let mut legacy = allowed;
    legacy.verification.checks.clear();
    assert!(!legacy.is_admitted());
    let json = compress_prompt(r#"{ "a": 1 }"#, CompressionOptions::default());
    assert!(json.is_admitted());
}
