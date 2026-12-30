use serde_json::Value;
use switchboard_cli::{run_cli, EXIT_SUCCESS, EXIT_USAGE};

fn run(args: &[&str], input: &[u8]) -> (u8, String, String) {
    let args = args
        .iter()
        .map(|value| value.to_string())
        .collect::<Vec<_>>();
    let mut input = input;
    let mut output = Vec::new();
    let mut error = Vec::new();
    let code = run_cli(&args, &mut input, &mut output, &mut error);
    (
        code,
        String::from_utf8(output).expect("stdout UTF-8"),
        String::from_utf8(error).expect("stderr UTF-8"),
    )
}

#[test]
fn compress_command_uses_sb_compress_and_is_deterministic() {
    let input = ("Section 21 provides a six year limitation period. ").repeat(80);
    let (code, first, error) = run(&["compress"], input.as_bytes());
    assert_eq!(code, EXIT_SUCCESS);
    assert!(error.is_empty());

    let (second_code, second, second_error) = run(&["compress"], input.as_bytes());
    assert_eq!(second_code, EXIT_SUCCESS);
    assert!(second_error.is_empty());
    assert_eq!(first, second);

    let value: Value = serde_json::from_str(&first).expect("compression result JSON");
    assert_eq!(value["mode"], "balanced");
    assert!(value["compressedText"].as_str().unwrap().len() < input.len());
    assert!(value["originalChars"].as_u64().unwrap() > value["compressedChars"].as_u64().unwrap());
    assert!(value["verification"]["anchorsPreserved"].as_bool().unwrap());
    assert!(value["estimatedTokensBefore"].is_number());
}

#[test]
fn compress_command_rejects_invalid_utf8() {
    let (code, _output, error) = run(&["compress"], &[0xff, 0xfe]);
    assert_eq!(code, EXIT_USAGE);
    assert!(error.contains("UTF-8"));
}
