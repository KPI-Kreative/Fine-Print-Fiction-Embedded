//! Story retelling — turns the AI summary into a serialized romance or adventure
//! story in the style of a public-domain author, and renders it with author cards.
//!
//! Exports:
//!   * `build_story_prompt()` – system + user prompt JSON for the AI
//!   * `render_story_html()`  – parses the AI's JSON story and returns
//!                              `{ ok, html, error }` for the side panel
//!
//! Author facts and links are hard-coded here (not written by the AI) so the
//! reader never gets an invented URL.

use serde::Deserialize;
use wasm_bindgen::prelude::*;

use crate::clause::{ClauseIndex, ClauseMatch};
use crate::manga;
use crate::{escape_attr, escape_html_inner, inline_format};

/// Shown on hover/focus of the ⓘ next to each original-clause link.
const CLAUSE_TIP: &str = "To save AI tokens, this clause is found on your device by \
matching the real point against the document's text. It shows the closest passage, so \
accuracy may vary. Check the full document before relying on it.";

/// Maximum chapters rendered, even if the AI returns more.
const MAX_CHAPTERS: usize = 10;

pub struct Author {
    /// Value used by the side-panel picker.
    pub key: &'static str,
    /// "romance" or "adventure".
    pub genre: &'static str,
    /// Lower-case fragment used to match the AI's style notes to an author.
    pub match_token: &'static str,
    pub name: &'static str,
    pub years: &'static str,
    pub known_for: &'static str,
    /// Plain description shown to the reader on the author card.
    pub style: &'static str,
    /// Style instructions given to the AI.
    pub prompt_style: &'static str,
    pub wikipedia: &'static str,
    pub gutenberg: &'static str,
    pub open_library: &'static str,
}

pub const AUTHORS: [Author; 7] = [
    Author {
        key: "austen",
        genre: "romance",
        match_token: "austen",
        name: "Jane Austen",
        years: "1775–1817",
        known_for: "Pride and Prejudice, Sense and Sensibility, Emma, Persuasion",
        style: "Witty, ironic narration about manners, money and marriage. A knowing \
                narrator slips into characters' private thoughts, and much of the \
                drama plays out in sharp, polite dialogue.",
        prompt_style: "Jane Austen: a poised, ironic narrator; witty, precise dialogue; \
                free indirect speech that dips into a character's private judgments; \
                close attention to fortunes, incomes, settlements and social standing; \
                gentle satire of pride and folly; a restrained romance won through good sense.",
        wikipedia: "https://en.wikipedia.org/wiki/Jane_Austen",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=Jane+Austen",
        open_library: "https://openlibrary.org/authors/OL21594A",
    },
    Author {
        key: "bronte",
        genre: "romance",
        match_token: "bront",
        name: "Charlotte Brontë",
        years: "1816–1855",
        known_for: "Jane Eyre, Villette, Shirley, The Professor",
        style: "An intense first-person voice with Gothic atmosphere. A spirited, \
                principled heroine speaks straight to the reader, and passion is \
                weighed against conscience and independence.",
        prompt_style: "Charlotte Brontë: an intense first-person narrator who sometimes \
                addresses the reader directly (\"Reader, ...\"); Gothic atmosphere of \
                storms, firelight and old houses; fierce moral independence; passion \
                tested against conscience; vivid, emotional imagery.",
        wikipedia: "https://en.wikipedia.org/wiki/Charlotte_Bront%C3%AB",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=Charlotte+Bronte",
        open_library: "https://openlibrary.org/authors/OL113362A",
    },
    Author {
        key: "gaskell",
        genre: "romance",
        match_token: "gaskell",
        name: "Elizabeth Gaskell",
        years: "1810–1865",
        known_for: "North and South, Cranford, Mary Barton, Wives and Daughters",
        style: "Warm social realism. She shows how work, wages and class shape \
                people's lives, and gives both sides of a dispute a fair hearing, as \
                in the mill-owner romance of North and South.",
        prompt_style: "Elizabeth Gaskell: compassionate social realism; everyday detail \
                of work, wages, households and community; sympathy for both sides of a \
                dispute between employer and worker; a romance that grows from \
                misunderstanding to mutual respect; gentle small-town humour.",
        wikipedia: "https://en.wikipedia.org/wiki/Elizabeth_Gaskell",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=Elizabeth+Gaskell",
        open_library: "https://openlibrary.org/authors/OL113828A",
    },
    Author {
        key: "lovecraft",
        genre: "adventure",
        match_token: "lovecraft",
        name: "H. P. Lovecraft",
        years: "1890–1937",
        known_for: "The Call of Cthulhu, At the Mountains of Madness, The Shadow over Innsmouth",
        style: "Cosmic dread and slow-building mystery. A learned, anxious narrator \
                uncovers something vast and ancient, and ornate, archaic prose makes \
                the unknown feel larger than the people facing it.",
        prompt_style: "H. P. Lovecraft: a learned, uneasy first-person narrator piecing \
                together a discovery from old records and strange evidence; ornate, \
                archaic vocabulary; slow-building dread of something vast and ancient; \
                suggestion rather than gore; an expedition into the unknown.",
        wikipedia: "https://en.wikipedia.org/wiki/H._P._Lovecraft",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=H.+P.+Lovecraft",
        open_library: "https://openlibrary.org/search?author=H.+P.+Lovecraft",
    },
    Author {
        key: "doyle",
        genre: "adventure",
        match_token: "doyle",
        name: "Arthur Conan Doyle",
        years: "1859–1930",
        known_for: "The Adventures of Sherlock Holmes, The Hound of the Baskervilles, The Lost World",
        style: "Clear, brisk detective storytelling. A loyal companion narrates while a \
                brilliant investigator notices small details, reasons step by step, \
                and explains the solution at the end.",
        prompt_style: "Arthur Conan Doyle: a loyal, observant narrator in the manner of Dr. \
                Watson recounting a case; a brilliant investigator who notices small \
                details and explains each deduction step by step; Victorian settings of \
                fog, telegrams and hansom cabs; brisk pacing; a satisfying reveal.",
        wikipedia: "https://en.wikipedia.org/wiki/Arthur_Conan_Doyle",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=Arthur+Conan+Doyle",
        open_library: "https://openlibrary.org/search?author=Arthur+Conan+Doyle",
    },
    Author {
        key: "london",
        genre: "adventure",
        match_token: "london",
        name: "Jack London",
        years: "1876–1916",
        known_for: "The Call of the Wild, White Fang, To Build a Fire, The Sea-Wolf",
        style: "Lean, muscular prose about survival. Harsh wilderness, cold and hunger \
                test the characters, and the story shows what endurance and good \
                judgment cost.",
        prompt_style: "Jack London: lean, muscular, direct prose; harsh frontier \
                wilderness of snow, sea and trail; survival against cold, hunger and \
                distance; unsentimental naturalism where bad judgment is punished; \
                strong physical detail and a driving pace.",
        wikipedia: "https://en.wikipedia.org/wiki/Jack_London",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=Jack+London",
        open_library: "https://openlibrary.org/search?author=Jack+London",
    },
    Author {
        key: "suntzu",
        genre: "adventure",
        match_token: "tzu",
        name: "Sun Tzu",
        years: "c. 5th century BC",
        known_for: "The Art of War",
        style: "Short, strategic maxims about preparation, terrain, timing and \
                knowing yourself and your opponent. A campaign is won by planning \
                before the battle begins.",
        prompt_style: "Sun Tzu (The Art of War): calm, aphoristic maxims on strategy; a \
                campaign framed as preparation, terrain, timing and knowing both \
                yourself and your opponent; victory through planning rather than \
                force; each chapter can open or close with a short maxim in the \
                manner of the Art of War, written fresh and not quoted.",
        wikipedia: "https://en.wikipedia.org/wiki/Sun_Tzu",
        gutenberg: "https://www.gutenberg.org/ebooks/search/?query=Sun+Tzu",
        open_library: "https://openlibrary.org/search?author=Sun+Tzu",
    },
];

/// Authors for a picker value. "blend" returns the three romance authors,
/// "blend-adventure" the four adventure authors; anything unknown falls back
/// to Austen.
pub fn selected_authors(author_key: &str) -> Vec<&'static Author> {
    let key = author_key.trim().to_lowercase();
    match key.as_str() {
        "blend"           => return AUTHORS.iter().filter(|a| a.genre == "romance").collect(),
        "blend-adventure" => return AUTHORS.iter().filter(|a| a.genre == "adventure").collect(),
        _ => {}
    }
    vec![AUTHORS.iter().find(|a| a.key == key).unwrap_or(&AUTHORS[0])]
}
// ============================================================================
// Prompt
// ============================================================================

/// Build the AI prompt that retells `summary_md` as a romance.
/// Returns `{ "system": ..., "user": ... }` as a JSON string.
#[wasm_bindgen]
pub fn build_story_prompt(summary_md: &str, page_title: &str, author_key: &str) -> String {
    if manga::is_manga(author_key) {
        return manga::build_prompt(summary_md, page_title);
    }
    let authors = selected_authors(author_key);
    let genre = authors[0].genre;

    let style = if authors.len() == 1 {
        format!("Write in the manner of {}", authors[0].prompt_style)
    } else {
        let voices: Vec<String> = authors.iter().map(|a| format!("- {}", a.prompt_style)).collect();
        format!(
            "Blend these {} voices. Let each chapter lean on whichever voice suits \
             its point best, and use each voice at least once:\n{}",
            authors.len(),
            voices.join("\n")
        )
    };

    let keys: Vec<&str> = authors.iter().map(|a| a.key).collect();

    let casting = if genre == "adventure" {
        "for example, a careful Commission as the expedition's patron and a Consultant as \
the guide hired to lead it"
    } else {
        "for example, a careful Commission as a guardian and a Consultant as a suitor"
    };

    let system = format!(
        "You retell the fine print of a document as a short serialized {genre} story, so the \
reader is entertained and also remembers what the document requires of them.\n\n\
Style:\n{style}\n\
Write original prose in that manner. Do not quote or copy passages from the author's novels.\n\n\
Story rules:\n\
- Turn the parties into characters ({casting}). Keep the same characters in every chapter.\n\
- Write 4 to 8 chapters. Each chapter retells exactly one key point from the summary, in the \
summary's order. Cover what must be done, money, benefits, and the risks of not complying. \
Give points about money priority.\n\
- Keep every real fact: exact amounts, percentages, dates, deadlines, and who must do what. \
Never invent terms, amounts, or consequences that are not in the summary.\n\
- Each chapter's story is 80 to 150 words in 1 to 3 paragraphs.\n\
- Keep it tasteful and suitable for all ages.\n\
- real_point is 1 to 2 plain-language sentences stating the actual fact, with the section \
or clause number if the summary gives one.\n\n\
Respond with only a JSON object, with no Markdown code fences, in exactly this shape:\n\
{{\"title\": \"story title\", \"chapters\": [{{\"heading\": \"chapter title\", \
\"summary_section\": \"the summary section this point comes from\", \
\"story\": \"paragraphs separated by \\n\\n\", \"real_point\": \"the plain fact\"}}], \
\"style_notes\": [{{\"author\": \"author key\", \"note\": \"1 to 2 sentences on how this \
story borrowed that author's style\"}}]}}\n\
style_notes must contain one entry for each of these author keys: {keys}.",
        style = style,
        genre = genre,
        casting = casting,
        keys = keys.join(", "),
    );

    let user = format!(
        "Document title: {}\n\nSummary to retell:\n{}",
        page_title, summary_md
    );

    serde_json::json!({ "system": system, "user": user }).to_string()
}

// ============================================================================
// Parsing the AI response
// ============================================================================

#[derive(Deserialize, Default)]
struct StoryDoc {
    #[serde(default)]
    title: String,
    #[serde(default)]
    chapters: Vec<Chapter>,
    #[serde(default)]
    style_notes: Vec<StyleNote>,
}

#[derive(Deserialize, Default)]
struct Chapter {
    #[serde(default)]
    heading: String,
    #[serde(default)]
    summary_section: String,
    #[serde(default)]
    story: String,
    #[serde(default)]
    real_point: String,
}

#[derive(Deserialize, Default)]
struct StyleNote {
    #[serde(default)]
    author: String,
    #[serde(default)]
    note: String,
}

/// Pull the JSON object out of an AI reply. Models sometimes wrap it in
/// ```json fences or add a sentence before or after it.
pub(crate) fn extract_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end   = text.rfind('}')?;
    if end <= start { return None; }
    Some(&text[start..=end])
}

fn parse_story(ai_text: &str) -> Result<StoryDoc, String> {
    const RETRY: &str = "Click Retell again to try once more.";
    let json = extract_json_object(ai_text).ok_or_else(|| {
        format!("The AI didn't return a story in the expected format. {RETRY}")
    })?;
    let mut doc: StoryDoc = serde_json::from_str(json).map_err(|_| {
        format!("The AI's story was incomplete or badly formatted. {RETRY}")
    })?;
    doc.chapters.retain(|c| !c.story.trim().is_empty());
    doc.chapters.truncate(MAX_CHAPTERS);
    if doc.chapters.is_empty() {
        return Err(format!("The AI returned a story with no chapters. {RETRY}"));
    }
    Ok(doc)
}

// ============================================================================
// Rendering
// ============================================================================

fn render_paragraphs(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", inline_format(p)))
        .collect()
}

fn render_author_card(author: &Author, note: Option<&str>) -> String {
    let link = |href: &str, label: &str| {
        format!(
            r#"<a class="author-link" href="{}" target="_blank" rel="noopener noreferrer">{} ↗</a>"#,
            escape_attr(href), label
        )
    };
    let borrowed = match note {
        Some(n) if !n.trim().is_empty() => format!(
            r#"<p class="author-borrowed"><strong>In this story:</strong> {}</p>"#,
            inline_format(n.trim())
        ),
        _ => String::new(),
    };
    format!(
        r#"<div class="author-card"><h3 class="author-name">{name} <span class="author-years">{years}</span></h3><p class="author-known">Known for: <em>{known}</em></p><p class="author-style">{style}</p>{borrowed}<div class="author-links">{wiki}{gut}{ol}</div></div>"#,
        name     = escape_html_inner(author.name),
        years    = escape_html_inner(author.years),
        known    = escape_html_inner(author.known_for),
        style    = escape_html_inner(author.style),
        borrowed = borrowed,
        wiki     = link(author.wikipedia, "Wikipedia"),
        gut      = link(author.gutenberg, "Project Gutenberg"),
        ol       = link(author.open_library, "Open Library"),
    )
}

fn escape_with_breaks(s: &str) -> String {
    escape_html_inner(s).replace('\n', "<br>")
}

fn info_tip() -> String {
    format!(
        r#"<span class="info-tip" tabindex="0" role="note" aria-label="{tip}" data-tip="{tip}">ⓘ</span>"#,
        tip = escape_attr(CLAUSE_TIP)
    )
}

/// Collapsible box with the matched clause, best sentence highlighted.
pub(crate) fn render_clause(m: Option<&ClauseMatch>) -> String {
    let Some(m) = m else {
        return format!(
            r#"<div class="clause clause-none"><span>📜 No matching clause found in the document text.</span>{}</div>"#,
            info_tip()
        );
    };
    let (label, class) = match m.strength {
        "strong"   => ("Close match", "clause-strong"),
        "possible" => ("Possible match", "clause-possible"),
        _          => ("Weak match: may not be the right clause", "clause-weak"),
    };
    let section = if m.section.is_empty() {
        String::new()
    } else {
        format!(r#"<span class="clause-section">{}</span>"#, escape_html_inner(&m.section))
    };
    // Offsets are byte positions inside m.text, on sentence (char) boundaries
    let (hs, he) = (m.highlight_start - m.start, m.highlight_end - m.start);
    format!(
        r#"<details class="clause"><summary><span class="clause-toggle">📜 Read the original clause</span>{tip}</summary><div class="clause-body"><div class="clause-meta">{section}<span class="clause-strength {class}">{label}</span></div><blockquote class="clause-text">{before}<mark>{hl}</mark>{after}</blockquote></div></details>"#,
        tip     = info_tip(),
        section = section,
        class   = class,
        label   = label,
        before  = escape_with_breaks(&m.text[..hs]),
        hl      = escape_with_breaks(&m.text[hs..he]),
        after   = escape_with_breaks(&m.text[he..]),
    )
}

/// Match each `(heading, summary_section, real_point)` to a clause. Returns
/// one entry per item, or an empty list when there is no source text (clause
/// boxes are then omitted).
pub(crate) fn match_points<'a>(
    items: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    source_text: &str,
) -> Vec<Option<ClauseMatch>> {
    if source_text.trim().is_empty() {
        return Vec::new();
    }
    let index = ClauseIndex::new(source_text);
    items
        .map(|(heading, section, real_point)| {
            let point = if real_point.trim().is_empty() { heading } else { real_point };
            index.find(point, &format!("{} {}", heading, section))
        })
        .collect()
}

fn match_chapters(doc: &StoryDoc, source_text: &str) -> Vec<Option<ClauseMatch>> {
    match_points(
        doc.chapters.iter().map(|c| (c.heading.as_str(), c.summary_section.as_str(), c.real_point.as_str())),
        source_text,
    )
}

/// The 📌 box under each chapter. Empty when there is no real point.
pub(crate) fn render_real_point(summary_section: &str, real_point: &str) -> String {
    if real_point.trim().is_empty() {
        return String::new();
    }
    let section = if summary_section.trim().is_empty() {
        String::new()
    } else {
        format!(r#"<span class="real-point-section">{}</span>"#, escape_html_inner(summary_section.trim()))
    };
    format!(
        r#"<div class="real-point"><div class="real-point-label">📌 The real point{}</div><p>{}</p></div>"#,
        section, inline_format(real_point.trim())
    )
}

fn render_story_doc(doc: &StoryDoc, authors: &[&Author], clauses: &[Option<ClauseMatch>]) -> String {
    let mut html = String::new();

    // ── Story ────────────────────────────────────────────────
    html.push_str(r#"<section class="section" id="section-story">"#);
    let heading = if authors[0].genre == "adventure" { "🧭 Adventure Retelling" } else { "💌 Romance Retelling" };
    html.push_str(&format!(r#"<h2 class="section-title">{}</h2>"#, heading));
    html.push_str(r#"<div class="story-body">"#);
    if !doc.title.trim().is_empty() {
        html.push_str(&format!(r#"<h3 class="story-title">{}</h3>"#, inline_format(doc.title.trim())));
    }
    html.push_str(r#"<ol class="story-chapters">"#);
    for (i, ch) in doc.chapters.iter().enumerate() {
        html.push_str(&format!(r#"<li class="story-chapter" data-chapter="{}">"#, i));
        html.push_str(&format!(
            r#"<h4 class="chapter-heading"><span class="chapter-num">Chapter {}</span>{}</h4>"#,
            i + 1,
            if ch.heading.trim().is_empty() { String::new() } else { format!(" {}", inline_format(ch.heading.trim())) }
        ));
        html.push_str(&format!(r#"<div class="chapter-text">{}</div>"#, render_paragraphs(&ch.story)));
        html.push_str(&render_real_point(&ch.summary_section, &ch.real_point));
        if let Some(m) = clauses.get(i) {
            html.push_str(&render_clause(m.as_ref()));
        }
        html.push_str("</li>");
    }
    html.push_str("</ol></div></section>");

    // ── Author cards ─────────────────────────────────────────
    html.push_str(r#"<section class="section" id="section-authors">"#);
    html.push_str(r#"<h2 class="section-title">✒️ About the Style</h2>"#);
    html.push_str(r#"<div class="author-cards">"#);
    for author in authors {
        let note = doc.style_notes.iter()
            .find(|n| n.author.to_lowercase().contains(author.match_token))
            .map(|n| n.note.as_str());
        html.push_str(&render_author_card(author, note));
    }
    html.push_str("</div></section>");

    html
}

/// Parse the AI's story reply and render it. `source_text` is the document
/// text the summary was made from; each chapter is matched to its closest
/// clause in it (pass "" to skip matching).
///
/// Returns `{ "ok": bool, "html": string, "error": string, "clauses": [...] }`
/// as JSON. `clauses` has one entry per rendered chapter (null if no match)
/// with byte offsets into `source_text`, for the redline feature.
#[wasm_bindgen]
pub fn render_story_html(ai_text: &str, author_key: &str, source_text: &str) -> String {
    if manga::is_manga(author_key) {
        return manga::render_html(ai_text, source_text);
    }
    let authors = selected_authors(author_key);
    let out = match parse_story(ai_text) {
        Ok(doc) => {
            let clauses = match_chapters(&doc, source_text);
            serde_json::json!({
                "ok": true,
                "html": render_story_doc(&doc, &authors, &clauses),
                "error": "",
                "clauses": clauses,
            })
        }
        Err(e) => serde_json::json!({ "ok": false, "html": "", "error": e, "clauses": [] }),
    };
    out.to_string()
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_reply() -> String {
        r#"Here is your story:
```json
{"title":"A Contract of the Heart",
 "chapters":[
   {"heading":"An Agreement Is Proposed","summary_section":"Costs and Money",
    "story":"It is a truth universally acknowledged...\n\nMr. Consultant bowed.",
    "real_point":"Payment is capped at **$5,000** (Section 2.A)."},
   {"heading":"<script>alert(1)</script>","story":"Second chapter.","real_point":""},
   {"heading":"Empty","story":"   ","real_point":"dropped"}
 ],
 "style_notes":[{"author":"austen","note":"Ironic opening line."}]}
```
Enjoy!"#.to_string()
    }

    #[test]
    fn test_selected_authors() {
        assert_eq!(selected_authors("bronte")[0].name, "Charlotte Brontë");
        assert_eq!(selected_authors("blend").len(), 3);
        assert_eq!(selected_authors("unknown")[0].key, "austen");
    }

    #[test]
    fn test_build_story_prompt() {
        let json = build_story_prompt("## Costs and Money\n- **$5,000** cap", "Contract", "gaskell");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let system = v["system"].as_str().unwrap();
        assert!(system.contains("Elizabeth Gaskell"));
        assert!(system.contains("\"chapters\""));
        assert!(!system.contains("Jane Austen"));
        assert!(v["user"].as_str().unwrap().contains("$5,000"));

        let blend = build_story_prompt("x", "y", "blend");
        let v: serde_json::Value = serde_json::from_str(&blend).unwrap();
        let system = v["system"].as_str().unwrap();
        for name in ["Jane Austen", "Charlotte Brontë", "Elizabeth Gaskell"] {
            assert!(system.contains(name), "missing {name}");
        }
    }

    #[test]
    fn test_adventure_authors_and_prompt() {
        assert_eq!(selected_authors("lovecraft")[0].name, "H. P. Lovecraft");
        assert_eq!(selected_authors("suntzu")[0].genre, "adventure");
        assert_eq!(selected_authors("blend-adventure").len(), 4);
        // The romance blend must not pick up adventure authors
        assert!(selected_authors("blend").iter().all(|a| a.genre == "romance"));

        let json = build_story_prompt("## Costs\n- **$5,000** cap", "Contract", "doyle");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let system = v["system"].as_str().unwrap();
        assert!(system.contains("serialized adventure story"));
        assert!(system.contains("Arthur Conan Doyle"));
        assert!(!system.contains("romance"));
        assert!(!system.contains("Jane Austen"));

        let blend = build_story_prompt("x", "y", "blend-adventure");
        let v: serde_json::Value = serde_json::from_str(&blend).unwrap();
        let system = v["system"].as_str().unwrap();
        for name in ["Lovecraft", "Conan Doyle", "Jack London", "Sun Tzu"] {
            assert!(system.contains(name), "missing {name}");
        }
        assert!(system.contains("suntzu"));
    }

    #[test]
    fn test_adventure_render_heading_and_cards() {
        let reply = r#"{"chapters":[{"story":"Once."}],"style_notes":[{"author":"sun tzu","note":"Know your terms."}]}"#;
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(reply, "blend-adventure", "")).unwrap();
        let html = out["html"].as_str().unwrap();
        assert!(html.contains("Adventure Retelling"));
        assert!(!html.contains("Romance Retelling"));
        assert_eq!(html.matches(r#"class="author-card""#).count(), 4);
        assert!(html.contains("Know your terms."));
    }

    #[test]
    fn test_render_story_html_ok() {
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(&sample_reply(), "austen", "")).unwrap();
        assert_eq!(out["ok"], true);
        let html = out["html"].as_str().unwrap();
        // Fenced JSON parsed, blank chapter dropped
        assert!(html.contains("Chapter 1"));
        assert!(html.contains("Chapter 2"));
        assert!(!html.contains("Chapter 3"));
        // Paragraphs, bold amounts and the real-point box
        assert!(html.contains("<p>Mr. Consultant bowed.</p>"));
        assert!(html.contains("<strong>$5,000</strong>"));
        assert!(html.contains("📌 The real point"));
        // AI text is escaped
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        // Hard-coded author card and links
        assert!(html.contains("Jane Austen"));
        assert!(html.contains("Ironic opening line."));
        assert!(html.contains("https://openlibrary.org/authors/OL21594A"));
        assert!(html.contains("https://en.wikipedia.org/wiki/Jane_Austen"));
        assert!(html.contains("gutenberg.org"));
    }

    #[test]
    fn test_render_story_html_with_clauses() {
        let source = "1. Fees The Client pays a fee of $5,000 within 30 days.\n\
2. Privacy The <Company> keeps data for 2 years.";
        let reply = r#"{"chapters":[
            {"heading":"A Price","story":"Once.","real_point":"You pay **$5,000** within 30 days."},
            {"heading":"Secrets","story":"Twice.","real_point":"Data is kept for 2 years."},
            {"heading":"Nothing","story":"Thrice.","real_point":"Zebras play xylophones."}
        ]}"#;
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(reply, "austen", source)).unwrap();
        let html = out["html"].as_str().unwrap();

        // One clause box per chapter, tooltip present, source text escaped
        assert_eq!(html.matches(r#"<details class="clause">"#).count(), 2);
        assert!(html.contains("No matching clause found"));
        assert!(html.contains("<mark>1. Fees The Client pays a fee of $5,000 within 30 days.</mark>"));
        assert!(html.contains("&lt;Company&gt;"));
        assert!(html.contains("To save AI tokens"));
        assert!(html.contains("Section 1"));

        // Structured clause data for the redline feature
        let clauses = out["clauses"].as_array().unwrap();
        assert_eq!(clauses.len(), 3);
        assert_eq!(clauses[0]["section"], "Section 1");
        let (s, e) = (clauses[1]["start"].as_u64().unwrap() as usize, clauses[1]["end"].as_u64().unwrap() as usize);
        assert!(source[s..e].contains("2 years"));
        assert!(clauses[2].is_null());

        // No source text: no clause boxes at all
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(reply, "austen", "")).unwrap();
        assert!(!out["html"].as_str().unwrap().contains("clause"));
    }

    #[test]
    fn test_render_story_html_errors() {
        for bad in ["no json here", "{\"title\": \"cut off", "{\"chapters\": []}"] {
            let out: serde_json::Value =
                serde_json::from_str(&render_story_html(bad, "austen", "")).unwrap();
            assert_eq!(out["ok"], false, "should fail: {bad}");
            assert!(!out["error"].as_str().unwrap().is_empty());
        }
    }

    #[test]
    fn test_blend_renders_three_cards() {
        let reply = r#"{"chapters":[{"story":"Once."}],"style_notes":[{"author":"Brontë","note":"Reader, I signed."}]}"#;
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(reply, "blend", "")).unwrap();
        let html = out["html"].as_str().unwrap();
        assert_eq!(html.matches(r#"class="author-card""#).count(), 3);
        assert!(html.contains("Reader, I signed."));
    }
}
