//! Deterministic, dependency-free token estimator used by Switchboard's
//! compression engine ("switchboard-heuristic-v1").
//!
//! The estimator is calibrated against typical BPE tokenizers (roughly
//! 4 characters per token for prose) but stays fully offline and stable across
//! runs so compression ratios are reproducible in tests and UI.

/// Estimates token count for `text`. Never returns 0 for non-empty input.
pub fn estimate_tokens(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut units = 0.0_f64;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\n' {
            units += 1.0;
            index += 1;
            continue;
        }
        if ch.is_whitespace() {
            let start = index;
            while index < chars.len() && chars[index].is_whitespace() && chars[index] != '\n' {
                index += 1;
            }
            let width = (index - start) as f64;
            units += (width * 0.125).max(0.25);
            continue;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric() || chars[index] == '_')
            {
                index += 1;
            }
            let word: String = chars[start..index].iter().collect();
            units += estimate_word(&word);
            continue;
        }
        if !ch.is_ascii() {
            units += 1.0;
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() {
            let next = chars[index];
            if next.is_ascii_alphanumeric()
                || next.is_whitespace()
                || next == '_'
                || !next.is_ascii()
            {
                break;
            }
            index += 1;
        }
        let width = (index - start) as f64;
        units += (width * 0.75).max(0.5);
    }
    units.ceil().max(1.0) as u64
}

/// Word-piece approximation: short words cost one token, camelCase/snake_case
/// and digit boundaries split into sub-pieces, and long runs cost ~4 chars each.
fn estimate_word(word: &str) -> f64 {
    if word.is_empty() {
        return 0.0;
    }
    let mut total = 0.0;
    let mut current = String::new();
    let mut previous_kind: Option<WordKind> = None;
    for ch in word.chars() {
        let kind = classify(ch);
        if ch == '_' {
            total += piece_cost(&current);
            current.clear();
            previous_kind = None;
            continue;
        }
        let boundary = match (previous_kind, kind) {
            (Some(WordKind::Lower), WordKind::Upper) => true,
            (Some(WordKind::Letter), WordKind::Digit)
            | (Some(WordKind::Digit), WordKind::Letter) => true,
            _ => false,
        };
        if boundary {
            total += piece_cost(&current);
            current.clear();
        }
        current.push(ch);
        previous_kind = Some(kind);
    }
    total += piece_cost(&current);
    total.max(1.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordKind {
    Lower,
    Upper,
    Letter,
    Digit,
}

fn classify(ch: char) -> WordKind {
    if ch.is_ascii_lowercase() {
        WordKind::Lower
    } else if ch.is_ascii_uppercase() {
        WordKind::Upper
    } else if ch.is_ascii_digit() {
        WordKind::Digit
    } else {
        WordKind::Letter
    }
}

fn piece_cost(piece: &str) -> f64 {
    let len = piece.chars().count();
    if len == 0 {
        0.0
    } else if len <= 4 {
        1.0
    } else if len <= 8 {
        2.0
    } else {
        (len as f64 / 4.0).ceil()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_zero_tokens_and_short_text_is_at_least_one() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("a"), 1);
        assert_eq!(estimate_tokens("   "), 1);
    }

    #[test]
    fn estimator_is_monotonic_on_added_words() {
        let small = estimate_tokens("hello world");
        let large = estimate_tokens("hello world this is a much longer sentence about compression");
        assert!(large > small, "small={small} large={large}");
    }

    #[test]
    fn estimator_tracks_char_over_four_for_plain_prose() {
        let text = "The quick brown fox jumps over the lazy dog. ".repeat(20);
        let tokens = estimate_tokens(&text);
        let expected = (text.chars().count() as f64 / 4.0) as u64;
        assert!(
            tokens >= expected / 2 && tokens <= expected * 2,
            "tokens={tokens} expected~{expected}"
        );
    }

    #[test]
    fn camel_case_and_identifiers_cost_more_than_plain_words() {
        let identifier = estimate_tokens("switchboardRuntimeHealth");
        let plain = estimate_tokens("switchboardruntimehealth");
        assert!(identifier >= plain);
        assert!(estimate_tokens("a_b_c_d_e") >= 3);
    }

    #[test]
    fn estimator_is_deterministic_and_handles_unicode() {
        let text = "压缩引擎 keeps numbers 12345 and emoji 🚀";
        let first = estimate_tokens(text);
        let second = estimate_tokens(text);
        assert_eq!(first, second);
        assert!(first >= 5);
    }

    #[test]
    fn repeated_whitespace_costs_less_than_repeated_words() {
        let spaces = estimate_tokens(&" ".repeat(40));
        let words = estimate_tokens(&"word ".repeat(40));
        assert!(spaces < words);
    }
}
