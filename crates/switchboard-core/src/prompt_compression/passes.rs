//! Legacy, lossy mechanical helpers for explicitly disposable text.
//! These are NOT used by compress_prompt and cannot certify task meaning.
//!
//! whitespace normalization, repeated-line folding, alias-table identifier
//! shortening, sentence splitting and anchor-aware sentence selection.

use std::collections::{BTreeMap, BTreeSet};

use super::anchors::{is_identifier_token, sentence_has_anchor};

/// Conservative guard for legacy helpers: never rewrite syntax, literals,
/// aliases, URLs or indentation. Not a complete language classifier.
fn has_protected_syntax(text: &str) -> bool {
    text.contains([
        '"', '\'', '`', '“', '”', '‘', '’', '{', '}', '[', ']', '<', '>', '§', '\u{E000}',
        '\u{E001}',
    ]) || text.contains("://")
        || text
            .lines()
            .any(|line| line.starts_with([' ', '\t', '#', '~', '|', '-']) || line.contains(": "))
}

/// Trims trailing spaces, normalizes CRLF, and collapses 3+ blank lines to one.
/// With `collapse_inline_spaces`, runs of spaces/tabs inside a line (not
/// leading indentation) collapse to a single space.
pub fn normalize_whitespace(text: &str, collapse_inline_spaces: bool) -> String {
    if has_protected_syntax(text) || contains_constraint(text) {
        return text.to_string();
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out_lines: Vec<String> = Vec::new();
    let mut blank_run = 0usize;
    for line in normalized.split('\n') {
        let trimmed_end = line.trim_end_matches([' ', '\t']);
        if trimmed_end.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out_lines.is_empty() {
                out_lines.push(String::new());
            }
            continue;
        }
        blank_run = 0;
        if !collapse_inline_spaces {
            out_lines.push(trimmed_end.to_string());
            continue;
        }
        let indent_len = trimmed_end
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        let (indent, body) = trimmed_end.split_at(indent_len);
        let mut collapsed = String::with_capacity(trimmed_end.len());
        collapsed.push_str(indent);
        let mut in_space = false;
        for ch in body.chars() {
            if ch == ' ' || ch == '\t' {
                if !in_space {
                    collapsed.push(' ');
                    in_space = true;
                }
            } else {
                collapsed.push(ch);
                in_space = false;
            }
        }
        out_lines.push(collapsed);
    }
    while out_lines.last().is_some_and(|line| line.is_empty()) {
        out_lines.pop();
    }
    out_lines.join("\n")
}

/// Folds runs of identical prose lines (no anchors, <=160 chars) into a single
/// line with an `[xN]` suffix. Returns `(folded_text, lines_removed)`.
pub fn fold_repeated_lines(text: &str) -> (String, u64) {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut removed = 0u64;
    let mut index = 0usize;
    while index < lines.len() {
        let current = lines[index];
        let trimmed = current.trim();
        let foldable = !has_protected_syntax(current)
            && !contains_constraint(current)
            && !trimmed.is_empty()
            && trimmed.len() <= 160
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('`');
        if !foldable {
            out.push(current.to_string());
            index += 1;
            continue;
        }
        let mut run = 1usize;
        while index + run < lines.len() && lines[index + run] == current {
            run += 1;
        }
        if run >= 3 {
            out.push(format!("{} [x{run}]", current));
            removed += (run - 1) as u64;
        } else {
            for _ in 0..run {
                out.push(current.to_string());
            }
        }
        index += run;
    }
    (out.join("\n"), removed)
}

/// Replaces repeated long identifiers with short `§N` aliases. Returns the
/// rewritten text and the ordered `(alias, identifier)` legend.
pub fn alias_repeated_identifiers(
    text: &str,
    min_len: usize,
    min_count: usize,
) -> (String, Vec<(String, String)>) {
    if has_protected_syntax(text) || contains_constraint(text) {
        return (text.to_string(), Vec::new());
    }
    let bytes = text.as_bytes();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let b = bytes[index];
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = index;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let token = &text[start..index];
            if token.len() >= min_len && is_identifier_token(token) {
                *counts.entry(token.to_string()).or_insert(0) += 1;
            }
        } else {
            index += 1;
        }
    }
    let mut candidates: Vec<(String, usize)> = counts
        .into_iter()
        .filter(|(token, count)| token.len() >= min_len && *count >= min_count)
        .collect();
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    candidates.truncate(24);
    if candidates.is_empty() {
        return (text.to_string(), Vec::new());
    }
    let mut alias_by_token: BTreeMap<String, String> = BTreeMap::new();
    let mut legend: Vec<(String, String)> = Vec::new();
    for (position, (token, _)) in candidates.iter().enumerate() {
        let alias = format!("§{}", position + 1);
        alias_by_token.insert(token.clone(), alias.clone());
        legend.push((alias, token.clone()));
    }
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let b = bytes[index];
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = index;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let token = &text[start..index];
            match alias_by_token.get(token) {
                Some(alias) => out.push_str(alias),
                None => out.push_str(token),
            }
        } else {
            let ch = text[index..].chars().next().unwrap_or(' ');
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    (out, legend)
}

pub fn legend_line(legend: &[(String, String)]) -> Option<String> {
    if legend.is_empty() {
        return None;
    }
    let entries: Vec<String> = legend
        .iter()
        .map(|(alias, identifier)| format!("{alias} = {identifier}"))
        .collect();
    Some(format!("Legend: {}", entries.join("; ")))
}

pub fn expand_aliases(text: &str, legend: &[(String, String)]) -> String {
    let aliases: BTreeMap<&str, &str> = legend
        .iter()
        .map(|(alias, value)| (alias.as_str(), value.as_str()))
        .collect();
    let mut result = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let ch = text[index..].chars().next().expect("valid UTF-8 boundary");
        let start = index;
        index += ch.len_utf8();
        if ch == '§' {
            while index < text.len() && text.as_bytes()[index].is_ascii_digit() {
                index += 1;
            }
            let token = &text[start..index];
            result.push_str(aliases.get(token).copied().unwrap_or(token));
        } else {
            result.push(ch);
        }
    }
    result
}

/// A sentence unit with its leading separator and scoring metadata.
#[derive(Debug, Clone)]
pub struct Sentence {
    pub lead: String,
    pub text: String,
    pub mandatory: bool,
    pub tokens: u64,
    pub score: f64,
    pub terms: BTreeSet<String>,
}

/// Splits text into `(leading_whitespace, sentence)` pairs. Newlines always
/// end a sentence; `.`, `!`, `?` end one when followed by whitespace or EOF.
pub fn split_sentences(text: &str) -> Vec<(String, String)> {
    let mut sentences = Vec::new();
    let mut lead = String::new();
    let mut current = String::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let flush = |lead: &mut String, current: &mut String, sentences: &mut Vec<(String, String)>| {
        let trimmed = current.trim_end().to_string();
        if !trimmed.is_empty() {
            sentences.push((std::mem::take(lead), trimmed));
        } else if !current.is_empty() {
            lead.push_str(current);
        }
        current.clear();
    };
    for (pos, (index, ch)) in chars.iter().enumerate() {
        if current.is_empty() && ch.is_whitespace() {
            lead.push(*ch);
            continue;
        }
        if *ch == '\n' {
            flush(&mut lead, &mut current, &mut sentences);
            if sentences.is_empty() {
                lead.push('\n');
            } else {
                lead = "\n".to_string();
            }
            continue;
        }
        current.push(*ch);
        let next = chars.get(pos + 1).map(|(_, c)| *c);
        let boundary = matches!(*ch, '.' | '!' | '?')
            && next.map(|c| c.is_whitespace() || c == '\n').unwrap_or(true);
        if boundary {
            flush(&mut lead, &mut current, &mut sentences);
            //
            let _ = index;
        }
    }
    flush(&mut lead, &mut current, &mut sentences);
    sentences
}

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "that", "with", "this", "from", "have", "will", "are", "was", "were",
    "been", "being", "into", "onto", "over", "under", "then", "than", "them", "they", "their",
    "there", "here", "where", "when", "what", "which", "while", "would", "could", "should",
    "about", "also", "just", "very", "more", "most", "some", "such", "only", "your", "you", "our",
    "but", "not", "can", "may", "might", "must", "let", "its", "it's", "a", "an", "of", "to", "in",
    "on", "is", "be", "as", "at", "by", "or", "if", "so", "we", "he", "she", "his", "her", "has",
    "had", "do", "does", "did", "using", "use", "used", "make", "made", "get",
];

const CONSTRAINT_WORDS: &[&str] = &[
    "must",
    "never",
    "always",
    "required",
    "require",
    "requires",
    "only",
    "error",
    "warning",
    "important",
    "ensure",
    "constraint",
    "mandatory",
    "not",
    "no",
    "don't",
    "cannot",
    "shall",
    "fail",
    "security",
    "except",
    "unless",
    "otherwise",
    "subject to",
    "provided that",
    "notwithstanding",
    "if",
    "until",
    "without",
    "prohibited",
    "prohibit",
    "forbidden",
    "may",
    "consent",
    "approval",
    "approve",
    "authorize",
    "authorise",
    "permission",
    "permitted",
    "inclusive",
    "exclusive",
    "waived",
    "stop",
    "private",
    "confidential",
    "before",
    "after",
];

/// Word-bound matching instead of an unrestricted substring score. Contraction
/// apostrophes and Unicode whitespace are handled conservatively.
fn contains_constraint(text: &str) -> bool {
    let lowered = text.to_lowercase().replace('’', "'");
    let words: Vec<&str> = lowered
        .split(|ch: char| !ch.is_alphanumeric() && ch != '\'')
        .filter(|word| !word.is_empty())
        .collect();
    CONSTRAINT_WORDS.iter().any(|phrase| {
        let pattern: Vec<&str> = phrase.split_whitespace().collect();
        words.windows(pattern.len()).any(|window| window == pattern)
    })
}

pub fn terms_of(text: &str) -> BTreeSet<String> {
    let mut terms = BTreeSet::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            if current.len() >= 3 && !STOP_WORDS.contains(&current.as_str()) {
                terms.insert(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if current.len() >= 3 && !STOP_WORDS.contains(&current.as_str()) {
        terms.insert(current);
    }
    terms
}

/// Builds scored sentences, forcing mandatory retention for sentences that
/// contain anchors, keep-phrases or headings.
pub fn build_sentences(
    text: &str,
    keep_phrases_lower: &[String],
    token_estimator: fn(&str) -> u64,
) -> Vec<Sentence> {
    // Retain the entire surrounding context when a constraint is present:
    // dropping an antecedent or an exception can reverse its effect.
    let constrained_context = contains_constraint(text);
    let full_lower = text.to_ascii_lowercase();
    let keep_context = keep_phrases_lower
        .iter()
        .any(|phrase| !phrase.is_empty() && full_lower.contains(phrase));
    let literal_context = has_protected_syntax(text);
    let raw = split_sentences(text);
    let total = raw.len();
    let mut doc_freq: BTreeMap<String, usize> = BTreeMap::new();
    let mut sentence_terms: Vec<BTreeSet<String>> = Vec::with_capacity(total);
    for (_, sentence) in &raw {
        let terms = terms_of(sentence);
        for term in &terms {
            *doc_freq.entry(term.clone()).or_insert(0) += 1;
        }
        sentence_terms.push(terms);
    }
    let mut sentences = Vec::with_capacity(total);
    for (index, ((lead, sentence), terms)) in raw.into_iter().zip(sentence_terms).enumerate() {
        let lower = sentence.to_ascii_lowercase();
        let keep_phrase = keep_phrases_lower
            .iter()
            .any(|phrase| !phrase.is_empty() && lower.contains(phrase));
        let heading = sentence.trim_start().starts_with('#');
        let mandatory = constrained_context
            || keep_context
            || literal_context
            || keep_phrase
            || heading
            || sentence_has_anchor(&sentence);
        let mut score = 0.0_f64;
        for term in &terms {
            let df = *doc_freq.get(term).unwrap_or(&1) as f64;
            score += 1.0 / (1.0 + df.ln());
        }
        if index == 0 {
            score += 0.8;
        }
        if index + 1 == total {
            score += 0.25;
        }
        if contains_constraint(&sentence) {
            score += 0.7;
        }
        let tokens = token_estimator(&sentence);
        if tokens > 120 {
            score -= 0.3;
        }
        if tokens <= 3 {
            score *= 0.5;
        }
        sentences.push(Sentence {
            lead,
            text: sentence,
            mandatory,
            tokens,
            score,
            terms,
        });
    }
    sentences
}

/// Selects sentences in original order: every mandatory sentence is kept, then
/// optional sentences are added by score (with a diversity penalty) while the
/// running token estimate stays within `budget_tokens`.
pub fn select_sentences(sentences: Vec<Sentence>, budget_tokens: u64) -> (String, u64) {
    let total = sentences.len();
    let mut selected = vec![false; total];
    let mut used = 0u64;
    let mut selected_terms: BTreeSet<String> = BTreeSet::new();
    for (index, sentence) in sentences.iter().enumerate() {
        if sentence.mandatory {
            selected[index] = true;
            used = used.saturating_add(sentence.tokens);
            selected_terms.extend(sentence.terms.iter().cloned());
        }
    }
    let mut remaining: Vec<usize> = (0..total)
        .filter(|index| !sentences[*index].mandatory)
        .collect();
    loop {
        // Pick the highest adjusted-score candidate that still fits.
        let mut best: Option<(usize, f64)> = None;
        for &index in &remaining {
            let sentence = &sentences[index];
            let overlap = if sentence.terms.is_empty() {
                0.0
            } else {
                let shared = sentence
                    .terms
                    .iter()
                    .filter(|term| selected_terms.contains(*term))
                    .count() as f64;
                shared / sentence.terms.len() as f64
            };
            let adjusted = sentence.score * (1.0 - 0.5 * overlap);
            if used.saturating_add(sentence.tokens) > budget_tokens {
                continue;
            }
            if best.map(|(_, score)| adjusted > score).unwrap_or(true) {
                best = Some((index, adjusted));
            }
        }
        let Some((index, _)) = best else { break };
        selected[index] = true;
        used = used.saturating_add(sentences[index].tokens);
        selected_terms.extend(sentences[index].terms.iter().cloned());
        remaining.retain(|i| *i != index);
    }
    if !selected.iter().any(|kept| *kept) && total > 0 {
        let best = sentences
            .iter()
            .enumerate()
            .max_by(|a, b| {
                a.1.score
                    .partial_cmp(&b.1.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(index, _)| index)
            .unwrap_or(0);
        selected[best] = true;
    }
    let mut out = String::new();
    let mut omitted = 0u64;
    for (index, sentence) in sentences.iter().enumerate() {
        if !selected[index] {
            omitted += 1;
            continue;
        }
        if !out.is_empty() {
            if sentence.lead.contains('\n') {
                let newlines = sentence.lead.matches('\n').count().clamp(1, 2);
                out.push_str(&"\n".repeat(newlines));
            } else if !sentence.lead.is_empty() {
                out.push(' ');
            }
        }
        out.push_str(&sentence.text);
    }
    if omitted > 0 {
        let marker = if omitted == 1 {
            "[omitted 1 sentence]".to_string()
        } else {
            format!("[omitted {omitted} sentences]")
        };
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&marker);
    }
    (out, omitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_normalization_collapses_blank_lines_and_trailing_spaces() {
        let text = "a  b   \r\n\r\n\r\n\r\nc   \n";
        let lossless = normalize_whitespace(text, false);
        assert_eq!(lossless, "a  b\n\nc");
        let collapsed = normalize_whitespace(text, true);
        assert_eq!(collapsed, "a b\n\nc");
        assert_eq!(
            normalize_whitespace("   indented   code", true),
            "   indented   code"
        );
    }

    #[test]
    fn log_folding_collapses_repeated_runs_and_keeps_anchor_mentions() {
        let text = "x\nx\nx\nx\nitem 123\nitem 123\nitem 123\nkeep\nkeep";
        let (folded, removed) = fold_repeated_lines(text);
        assert!(folded.contains("x [x4]"));
        assert!(folded.contains("item 123 [x3]"));
        assert_eq!(folded.matches("item 123").count(), 1);
        assert_eq!(removed, 5);
    }

    #[test]
    fn alias_table_roundtrips_through_legend() {
        let text = "loadUserProfile loadUserProfile loadUserProfile otherThing";
        let (aliased, legend) = alias_repeated_identifiers(text, 10, 2);
        assert!(aliased.contains("§1"));
        assert_eq!(legend[0].1, "loadUserProfile");
        let restored = expand_aliases(&aliased, &legend);
        assert_eq!(restored, text);
        let line = legend_line(&legend).expect("legend line");
        assert!(line.starts_with("Legend: §1 = loadUserProfile"));
    }

    #[test]
    fn alias_expansion_prefers_longer_aliases_first() {
        let legend = vec![
            ("§1".to_string(), "shortOne".to_string()),
            ("§10".to_string(), "longIdentifier".to_string()),
        ];
        let expanded = expand_aliases("§10 and §1 and §100", &legend);
        assert_eq!(expanded, "longIdentifier and shortOne and §100");
    }

    #[test]
    fn sentence_splitter_handles_newlines_and_decimals() {
        let text = "First sentence. Value 3.14 stays. Second!\nNext line\n\nThird?";
        let sentences = split_sentences(text);
        let texts: Vec<&str> = sentences.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "First sentence.",
                "Value 3.14 stays.",
                "Second!",
                "Next line",
                "Third?"
            ]
        );
        assert_eq!(sentences[3].0, "\n");
        assert_eq!(sentences[4].0, "\n\n");
    }

    #[test]
    fn selection_keeps_mandatory_sentences_and_respects_budget() {
        let text = "Intro filler sentence one is here. Set port to 8080 right now. Filler two is also present. Call loadUserProfile today. More filler closing sentence.";
        let lower_keep: Vec<String> = Vec::new();
        let sentences = build_sentences(text, &lower_keep, |s| (s.len() as u64 / 4).max(1));
        let (selected_text, omitted) = select_sentences(sentences, 25);
        assert!((2..=3).contains(&omitted), "omitted={omitted}");
        assert!(selected_text.contains("8080"));
        assert!(selected_text.contains("loadUserProfile"));
        assert!(selected_text.contains(&format!("[omitted {omitted} sentences]")));
    }

    #[test]
    fn keep_phrases_force_sentences_even_without_anchors() {
        let text =
            "Generic filler sentence. This one mentions release checklist. Another generic ending.";
        let keep = vec!["release checklist".to_string()];
        let sentences = build_sentences(text, &keep, |s| (s.len() as u64 / 4).max(1));
        let mandatory = sentences.iter().filter(|s| s.mandatory).count();
        assert_eq!(mandatory, 3);
    }
}
