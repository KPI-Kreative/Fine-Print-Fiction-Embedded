//! Romance retelling — turns the AI summary into a serialized romance story
//! in the style of a public-domain author, and renders it with author cards.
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

use crate::{escape_attr, escape_html_inner, inline_format};

/// Maximum chapters rendered, even if the AI returns more.
const MAX_CHAPTERS: usize = 10;

pub struct Author {
    /// Value used by the side-panel picker.
    pub key: &'static str,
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

pub const AUTHORS: [Author; 3] = [
    Author {
        key: "austen",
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
];

/// Authors for a picker value. "blend" returns all three; anything unknown
/// falls back to Austen.
pub fn selected_authors(author_key: &str) -> Vec<&'static Author> {
    let key = author_key.trim().to_lowercase();
    if key == "blend" {
        return AUTHORS.iter().collect();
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
    let authors = selected_authors(author_key);

    let style = if authors.len() == 1 {
        format!("Write in the manner of {}", authors[0].prompt_style)
    } else {
        let voices: Vec<String> = authors.iter().map(|a| format!("- {}", a.prompt_style)).collect();
        format!(
            "Blend these three voices. Let each chapter lean on whichever voice suits \
             its point best, and use each voice at least once:\n{}",
            voices.join("\n")
        )
    };

    let keys: Vec<&str> = authors.iter().map(|a| a.key).collect();

    let system = format!(
        "You retell the fine print of a document as a short serialized romance, so the \
reader is entertained and also remembers what the document requires of them.\n\n\
Style:\n{style}\n\
Write original prose in that manner. Do not quote or copy passages from the author's novels.\n\n\
Story rules:\n\
- Turn the parties into characters (for example, a careful Commission as a guardian and a \
Consultant as a suitor). Keep the same characters in every chapter.\n\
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
fn extract_json_object(text: &str) -> Option<&str> {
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

fn render_story_doc(doc: &StoryDoc, authors: &[&Author]) -> String {
    let mut html = String::new();

    // ── Story ────────────────────────────────────────────────
    html.push_str(r#"<section class="section" id="section-story">"#);
    html.push_str(r#"<h2 class="section-title">💌 Romance Retelling</h2>"#);
    html.push_str(r#"<div class="story-body">"#);
    if !doc.title.trim().is_empty() {
        html.push_str(&format!(r#"<h3 class="story-title">{}</h3>"#, inline_format(doc.title.trim())));
    }
    html.push_str(r#"<ol class="story-chapters">"#);
    for (i, ch) in doc.chapters.iter().enumerate() {
        html.push_str(r#"<li class="story-chapter">"#);
        html.push_str(&format!(
            r#"<h4 class="chapter-heading"><span class="chapter-num">Chapter {}</span>{}</h4>"#,
            i + 1,
            if ch.heading.trim().is_empty() { String::new() } else { format!(" {}", inline_format(ch.heading.trim())) }
        ));
        html.push_str(&format!(r#"<div class="chapter-text">{}</div>"#, render_paragraphs(&ch.story)));
        if !ch.real_point.trim().is_empty() {
            let section = if ch.summary_section.trim().is_empty() {
                String::new()
            } else {
                format!(r#"<span class="real-point-section">{}</span>"#, escape_html_inner(ch.summary_section.trim()))
            };
            html.push_str(&format!(
                r#"<div class="real-point"><div class="real-point-label">📌 The real point{}</div><p>{}</p></div>"#,
                section, inline_format(ch.real_point.trim())
            ));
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

/// Parse the AI's story reply and render it.
/// Returns `{ "ok": bool, "html": string, "error": string }` as JSON.
#[wasm_bindgen]
pub fn render_story_html(ai_text: &str, author_key: &str) -> String {
    let authors = selected_authors(author_key);
    let out = match parse_story(ai_text) {
        Ok(doc) => serde_json::json!({ "ok": true,  "html": render_story_doc(&doc, &authors), "error": "" }),
        Err(e)  => serde_json::json!({ "ok": false, "html": "", "error": e }),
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
    fn test_render_story_html_ok() {
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(&sample_reply(), "austen")).unwrap();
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
    fn test_render_story_html_errors() {
        for bad in ["no json here", "{\"title\": \"cut off", "{\"chapters\": []}"] {
            let out: serde_json::Value =
                serde_json::from_str(&render_story_html(bad, "austen")).unwrap();
            assert_eq!(out["ok"], false, "should fail: {bad}");
            assert!(!out["error"].as_str().unwrap().is_empty());
        }
    }

    #[test]
    fn test_blend_renders_three_cards() {
        let reply = r#"{"chapters":[{"story":"Once."}],"style_notes":[{"author":"Brontë","note":"Reader, I signed."}]}"#;
        let out: serde_json::Value =
            serde_json::from_str(&render_story_html(reply, "blend")).unwrap();
        let html = out["html"].as_str().unwrap();
        assert_eq!(html.matches(r#"class="author-card""#).count(), 3);
        assert!(html.contains("Reader, I signed."));
    }
}
