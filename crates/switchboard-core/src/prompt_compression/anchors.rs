//! Anchor extraction for the anchor-guarded compression pipeline.
//!
//! Anchors are spans the compressor must never drop or rewrite: fenced code
//! blocks, URLs, double-quoted literals, numeric tokens and code-like
//! identifiers (snake_case / camelCase / mixed alphanumeric).

use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnchorSet {
    pub code_blocks: Vec<String>,
    pub urls: Vec<String>,
    pub quoted: Vec<String>,
    pub numbers: Vec<String>,
    pub identifiers: Vec<String>,
}

impl AnchorSet {
    pub fn is_empty(&self) -> bool {
        self.code_blocks.is_empty()
            && self.urls.is_empty()
            && self.quoted.is_empty()
            && self.numbers.is_empty()
            && self.identifiers.is_empty()
    }
}

/// Byte ranges `(start, end)` of fenced code blocks (``` or ~~~), including
/// their fence lines. An unclosed fence extends to the end of the document.
pub fn fenced_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut offset = 0usize;
    let mut open: Option<(usize, u8, usize)> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.as_bytes().first().copied();
        let width = marker.map_or(0, |marker| {
            trimmed
                .as_bytes()
                .iter()
                .take_while(|b| **b == marker)
                .count()
        });
        let is_fence = matches!(marker, Some(b'`' | b'~')) && width >= 3;
        if let Some((start, open_marker, open_width)) = open {
            if is_fence
                && marker == Some(open_marker)
                && width >= open_width
                && trimmed[width..].trim().is_empty()
            {
                ranges.push((start, offset + line.len()));
                open = None;
            }
        } else if is_fence {
            open = Some((offset, marker.unwrap(), width));
        }
        offset += line.len();
    }
    if let Some((start, _, _)) = open {
        ranges.push((start, text.len()));
    }
    ranges
}

pub fn extract_anchors(text: &str) -> AnchorSet {
    let mut code_blocks = Vec::new();
    for (start, end) in fenced_ranges(text) {
        code_blocks.push(text[start..end].to_string());
    }
    AnchorSet {
        code_blocks,
        urls: dedupe(extract_urls(text)),
        quoted: dedupe(extract_quoted(text)),
        numbers: dedupe(extract_numbers(text)),
        identifiers: dedupe(extract_identifiers(text)),
    }
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let set: BTreeSet<String> = values.into_iter().collect();
    set.into_iter().collect()
}

fn extract_urls(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut urls = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &text[index..];
        let prefix = if rest.starts_with("https://") {
            Some(8)
        } else if rest.starts_with("http://") {
            Some(7)
        } else {
            None
        };
        if let Some(prefix_len) = prefix {
            let mut end = index + prefix_len;
            while end < bytes.len() {
                let b = bytes[end];
                if b.is_ascii_whitespace()
                    || matches!(b, b'"' | b'\'' | b'<' | b'>' | b')' | b']' | b'}' | b',')
                {
                    break;
                }
                end += 1;
            }
            let mut url = &text[index..end];
            while url.ends_with(['.', ';', ':', '!', '?']) {
                url = &url[..url.len() - 1];
            }
            if url.len() > prefix_len {
                urls.push(url.to_string());
            }
            index = end;
            continue;
        }
        let ch = text[index..].chars().next().unwrap_or(' ');
        index += ch.len_utf8();
    }
    urls
}

fn extract_quoted(text: &str) -> Vec<String> {
    let mut quoted = Vec::new();
    for line in text.lines() {
        let mut start: Option<usize> = None;
        for (idx, ch) in line.char_indices() {
            if ch == '"' {
                if let Some(open) = start {
                    let inner_len = idx - open - 1;
                    if inner_len > 0 && inner_len <= 300 {
                        quoted.push(line[open..=idx].to_string());
                    }
                    start = None;
                } else {
                    start = Some(idx);
                }
            }
        }
    }
    quoted
}

fn extract_numbers(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut numbers = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index;
        if bytes[end] == b'0' && end + 1 < bytes.len() && matches!(bytes[end + 1], b'x' | b'X') {
            end += 2;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
        } else {
            while end < bytes.len() {
                let b = bytes[end];
                if b.is_ascii_digit()
                    || (matches!(b, b'.' | b',' | b':' | b'_')
                        && end + 1 < bytes.len()
                        && bytes[end + 1].is_ascii_digit())
                {
                    end += 1;
                } else {
                    break;
                }
            }
            if end < bytes.len() && bytes[end] == b'%' {
                end += 1;
            }
        }
        numbers.push(text[start..end].to_string());
        index = end;
    }
    numbers
}

fn extract_identifiers(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut identifiers = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let b = bytes[index];
        if !(b.is_ascii_alphabetic() || b == b'_') {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
        {
            index += 1;
        }
        let token = &text[start..index];
        if is_identifier_token(token) {
            identifiers.push(token.to_string());
        }
    }
    identifiers
}

/// Heuristic identifier classifier shared with the alias-table pass.
pub fn is_identifier_token(token: &str) -> bool {
    let len = token.len();
    if !(4..=128).contains(&len) {
        return false;
    }
    if token.starts_with('_') && !token.trim_matches('_').is_empty() {
        return token.len() >= 4 && token.chars().any(|c| c.is_ascii_alphanumeric());
    }
    if token.contains('_') {
        return !token.ends_with('_');
    }
    let has_lower = token.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = token.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = token.chars().any(|c| c.is_ascii_digit());
    let camel = token.chars().skip(1).any(|c| c.is_ascii_uppercase()) && has_lower;
    (camel && has_upper) || (has_digit && has_lower && (has_upper || len >= 6))
}

/// True when the sentence contains at least one anchor that must be kept.
pub fn sentence_has_anchor(sentence: &str) -> bool {
    if sentence.contains("```") || sentence.contains("~~~") || sentence.contains('`') {
        return true;
    }
    let anchors = extract_anchors(sentence);
    !anchors.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_fenced_blocks_including_fences() {
        let text = "intro\n```rust\nlet x = 1;\n```\noutro\n~~~\nraw\n~~~\n";
        let ranges = fenced_ranges(text);
        assert_eq!(ranges.len(), 2);
        assert!(text[ranges[0].0..ranges[0].1].starts_with("```rust"));
        assert!(text[ranges[1].0..ranges[1].1].contains("raw"));
    }

    #[test]
    fn unclosed_fence_extends_to_end() {
        let text = "a\n```\ncode";
        let ranges = fenced_ranges(text);
        assert_eq!(ranges, vec![(2, text.len())]);
    }

    #[test]
    fn extracts_urls_quotes_numbers_and_identifiers() {
        let text = r#"Use https://example.com/a?x=1, call snake_case_name and camelCase with 12.5% at 09:30 for "quoted value"."#;
        let anchors = extract_anchors(text);
        assert_eq!(anchors.urls, vec!["https://example.com/a?x=1"]);
        assert_eq!(anchors.quoted, vec!["\"quoted value\""]);
        assert_eq!(anchors.numbers, vec!["09:30", "1", "12.5%"]);
        assert!(anchors.identifiers.contains(&"snake_case_name".to_string()));
        assert!(anchors.identifiers.contains(&"camelCase".to_string()));
        assert!(!anchors.identifiers.contains(&"Use".to_string()));
    }

    #[test]
    fn identifier_classifier_distinguishes_plain_words() {
        assert!(is_identifier_token("snake_case"));
        assert!(is_identifier_token("camelCase"));
        assert!(is_identifier_token("UTF8Encoder"));
        assert!(is_identifier_token("v2beta3"));
        assert!(!is_identifier_token("hello"));
        assert!(!is_identifier_token("The"));
        assert!(!is_identifier_token("1234"));
        assert!(!is_identifier_token("a_b"));
    }

    #[test]
    fn sentence_anchor_detection_flags_protected_content() {
        assert!(sentence_has_anchor("Run `cargo test` now."));
        assert!(sentence_has_anchor("Set port to 8080."));
        assert!(sentence_has_anchor("Call loadUserProfile()."));
        assert!(sentence_has_anchor("Visit https://example.com."));
        assert!(!sentence_has_anchor(
            "This sentence is plain prose about nothing."
        ));
    }

    #[test]
    fn hex_and_thousands_numbers_are_anchored() {
        let anchors = extract_anchors("mask 0xFF, total 1,000,000 or 3.14159");
        assert!(anchors.numbers.contains(&"0xFF".to_string()));
        assert!(anchors.numbers.contains(&"1,000,000".to_string()));
        assert!(anchors.numbers.contains(&"3.14159".to_string()));
    }
}
