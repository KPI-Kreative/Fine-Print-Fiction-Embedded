//! Clause matching — finds the passage of the original document that a story
//! chapter's "real point" most likely came from.
//!
//! This runs entirely on the user's device with no AI call, to save tokens.
//! It is keyword ranking (BM25) over short passages of 1–3 sentences, so it
//! returns the *closest* passage, not a guaranteed source. The UI says so.
//!
//! Each match keeps byte offsets into the source text so a later feature
//! (proposed redlines) can point at the exact clause.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

/// Longest passage shown, in bytes. Keeps the clause box readable.
const MAX_PASSAGE_BYTES: usize = 900;
/// Passages of 1, 2 or 3 consecutive sentences are compared.
const MAX_WINDOW: usize = 3;

#[derive(Serialize, Clone, Debug)]
pub struct ClauseMatch {
    /// Byte range of the whole passage in the source text.
    pub start: usize,
    pub end: usize,
    /// Byte range of the best-matching sentence inside the passage.
    pub highlight_start: usize,
    pub highlight_end: usize,
    /// Nearest section heading at or before the passage, e.g. "Section 5.1".
    pub section: String,
    /// "strong", "possible" or "weak".
    pub strength: &'static str,
    pub text: String,
}

// ============================================================================
// Sentences
// ============================================================================

/// Words that end in a period without ending a sentence.
const ABBREVIATIONS: [&str; 16] = [
    "no", "nos", "mr", "mrs", "ms", "dr", "inc", "ltd", "co", "corp",
    "e.g", "i.e", "vs", "st", "sec", "art",
];

/// True if the text before a period ends in a number ("5", "2.1"), a single
/// letter ("A") or a known abbreviation — so "5. Payment" stays one sentence.
fn ends_with_non_terminal(prefix: &str) -> bool {
    let word = prefix
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or("")
        .trim_start_matches(|c: char| c == '(' || c == '"' || c == '\'');
    if word.is_empty() {
        return false;
    }
    if word.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return true;
    }
    if word.chars().count() == 1 && word.chars().all(char::is_alphabetic) {
        return true;
    }
    ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

/// Split text into sentence byte ranges (trimmed, non-empty).
/// Breaks on newlines and on . ! ? ; when followed by a space and a capital
/// letter, digit or opening quote/bracket.
pub fn split_sentences(text: &str) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut start = 0usize;

    let push = |s: usize, e: usize, out: &mut Vec<(usize, usize)>| {
        let slice = &text[s..e];
        let lead  = slice.len() - slice.trim_start().len();
        let trail = slice.len() - slice.trim_end().len();
        if s + lead < e - trail {
            out.push((s + lead, e - trail));
        }
    };

    for (k, &(i, c)) in chars.iter().enumerate() {
        let is_break = match c {
            '\n' => true,
            '.' | '!' | '?' | ';' => {
                let next_is_space = matches!(chars.get(k + 1), Some((_, ' ')) | Some((_, '\n')));
                if !next_is_space {
                    false // "2.1", "$5.00", "e.g.,"
                } else {
                    let following = chars[k + 1..].iter().map(|x| x.1).find(|ch| !ch.is_whitespace());
                    let starts_new = following.map_or(true, |ch| {
                        ch.is_uppercase() || ch.is_ascii_digit() || "(\"'“§".contains(ch)
                    });
                    starts_new && !(c == '.' && ends_with_non_terminal(&text[start..i]))
                }
            }
            _ => false,
        };
        if is_break {
            let end = i + c.len_utf8();
            push(start, end, &mut out);
            start = end;
        }
    }
    push(start, text.len(), &mut out);
    out
}

// ============================================================================
// Section labels
// ============================================================================

fn is_section_number(s: &str) -> bool {
    let s = s.trim_end_matches(|c: char| matches!(c, '.' | ')' | ':' | ','));
    !s.is_empty()
        && s.len() <= 10
        && s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

fn clean_number(s: &str) -> String {
    s.trim_end_matches(|c: char| matches!(c, '.' | ')' | ':' | ',')).to_string()
}

/// "Section 5.1 Payment…" → "Section 5.1"; "5.1 Payment…" → "Section 5.1".
/// A bare number only counts when a capitalised heading word follows it.
pub fn section_label(sentence: &str) -> Option<String> {
    let mut words = sentence.split_whitespace();
    let first = words.next()?;

    if let Some(rest) = first.strip_prefix('§') {
        let num = if rest.is_empty() { words.next()? } else { rest };
        return is_section_number(num).then(|| format!("Section {}", clean_number(num)));
    }

    let lower = first.to_lowercase();
    let keyword = match lower.trim_end_matches('.') {
        "section" | "sec" => Some("Section"),
        "article" | "art" => Some("Article"),
        "clause"          => Some("Clause"),
        _ => None,
    };
    if let Some(kw) = keyword {
        let num = words.next()?;
        return is_section_number(num).then(|| format!("{} {}", kw, clean_number(num)));
    }

    if is_section_number(first) {
        let heading = words.next()?;
        if heading.starts_with(|c: char| c.is_uppercase()) {
            return Some(format!("Section {}", clean_number(first)));
        }
    }
    None
}

/// Section numbers referred to in a query, lower-cased: "(Section 2.B)" → "2.b".
fn section_refs(query: &str) -> Vec<String> {
    let lower = query.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let mut refs = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let w = w.trim_end_matches('.');
        let num = if let Some(rest) = w.strip_prefix('§').filter(|r| !r.is_empty()) {
            Some(rest)
        } else if matches!(w, "section" | "sec" | "clause" | "article" | "art" | "§") {
            words.get(i + 1).copied()
        } else {
            None
        };
        if let Some(n) = num.filter(|n| is_section_number(n)) {
            refs.push(clean_number(n));
        }
    }
    refs
}

/// "5.1" in a label matches a ref of "5.1", "5.1.a" or "5".
fn section_matches(label: &str, refs: &[String]) -> bool {
    let num = match label.rsplit(' ').next() {
        Some(n) => n.to_lowercase(),
        None => return false,
    };
    refs.iter().any(|r| *r == num || r.starts_with(&format!("{num}.")) || num.starts_with(&format!("{r}.")))
}

// ============================================================================
// Tokens
// ============================================================================

fn stem(word: &str) -> String {
    if word.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return word.to_string();
    }
    let n = word.len();
    if n > 4 && word.ends_with("ies") {
        return format!("{}y", &word[..n - 3]);
    }
    if n > 5 && word.ends_with("ing") {
        return word[..n - 3].to_string();
    }
    if n > 4 && word.ends_with("ed") {
        return word[..n - 2].to_string();
    }
    if n > 3 && word.ends_with('s') && !word.ends_with("ss") {
        return word[..n - 1].to_string();
    }
    word.to_string()
}

/// Lower-cased, stemmed content words. "$5,000.00" → "5000.00".
pub fn tokens(text: &str, stop: &HashSet<&'static str>) -> Vec<String> {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();

    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.is_empty() {
            let is_num = cur.starts_with(|c: char| c.is_ascii_digit());
            if (is_num || cur.chars().count() >= 3) && !stop.contains(cur.as_str()) {
                out.push(stem(cur));
            }
            cur.clear();
        }
    };

    for (i, &c) in chars.iter().enumerate() {
        let digits_so_far = !cur.is_empty() && cur.chars().all(|d| d.is_ascii_digit() || d == '.');
        let next_is_digit = chars.get(i + 1).map_or(false, |d| d.is_ascii_digit());
        if c.is_alphanumeric() {
            cur.push(c);
        } else if c == ',' && digits_so_far && next_is_digit {
            // thousands separator: keep the number whole
        } else if c == '.' && digits_so_far && next_is_digit {
            cur.push('.');
        } else {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

// ============================================================================
// Matching
// ============================================================================

/// Pre-processed document, built once and reused for every chapter.
pub struct ClauseIndex<'a> {
    text: &'a str,
    sentences: Vec<(usize, usize)>,
    sentence_tokens: Vec<Vec<String>>,
    /// Nearest section label at or before each sentence.
    sentence_section: Vec<String>,
    idf: HashMap<String, f64>,
    avg_len: f64,
    stop: HashSet<&'static str>,
}

impl<'a> ClauseIndex<'a> {
    pub fn new(text: &'a str) -> Self {
        let stop = crate::stop_words_set();
        let sentences = split_sentences(text);
        let sentence_tokens: Vec<Vec<String>> =
            sentences.iter().map(|&(s, e)| tokens(&text[s..e], &stop)).collect();

        let mut sentence_section = Vec::with_capacity(sentences.len());
        let mut current = String::new();
        for &(s, e) in &sentences {
            if let Some(label) = section_label(&text[s..e]) {
                current = label;
            }
            sentence_section.push(current.clone());
        }

        let n = sentences.len().max(1) as f64;
        let mut df: HashMap<String, usize> = HashMap::new();
        for toks in &sentence_tokens {
            let unique: HashSet<&String> = toks.iter().collect();
            for t in unique {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
        }
        let idf = df
            .into_iter()
            .map(|(t, d)| (t, ((n - d as f64 + 0.5) / (d as f64 + 0.5) + 1.0).ln()))
            .collect();

        let total: usize = sentence_tokens.iter().map(Vec::len).sum();
        let avg_len = (total as f64 / n).max(1.0);

        ClauseIndex { text, sentences, sentence_tokens, sentence_section, idf, avg_len, stop }
    }

    /// Weight for a term that never appears in the document.
    fn missing_idf(&self) -> f64 {
        (self.sentences.len() as f64 + 1.0).ln().max(1.0)
    }

    /// BM25 score of sentences `from..=to` for weighted query terms.
    fn score(&self, from: usize, to: usize, query: &[(String, f64)]) -> f64 {
        const K1: f64 = 1.2;
        const B: f64 = 0.75;
        let mut tf: HashMap<&str, f64> = HashMap::new();
        let mut len = 0usize;
        for toks in &self.sentence_tokens[from..=to] {
            len += toks.len();
            for t in toks {
                *tf.entry(t.as_str()).or_insert(0.0) += 1.0;
            }
        }
        let avg = self.avg_len * (to - from + 1) as f64;
        query
            .iter()
            .map(|(term, weight)| {
                let f = tf.get(term.as_str()).copied().unwrap_or(0.0);
                if f == 0.0 {
                    return 0.0;
                }
                let idf = self.idf.get(term).copied().unwrap_or(0.0);
                weight * idf * f * (K1 + 1.0) / (f + K1 * (1.0 - B + B * len as f64 / avg))
            })
            .sum()
    }

    /// Find the passage that best matches `real_point`. `context` (chapter
    /// heading and summary section) counts for half as much.
    pub fn find(&self, real_point: &str, context: &str) -> Option<ClauseMatch> {
        if self.sentences.is_empty() {
            return None;
        }

        let mut weights: HashMap<String, f64> = HashMap::new();
        for t in tokens(real_point, &self.stop) {
            weights.insert(t, 1.0);
        }
        for t in tokens(context, &self.stop) {
            weights.entry(t).or_insert(0.5);
        }
        if weights.is_empty() {
            return None;
        }
        let query: Vec<(String, f64)> = weights.into_iter().collect();
        let refs = section_refs(&format!("{real_point} {context}"));

        // Best passage of 1–3 sentences
        let mut best: Option<(f64, usize, usize)> = None;
        for from in 0..self.sentences.len() {
            for size in 1..=MAX_WINDOW {
                let to = from + size - 1;
                if to >= self.sentences.len() {
                    break;
                }
                if self.sentences[to].1 - self.sentences[from].0 > MAX_PASSAGE_BYTES && size > 1 {
                    break;
                }
                // A passage must not start or end on an unrelated sentence
                if self.score(from, from, &query) <= 0.0 || self.score(to, to, &query) <= 0.0 {
                    continue;
                }
                let mut s = self.score(from, to, &query);
                s *= 1.0 - 0.08 * (size - 1) as f64; // prefer shorter passages
                if !refs.is_empty()
                    && (from..=to).any(|k| section_matches(&self.sentence_section[k], &refs))
                {
                    s = s * 1.5 + 2.0;
                }
                if best.map_or(true, |(b, _, _)| s > b) {
                    best = Some((s, from, to));
                }
            }
        }
        let (_, from, to) = best?;

        // Highlight the single best sentence in the passage
        let hl = (from..=to)
            .max_by(|&a, &b| {
                self.score(a, a, &query)
                    .partial_cmp(&self.score(b, b, &query))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(from);

        // How much of the real point's vocabulary the passage covers, weighted by rarity
        let passage: HashSet<&String> = self.sentence_tokens[from..=to].iter().flatten().collect();
        let point_terms: HashSet<String> = tokens(real_point, &self.stop).into_iter().collect();
        let (mut hit, mut all) = (0.0, 0.0);
        for t in &point_terms {
            let w = self.idf.get(t).copied().unwrap_or_else(|| self.missing_idf());
            all += w;
            if passage.contains(t) {
                hit += w;
            }
        }
        let coverage = if all > 0.0 { hit / all } else { 0.0 };
        let strength = if coverage >= 0.45 {
            "strong"
        } else if coverage >= 0.25 {
            "possible"
        } else {
            "weak"
        };

        let (start, end) = (self.sentences[from].0, self.sentences[to].1);
        Some(ClauseMatch {
            start,
            end,
            highlight_start: self.sentences[hl].0,
            highlight_end: self.sentences[hl].1,
            section: self.sentence_section[hl].clone(),
            strength,
            text: self.text[start..end].to_string(),
        })
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    const CONTRACT: &str = "SMALL BUSINESS TERMS AND CONDITIONS\n\
1. Definitions In these terms, the Company means Acme Ltd. and the Client means the buyer.\n\
2. Payment Terms The Client shall pay all invoices within 30 days of the invoice date. \
Late payments incur interest of 1.5% per month. A deposit of $5,000 is due on signing.\n\
3. Termination Either party may terminate this agreement with 14 days written notice. \
On termination the Client must return all Company property.\n\
4. Liability The Company is not liable for indirect or consequential losses. \
Total liability is capped at the fees paid in the previous 12 months.";

    fn find(text: &str, point: &str) -> ClauseMatch {
        ClauseIndex::new(text).find(point, "").expect("should match")
    }

    #[test]
    fn test_split_sentences_keeps_numbered_headings() {
        let text = "2. Payment Terms The Client pays $5.00 now. Mr. Smith agrees, e.g. today. Next one";
        let parts: Vec<&str> = split_sentences(text).iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(parts, vec![
            "2. Payment Terms The Client pays $5.00 now.",
            "Mr. Smith agrees, e.g. today.",
            "Next one",
        ]);
    }

    #[test]
    fn test_section_label() {
        assert_eq!(section_label("Section 5.1 Payment"), Some("Section 5.1".into()));
        assert_eq!(section_label("§ 4 Fees"), Some("Section 4".into()));
        assert_eq!(section_label("Article IV"), None);
        assert_eq!(section_label("3. Termination Either party"), Some("Section 3".into()));
        assert_eq!(section_label("30 days later"), None);
        assert_eq!(section_refs("Late fees apply (Section 2.B)."), vec!["2.b".to_string()]);
    }

    #[test]
    fn test_tokens_keep_amounts_whole() {
        let stop = crate::stop_words_set();
        let t = tokens("A deposit of $5,000.00 and 1.5% fees", &stop);
        assert_eq!(t, vec!["deposit", "5000.00", "1.5", "fee"]);
    }

    #[test]
    fn test_finds_payment_clause() {
        let m = find(CONTRACT, "You must pay each invoice within **30 days**.");
        assert!(m.text.contains("within 30 days"), "got: {}", m.text);
        assert_eq!(m.section, "Section 2");
        assert_eq!(&CONTRACT[m.start..m.end], m.text);
        assert!(CONTRACT[m.highlight_start..m.highlight_end].contains("30 days"));
    }

    #[test]
    fn test_finds_termination_and_liability() {
        let m = find(CONTRACT, "Either side can end the agreement with 14 days notice.");
        assert_eq!(m.section, "Section 3");
        assert_eq!(m.strength, "strong");

        let m = find(CONTRACT, "Liability is capped at fees from the last 12 months.");
        assert_eq!(m.section, "Section 4");
    }

    #[test]
    fn test_section_reference_boost() {
        // "notice" alone is vague; the section number points to Section 3
        let m = ClauseIndex::new(CONTRACT).find("Written notice is required (Section 3).", "").unwrap();
        assert_eq!(m.section, "Section 3");
    }

    #[test]
    fn test_pdf_style_single_line() {
        // PDF pages arrive as one long line
        let flat = CONTRACT.replace('\n', " ");
        let m = find(&flat, "A $5,000 deposit is due when you sign.");
        assert!(m.text.contains("$5,000"), "got: {}", m.text);
        assert_eq!(m.section, "Section 2");
    }

    #[test]
    fn test_no_match_and_weak_match() {
        let idx = ClauseIndex::new(CONTRACT);
        assert!(idx.find("Zebras enjoy xylophones.", "").is_none());
        assert!(ClauseIndex::new("").find("anything", "").is_none());
        let m = idx.find("Client privacy, data storage and cookies; the Client.", "").unwrap();
        assert_ne!(m.strength, "strong");
    }
}
