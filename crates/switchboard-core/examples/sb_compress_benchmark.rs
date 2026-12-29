use serde_json::json;
use switchboard_core::{compression, prompt_compression::*};

struct Fixture {
    name: &'static str,
    text: String,
    budget: Option<u64>,
    required: Vec<&'static str>,
    json: bool,
}

fn fixtures() -> Vec<Fixture> {
    let filler = "Background material explains the general history of the project in elaborate detail. A further contextual paragraph discusses ordinary matters of no immediate relevance. ";
    let make = |name, body: &str, required, budget| Fixture {
        name,
        text: format!("{filler}{body} {filler}"),
        budget,
        required,
        json: false,
    };
    let mut cases = vec![
        make("negation", "Never transmit client data. Set port 8080.", vec!["Never transmit client data.", "Set port 8080."], Some(1)),
        make("exceptions", "The tenant shall pay the rent. Except where the premises are uninhabitable. Subject to prior written consent. Otherwise the obligation is suspended.", vec!["The tenant shall pay the rent.", "Except where the premises are uninhabitable.", "Subject to prior written consent.", "Otherwise the obligation is suspended."], Some(1)),
        make("agent_authority", "Read the files. Do not push or publish. Unless explicitly approved, stop before payment. Only the owner can authorize deletion. Report results privately.", vec!["Read the files.", "Do not push or publish.", "Unless explicitly approved, stop before payment.", "Only the owner can authorize deletion.", "Report results privately."], Some(1)),
        make("implicit_command", "Ask the owner before proceeding. Keep the draft private. Call loadUserProfile.", vec!["Ask the owner before proceeding.", "Keep the draft private.", "Call loadUserProfile."], Some(1)),
        make("legal_amount_date", "The cap is £1,250.00, not £12,500.00. Interest is -2.5%. Pay on 29 December 2026, inclusive, unless waived. See [2024] UKSC 7, para 18.", vec!["The cap is £1,250.00, not £12,500.00.", "Interest is -2.5%.", "Pay on 29 December 2026, inclusive, unless waived.", "See [2024] UKSC 7, para 18."], Some(1)),
        make("quoted_spaces", "Return the exact literal \"A  B\" and ‘C  D’ and 'E  F'. Set port 8080.", vec!["\"A  B\"", "‘C  D’", "'E  F'"], Some(1)),
        make("quote_punctuation", "Use \"First. Second? Third!\" exactly. Set port 8080.", vec!["\"First. Second? Third!\""], Some(1)),
        make("quote_escape", r#"Return "first \"quoted\"  part" exactly. Set port 8080."#, vec![r#""first \"quoted\"  part""#], Some(1)),
        make("inline_code", "Run `printf 'a  b'` exactly. No external calls. Set port 8080.", vec!["`printf 'a  b'`", "No external calls."], Some(1)),
        make("multiline_keep", "Keep this\nexact wording. Set port 8080.", vec!["Keep this\nexact wording."], Some(1)),
        make("nested_fence", "Preserve both fences:\n````md\n```\n  value =  42\n```\n````\nDo not execute.", vec!["````md\n```\n  value =  42\n```\n````", "Do not execute."], Some(1)),
        make("mixed_yaml", "Configuration:\n    allow: false\n    command: 'a  b'\n    paths:\n      - /private/path\nDo not edit.", vec!["    allow: false\n    command: 'a  b'\n    paths:\n      - /private/path", "Do not edit."], Some(1)),
        make("unicode_negation", "Ne pas publier. 非公開のままにする。 Do not disclose. Set port 8080.", vec!["Ne pas publier.", "非公開のままにする。", "Do not disclose."], Some(1)),
    ];
    cases.push(Fixture { name: "identifier_alias_literal", text: (r#""longIdentifierName" longIdentifierName longIdentifierName longIdentifierName longIdentifierName longIdentifierName longIdentifierName. "#).repeat(10), budget: Some(10000), required: vec![r#""longIdentifierName""#], json: false });
    cases.push(Fixture {
        name: "log_runs",
        text: format!(
            "{}done at 09:30\n",
            "processing request id=worker_loop_batch port 8080\n".repeat(120)
        ),
        budget: None,
        required: vec![
            "processing request id=worker_loop_batch port 8080\n",
            "done at 09:30\n",
        ],
        json: false,
    });
    cases.push(Fixture {
        name: "repeated_instructions",
        text: format!("{}Complete the task.\n", "Do not deploy.\n".repeat(8)),
        budget: Some(1),
        required: vec!["Do not deploy.", "Complete the task."],
        json: false,
    });
    cases.push(Fixture {
        name: "inconsistent_indentation",
        text: "value: |\n  abc\n   abc\n  abc\n  end\n".into(),
        budget: Some(1),
        required: vec!["  abc\n   abc\n  abc\n"],
        json: false,
    });
    cases.push(Fixture {
        name: "whitespace_only",
        text: " \r\n\t  ".into(),
        budget: Some(1),
        required: vec![" \r\n\t  "],
        json: false,
    });
    cases.push(Fixture { name: "json_lexical", text: "{\n  \"z\": 1.00,\n  \"z\": 2e0,\n  \"a\": \"A  B\\u0041\",\n  \"amount\": -0,\n  \"items\": [true, null, 12.50]\n}\n".into(), budget: Some(1), required: vec!["1.00", "2e0", r#""A  B\u0041""#, "-0", "12.50"], json: true });
    let pretty = serde_json::to_string_pretty(
        &(0..25)
            .map(|i| json!({"id":i,"name":format!("user_{i}"),"active":true}))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    cases.push(Fixture {
        name: "formatted_json_25",
        text: pretty,
        budget: None,
        required: vec![],
        json: true,
    });
    cases
}

// Independent comparison oracle: valid JSON plus identical ordered lexical bytes,
// excluding only JSON whitespace OUTSIDE strings. Never compares parsed maps alone.
fn json_lexical_bytes(input: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut escaped = false;
    for b in input.bytes() {
        if quoted {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                quoted = false;
            }
        } else if b == b'"' {
            quoted = true;
            out.push(b);
        } else if !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            out.push(b);
        }
    }
    out
}
fn main() {
    for fixture in fixtures() {
        let before = &fixture.text;
        let byte_stream = compression::compress(before.as_bytes());
        assert_eq!(
            compression::decompress(&byte_stream).unwrap(),
            before.as_bytes()
        );
        let mut rows = vec![(String::from("uncompressed"), before.clone(), None)];
        for mode in [
            CompressionMode::Lossless,
            CompressionMode::Balanced,
            CompressionMode::Aggressive,
        ] {
            let options = CompressionOptions {
                mode,
                token_budget: fixture.budget,
                keep_phrases: if fixture.name == "multiline_keep" {
                    vec!["Keep this\nexact wording".into()]
                } else {
                    vec![]
                },
            };
            let result = compress_prompt(before, options);
            rows.push((
                format!("{mode:?}").to_lowercase(),
                result.compressed_text.clone(),
                Some(result),
            ));
        }
        for (mode, after, result) in rows {
            let exact = before == &after;
            let lexical = fixture.json
                && serde_json::from_str::<serde_json::Value>(&after).is_ok()
                && json_lexical_bytes(before) == json_lexical_bytes(&after);
            let spans_ok = fixture.required.iter().all(|s| after.contains(s));
            let estimate_before = estimate_tokens(before);
            let estimate_after = estimate_tokens(&after);
            let reported_ok = result.as_ref().map(|r| {
                r.verification.anchors_preserved
                    && r.verification.numbers_preserved
                    && r.verification.identifiers_preserved
                    && r.verification.json_valid != Some(false)
            });
            println!(
                "{}",
                json!({
                    "fixture": fixture.name, "mode": mode,
                    "input": before, "output": after,
                    "bytesBefore": before.len(), "bytesAfter": after.len(),
                    "sbz1Bytes": byte_stream.len(), "sbz1Roundtrip": true,
                    "heuristicBefore": estimate_before, "heuristicAfter": estimate_after,
                    "budget": fixture.budget, "budgetMet": fixture.budget.map(|b| estimate_after <= b),
                    "byteIdentical": exact, "jsonLexicalEquivalent": lexical,
                    "strictPreservation": exact || lexical, "requiredSpansPresent": spans_ok,
                    "missingSpans": fixture.required.iter().filter(|s| !after.contains(**s)).collect::<Vec<_>>(),
                    "reportedChecksPass": reported_ok, "result": result,
                    "meaningEvaluation": "not_run"
                })
            );
        }
    }
}
