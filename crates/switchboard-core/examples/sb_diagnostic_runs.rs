//! Demonstrate explicit structured diagnostic encoding, not a prompt pass.
use serde_json::json;
use switchboard_core::prompt_compression::{diagnostic_runs, estimate_tokens};
fn main() {
    let text = format!(
        "{}done at 09:30\n",
        "processing request id=worker_loop_batch port 8080\n".repeat(120)
    );
    let runs = diagnostic_runs::encode(&text);
    let wire = serde_json::to_string(&runs).unwrap();
    let parsed = serde_json::from_str::<Vec<diagnostic_runs::DiagnosticRun>>(&wire).unwrap();
    assert_eq!(diagnostic_runs::decode(&parsed, text.len()).unwrap(), text);
    println!(
        "{}",
        json!({
            "fixture":"log_runs", "kind":"explicit_diagnostic_encoding",
            "input":text, "output":wire, "inputBytes":text.len(), "encodedBytes":wire.len(),
            "heuristicInput":estimate_tokens(&text), "heuristicEncoded":estimate_tokens(&wire),
            "roundtrip":true, "runCount":runs.len(), "meaningEvaluation":"not_run",
            "automaticPromptUse":false
        })
    );
}
