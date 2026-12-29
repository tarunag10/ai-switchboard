//! Opt-in, reversible encoding for diagnostic lines. The caller must explicitly
//! identify disposable diagnostic data; this is not a prompt-compression pass,
//! and its encoded form must never substitute for instructions or evidence.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticRun {
    pub line: String,
    pub count: u64,
}

/// Encode exactly equal consecutive lines, preserving CRLF, indentation,
/// trailing spaces, empty lines and the presence/absence of a final newline.
pub fn encode(text: &str) -> Vec<DiagnosticRun> {
    let mut runs: Vec<DiagnosticRun> = Vec::new();
    for line in text.split_inclusive('\n') {
        if let Some(last) = runs.last_mut() {
            if last.line == line {
                last.count += 1;
                continue;
            }
        }
        runs.push(DiagnosticRun {
            line: line.to_string(),
            count: 1,
        });
    }
    runs
}

/// Bounded reconstruction, rejecting malformed, noncanonical streams and
/// size overflow before allocating output.
pub fn decode(runs: &[DiagnosticRun], max_bytes: usize) -> Result<String, &'static str> {
    let mut size = 0usize;
    for (index, run) in runs.iter().enumerate() {
        let count = usize::try_from(run.count).map_err(|_| "run count overflow")?;
        let valid_line = !run.line.is_empty()
            && !run.line.trim_end_matches('\n').contains('\n')
            && (run.line.ends_with('\n') || (index + 1 == runs.len() && count == 1))
            && !run.line.ends_with("\n\n");
        if count == 0 || !valid_line || (index > 0 && runs[index - 1].line == run.line) {
            return Err("invalid diagnostic run");
        }
        size = size
            .checked_add(
                run.line
                    .len()
                    .checked_mul(count)
                    .ok_or("run size overflow")?,
            )
            .ok_or("run size overflow")?;
        if size > max_bytes {
            return Err("diagnostic output exceeds limit");
        }
    }
    let mut result = String::new();
    result
        .try_reserve_exact(size)
        .map_err(|_| "diagnostic allocation failed")?;
    for run in runs {
        for _ in 0..run.count {
            result.push_str(&run.line);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_roundtrips() {
        for text in [
            "",
            "x",
            "x\n",
            "x\nx",
            "  a  \r\n  a  \r\n",
            "\n\n\n",
            "€ 🚀\n€ 🚀\nend",
            "x [x10]\nx [x10]\n",
        ] {
            let runs = encode(text);
            assert_eq!(decode(&runs, text.len()).unwrap(), text);
            let serialized = serde_json::to_string(&runs).unwrap();
            let parsed = serde_json::from_str::<Vec<DiagnosticRun>>(&serialized).unwrap();
            assert_eq!(decode(&parsed, text.len()).unwrap(), text);
        }
    }

    #[test]
    fn hostile_counts_and_invalid_segments_fail() {
        for (line, count) in [
            ("abc\n", u64::MAX),
            ("", 1),
            ("abc\n", 0),
            ("abc\ndef\n", 1),
            ("abc\n\n", 1),
            ("abc", 2),
        ] {
            assert!(decode(
                &[DiagnosticRun {
                    line: line.into(),
                    count
                }],
                100
            )
            .is_err());
        }
        assert!(decode(&encode("a\na\n"), 3).is_err());
        assert!(decode(
            &[
                DiagnosticRun {
                    line: "a\n".into(),
                    count: 1
                },
                DiagnosticRun {
                    line: "a\n".into(),
                    count: 1
                }
            ],
            4
        )
        .is_err());
    }
}
