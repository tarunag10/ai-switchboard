use super::*;

#[test]
fn pip_output_capture_keeps_last_n_lines() {
    let mut cap = PipOutputCapture::new(3);
    cap.push("first");
    cap.push("second");
    cap.push("third");
    // Buffer is now full; the next push must evict "first".
    cap.push("fourth");
    cap.push("fifth");
    let out = cap.into_string();
    // We keep the LAST 3 lines because the tail (warnings, "Successfully
    // installed", "Skipping X") is the diagnostically interesting part.
    assert_eq!(out, "third\nfourth\nfifth");
}

#[test]
fn pip_output_capture_handles_empty_and_partial_fill() {
    let cap = PipOutputCapture::new(10);
    assert_eq!(cap.into_string(), "");

    let mut cap = PipOutputCapture::new(10);
    cap.push("only line");
    assert_eq!(cap.into_string(), "only line");

    let mut cap = PipOutputCapture::new(10);
    cap.push("a");
    cap.push("b");
    assert_eq!(cap.into_string(), "a\nb");
}
