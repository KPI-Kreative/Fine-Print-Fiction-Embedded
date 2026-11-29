//! Manga retelling: the AI writes a panel-by-panel script (who speaks, with
//! which expression, saying what) and this module checks every choice against
//! the art pack before rendering the panels.
//!
//! The character list, expression names and image paths are hard-coded here,
//! so the AI can never point the side panel at a file that does not exist.
//! Unknown characters fall back to the ally (the narrator) and unknown
//! expressions fall back to the character's default face.

use serde::Deserialize;

use crate::clause::ClauseMatch;
use crate::story::{extract_json_object, match_points, render_clause, render_real_point};
use crate::{escape_attr, escape_html_inner, inline_format};

/// Picker value for the manga genre.
pub const MANGA_KEY: &str = "manga";

/// Face images, relative to src/sidepanel/sidepanel.html.
const FACES_DIR: &str = "../art/manga/faces/";

const MAX_CHAPTERS: usize = 10;
const MAX_PANELS: usize = 6;
/// Longest dialogue line or caption kept, in characters.
const MAX_LINE_CHARS: usize = 300;
const MAX_NAME_CHARS: usize = 40;

struct Character {
    /// File-name prefix in faces/.
    file: &'static str,
    /// Allowed expressions. The first one is the default.
    expressions: &'static [&'static str],
    default_name: &'static str,
    /// Shown on the cast card.
    role: &'static str,
}

const MALE_HERO: Character = Character {
    file: "male_hero",
    expressions: &["neutral", "shocked", "angry", "nervous", "skeptical", "determined"],
    default_name: "The Hero",
    role: "The reader, who has to live with this document.",
};

const FEMALE_HERO: Character = Character {
    file: "female_hero",
    expressions: &["neutral", "shocked", "angry", "worried", "skeptical", "confident"],
    default_name: "The Hero",
    role: "The reader, who has to live with this document.",
};

const COMPANY: Character = Character {
    file: "company",
    expressions: &["neutral", "smug", "scheming", "grinning", "sly", "dismissive"],
    default_name: "The Company",
    role: "Wrote the document and its fine print.",
};

const ALLY: Character = Character {
    file: "ally",
    expressions: &["friendly", "surprised", "explaining", "serious", "calm", "wink"],
    default_name: "The Guide",
    role: "Explains the fine print in plain words.",
};

/// The hero expressions as given to the AI. The two hero sheets differ in
/// two faces, so these are mapped per hero in `pick_expression`.
const HERO_PROMPT_EXPRESSIONS: &str = "neutral, shocked, angry, worried, skeptical, determined";

pub fn is_manga(author_key: &str) -> bool {
    author_key.trim().eq_ignore_ascii_case(MANGA_KEY)
}

// ============================================================================
// Prompt
// ============================================================================

/// Returns `{ "system": ..., "user": ... }` as a JSON string.
pub fn build_prompt(summary_md: &str, page_title: &str) -> String {
    let system = format!(
        "You retell the fine print of a document as a short black-and-white manga, so the \
reader is entertained and also remembers what the document requires of them.\n\n\
Cast. Use only these three characters, the same in every chapter:\n\
- hero: stands in for the reader, who has to live with this document. Choose whether the \
hero is male or female for this story and set \"hero\" to \"male\" or \"female\". Give the \
hero a short first name.\n\
- company: whoever wrote the document (the company, landlord, platform or other party). \
Clever and a little smug, never cartoonishly evil. Give them a name or title that fits.\n\
- ally: a friendly guide who explains the fine print to the hero in plain words. Give \
them a short first name.\n\n\
Each panel must use one of these expressions for its character:\n\
- hero: {hero}\n\
- company: {company}\n\
- ally: {ally}\n\n\
Story rules:\n\
- Write 4 to 8 chapters. Each chapter retells exactly one key point from the summary, in \
the summary's order. Cover what must be done, money, benefits, and the risks of not \
complying. Give points about money priority.\n\
- Each chapter has 3 to 5 panels. Each panel has one speaking character, an expression \
that fits the line, and a line of dialogue of at most 25 words. A panel may also have a \
short narration caption of at most 15 words; use an empty string when it is not needed.\n\
- In each chapter the ally or the company should state the actual term in dialogue, so \
the fact is clear from the panels alone.\n\
- Keep every real fact: exact amounts, percentages, dates, deadlines, and who must do \
what. Never invent terms, amounts, or consequences that are not in the summary.\n\
- Keep it tasteful and suitable for all ages.\n\
- real_point is 1 to 2 plain-language sentences stating the actual fact, with the section \
or clause number if the summary gives one.\n\n\
Respond with only a JSON object, with no Markdown code fences, in exactly this shape:\n\
{{\"title\": \"manga title\", \"hero\": \"male or female\", \
\"names\": {{\"hero\": \"name\", \"company\": \"name\", \"ally\": \"name\"}}, \
\"chapters\": [{{\"heading\": \"chapter title\", \
\"summary_section\": \"the summary section this point comes from\", \
\"panels\": [{{\"character\": \"hero, company or ally\", \"expression\": \"one listed \
expression\", \"line\": \"dialogue\", \"caption\": \"\"}}], \
\"real_point\": \"the plain fact\"}}]}}",
        hero = HERO_PROMPT_EXPRESSIONS,
        company = COMPANY.expressions.join(", "),
        ally = ALLY.expressions.join(", "),
    );

    let user = format!(
        "Document title: {}\n\nSummary to retell:\n{}",
        page_title, summary_md
    );

    serde_json::json!({ "system": system, "user": user }).to_string()
}

// ============================================================================
// Parsing and validation
// ============================================================================

#[derive(Deserialize, Default)]
struct MangaDoc {
    #[serde(default)]
    title: String,
    #[serde(default)]
    hero: String,
    #[serde(default)]
    names: Names,
    #[serde(default)]
    chapters: Vec<MangaChapter>,
}

#[derive(Deserialize, Default)]
struct Names {
    #[serde(default)]
    hero: String,
    #[serde(default)]
    company: String,
    #[serde(default)]
    ally: String,
}

#[derive(Deserialize, Default)]
struct MangaChapter {
    #[serde(default)]
    heading: String,
    #[serde(default)]
    summary_section: String,
    #[serde(default)]
    panels: Vec<Panel>,
    #[serde(default)]
    real_point: String,
}

#[derive(Deserialize, Default)]
struct Panel {
    #[serde(default)]
    character: String,
    #[serde(default)]
    expression: String,
    #[serde(default)]
    line: String,
    #[serde(default)]
    caption: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    Hero,
    Company,
    Ally,
}

/// "female" is checked first because it contains "male".
fn pick_hero(value: &str) -> &'static Character {
    let v = value.trim().to_lowercase();
    if v.contains("female") || v.contains("woman") || v.contains("girl") || v == "f" {
        &FEMALE_HERO
    } else {
        &MALE_HERO
    }
}

/// Anything that is not clearly the hero or the company is spoken by the ally,
/// who narrates.
fn pick_role(value: &str) -> Role {
    let v = value.trim().to_lowercase();
    if v.contains("company") {
        Role::Company
    } else if v.contains("hero") || v.contains("male") || v.contains("reader") {
        Role::Hero
    } else {
        Role::Ally
    }
}

fn pick_expression(character: &Character, value: &str) -> &'static str {
    let v = value.trim().to_lowercase();
    // The two hero sheets differ in two faces; map them onto each other
    let v = match (character.file, v.as_str()) {
        ("male_hero", "worried") => "nervous",
        ("male_hero", "confident") => "determined",
        ("female_hero", "nervous") => "worried",
        ("female_hero", "determined") => "confident",
        _ => v.as_str(),
    };
    character
        .expressions
        .iter()
        .copied()
        .find(|e| *e == v)
        .unwrap_or(character.expressions[0])
}

/// Trim and cut to `max` characters, adding an ellipsis when cut.
fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

fn parse_manga(ai_text: &str) -> Result<MangaDoc, String> {
    const RETRY: &str = "Click Retell again to try once more.";
    let json = extract_json_object(ai_text)
        .ok_or_else(|| format!("The AI didn't return a manga in the expected format. {RETRY}"))?;
    let mut doc: MangaDoc = serde_json::from_str(json)
        .map_err(|_| format!("The AI's manga was incomplete or badly formatted. {RETRY}"))?;
    for ch in &mut doc.chapters {
        ch.panels.retain(|p| !p.line.trim().is_empty() || !p.caption.trim().is_empty());
        ch.panels.truncate(MAX_PANELS);
    }
    doc.chapters.retain(|c| !c.panels.is_empty());
    doc.chapters.truncate(MAX_CHAPTERS);
    if doc.chapters.is_empty() {
        return Err(format!("The AI returned a manga with no panels. {RETRY}"));
    }
    Ok(doc)
}

// ============================================================================
// Rendering
// ============================================================================

/// Validated cast for one story.
struct Cast {
    hero: &'static Character,
    names: [String; 3], // hero, company, ally
}

impl Cast {
    fn new(doc: &MangaDoc) -> Self {
        let hero = pick_hero(&doc.hero);
        let name = |given: &str, fallback: &str| {
            let n = clip(given, MAX_NAME_CHARS);
            if n.is_empty() { fallback.to_string() } else { n }
        };
        Cast {
            hero,
            names: [
                name(&doc.names.hero, hero.default_name),
                name(&doc.names.company, COMPANY.default_name),
                name(&doc.names.ally, ALLY.default_name),
            ],
        }
    }

    fn get(&self, role: Role) -> (&'static Character, &str) {
        match role {
            Role::Hero => (self.hero, &self.names[0]),
            Role::Company => (&COMPANY, &self.names[1]),
            Role::Ally => (&ALLY, &self.names[2]),
        }
    }
}

fn face_img(character: &Character, expression: &str, alt: &str, class: &str) -> String {
    format!(
        r#"<img class="{class}" src="{dir}{file}-{expr}.png" alt="{alt}" loading="lazy">"#,
        class = class,
        dir = FACES_DIR,
        file = character.file,
        expr = expression,
        alt = escape_attr(alt),
    )
}

fn render_panel(panel: &Panel, cast: &Cast) -> String {
    let role = pick_role(&panel.character);
    let (character, name) = cast.get(role);
    let expression = pick_expression(character, &panel.expression);
    // The hero faces the others across the page, like a conversation
    let side = if role == Role::Hero { "manga-left" } else { "manga-right" };

    let caption = clip(&panel.caption, MAX_LINE_CHARS);
    let caption = if caption.is_empty() {
        String::new()
    } else {
        format!(r#"<p class="manga-caption">{}</p>"#, inline_format(&caption))
    };
    let line = clip(&panel.line, MAX_LINE_CHARS);
    let bubble = if line.is_empty() {
        String::new()
    } else {
        format!(
            r#"<p class="manga-bubble"><span class="manga-speaker">{}</span> {}</p>"#,
            escape_html_inner(name),
            inline_format(&line)
        )
    };

    format!(
        r#"<figure class="manga-panel manga-{file} {side}">{img}<figcaption class="manga-text">{caption}{bubble}</figcaption></figure>"#,
        file = character.file,
        side = side,
        img = face_img(character, expression, &format!("{name}, {expression}"), "manga-face"),
        caption = caption,
        bubble = bubble,
    )
}

fn render_cast(cast: &Cast) -> String {
    let mut html = String::from(
        r#"<section class="section" id="section-cast"><h2 class="section-title">🎭 The Cast</h2><div class="cast-cards">"#,
    );
    for role in [Role::Hero, Role::Company, Role::Ally] {
        let (character, name) = cast.get(role);
        html.push_str(&format!(
            r#"<div class="cast-card">{img}<div><h3 class="cast-name">{name}</h3><p class="cast-role">{role}</p></div></div>"#,
            img = face_img(character, character.expressions[0], name, "cast-face"),
            name = escape_html_inner(name),
            role = escape_html_inner(character.role),
        ));
    }
    html.push_str("</div></section>");
    html
}

const ART_FORM_LINK: &str = "https://en.wikipedia.org/wiki/Manga";

/// Credit for the art pack. Manga has no public-domain author to cite like
/// the other genres, so this explains where the art came from instead.
fn render_art_credit() -> String {
    format!(
        r#"<section class="section" id="section-art"><h2 class="section-title">🎨 About the Art</h2><div class="art-credit"><p><strong>Art:</strong> Original characters art-directed by Joann Dobish and generated with ChatGPT (OpenAI).</p><p><strong>The art form:</strong> Manga is a Japanese storytelling tradition. The word was popularized by Katsushika Hokusai's sketchbooks (1814), and modern manga was pioneered by Kitazawa Rakuten in the early 1900s. <a class="author-link" href="{link}" target="_blank" rel="noopener noreferrer">Learn more ↗</a></p><p><strong>Why no artist name?</strong> AI image tools learn from many creators' work, usually without credit, and we can't trace whose. That's the problem we want to fix. Our goal is to replace this art kit with work from credited, paid creators, and the studios or publishers behind them where that's how the work was made.</p></div></section>"#,
        link = escape_attr(ART_FORM_LINK),
    )
}

fn render_manga_doc(doc: &MangaDoc, clauses: &[Option<ClauseMatch>]) -> String {
    let cast = Cast::new(doc);
    let mut html = String::new();

    html.push_str(r#"<section class="section" id="section-story">"#);
    html.push_str(r#"<h2 class="section-title">🎌 Manga Retelling</h2>"#);
    html.push_str(r#"<div class="story-body">"#);
    if !doc.title.trim().is_empty() {
        html.push_str(&format!(r#"<h3 class="story-title">{}</h3>"#, inline_format(doc.title.trim())));
    }
    html.push_str(r#"<ol class="story-chapters">"#);
    for (i, ch) in doc.chapters.iter().enumerate() {
        html.push_str(&format!(r#"<li class="story-chapter manga-chapter" data-chapter="{}">"#, i));
        html.push_str(&format!(
            r#"<h4 class="chapter-heading"><span class="chapter-num">Chapter {}</span>{}</h4>"#,
            i + 1,
            if ch.heading.trim().is_empty() { String::new() } else { format!(" {}", inline_format(ch.heading.trim())) }
        ));
        // .chapter-text is what the 🔊 button reads aloud
        html.push_str(r#"<div class="chapter-text manga-page">"#);
        for panel in &ch.panels {
            html.push_str(&render_panel(panel, &cast));
        }
        html.push_str("</div>");
        html.push_str(&render_real_point(&ch.summary_section, &ch.real_point));
        if let Some(m) = clauses.get(i) {
            html.push_str(&render_clause(m.as_ref()));
        }
        html.push_str("</li>");
    }
    html.push_str("</ol></div></section>");
    html.push_str(&render_cast(&cast));
    html.push_str(&render_art_credit());
    html
}

/// Same contract as `story::render_story_html`:
/// `{ "ok", "html", "error", "clauses" }` as JSON.
pub fn render_html(ai_text: &str, source_text: &str) -> String {
    let out = match parse_manga(ai_text) {
        Ok(doc) => {
            let clauses = match_points(
                doc.chapters.iter().map(|c| (c.heading.as_str(), c.summary_section.as_str(), c.real_point.as_str())),
                source_text,
            );
            serde_json::json!({
                "ok": true,
                "html": render_manga_doc(&doc, &clauses),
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
    use crate::story::{build_story_prompt, render_story_html};

    fn render(reply: &str, source: &str) -> serde_json::Value {
        serde_json::from_str(&render_story_html(reply, "manga", source)).unwrap()
    }

    #[test]
    fn test_prompt_lists_cast_and_expressions() {
        let v: serde_json::Value =
            serde_json::from_str(&build_story_prompt("## Fees\n- **$5,000**", "Contract", "manga")).unwrap();
        let system = v["system"].as_str().unwrap();
        assert!(system.contains("manga"));
        assert!(system.contains("\"panels\""));
        assert!(system.contains("male or female"));
        assert!(system.contains("smug, scheming"));
        assert!(system.contains("friendly, surprised, explaining"));
        assert!(!system.contains("Jane Austen"));
        assert!(v["user"].as_str().unwrap().contains("$5,000"));
    }

    #[test]
    fn test_pickers_fall_back() {
        assert_eq!(pick_hero("female").file, "female_hero");
        assert_eq!(pick_hero("Male").file, "male_hero");
        assert_eq!(pick_hero("").file, "male_hero");
        assert_eq!(pick_role("Company"), Role::Company);
        assert_eq!(pick_role("hero"), Role::Hero);
        assert_eq!(pick_role("narrator"), Role::Ally);
        assert_eq!(pick_expression(&MALE_HERO, "Worried"), "nervous");
        assert_eq!(pick_expression(&FEMALE_HERO, "determined"), "confident");
        assert_eq!(pick_expression(&COMPANY, "smug"), "smug");
        assert_eq!(pick_expression(&COMPANY, "../../evil"), "neutral");
        assert_eq!(pick_expression(&ALLY, "furious"), "friendly");
    }

    #[test]
    fn test_render_panels() {
        let reply = r#"```json
{"title":"The Fine Print","hero":"female",
 "names":{"hero":"Aiko","company":"Mr. <b>Vance</b>","ally":"Ren"},
 "chapters":[
  {"heading":"The Fee","summary_section":"Costs",
   "panels":[
    {"character":"company","expression":"smug","line":"Just sign here.","caption":"Monday."},
    {"character":"hero","expression":"nervous","line":"What does it cost?","caption":""},
    {"character":"ally","expression":"explaining","line":"You pay **$5,000** within 30 days.","caption":""},
    {"character":"dragon","expression":"roar","line":"<script>x</script>","caption":""},
    {"character":"hero","expression":"angry","line":"  ","caption":" "}
   ],
   "real_point":"You pay $5,000 within 30 days."},
  {"heading":"Empty","panels":[],"real_point":"dropped"}
 ]}
```"#;
        let out = render(reply, "");
        assert_eq!(out["ok"], true);
        let html = out["html"].as_str().unwrap();

        assert!(html.contains("Manga Retelling"));
        assert!(html.contains("Chapter 1"));
        assert!(!html.contains("Chapter 2"));
        // Blank panel dropped: four panels remain
        assert_eq!(html.matches("<figure").count(), 4);
        // Validated art paths only; female hero "nervous" maps to "worried"
        assert!(html.contains(r#"src="../art/manga/faces/company-smug.png""#));
        assert!(html.contains("female_hero-worried.png"));
        assert!(html.contains("ally-explaining.png"));
        // Unknown character and expression fall back to the ally's default face
        assert!(html.contains("ally-friendly.png"));
        assert!(!html.contains("roar"));
        assert!(!html.contains("faces/male_hero-"));
        // AI text is escaped
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<b>Vance"));
        assert!(html.contains("Mr. &lt;b&gt;Vance&lt;/b&gt;"));
        assert!(html.contains("<strong>$5,000</strong>"));
        assert!(html.contains(r#"<p class="manga-caption">Monday.</p>"#));
        // Real point and cast
        assert!(html.contains("📌 The real point"));
        assert!(html.contains("🎭 The Cast"));
        assert_eq!(html.matches(r#"class="cast-card""#).count(), 3);
        // No author cards for manga; the art credit replaces them
        assert!(!html.contains("author-card"));
        assert!(html.contains("🎨 About the Art"));
        assert!(html.contains("art-directed by Joann Dobish"));
        assert!(html.contains(r#"href="https://en.wikipedia.org/wiki/Manga""#));
    }

    #[test]
    fn test_defaults_and_clauses() {
        let source = "1. Fees The Client pays a fee of $5,000 within 30 days.\n\
2. Privacy The Company keeps data for 2 years.";
        let reply = r#"{"chapters":[{"heading":"A Price","panels":[{"character":"ally","line":"Pay up."}],
            "real_point":"You pay $5,000 within 30 days."}]}"#;
        let out = render(reply, source);
        let html = out["html"].as_str().unwrap();
        // No hero or names given: male hero and default names
        assert!(html.contains("male_hero-neutral.png"));
        assert!(html.contains("The Guide"));
        assert!(html.contains("The Company"));
        // Clause box and structured clause data, as for the other genres
        assert!(html.contains(r#"<details class="clause">"#));
        assert_eq!(out["clauses"].as_array().unwrap().len(), 1);
        assert_eq!(out["clauses"][0]["section"], "Section 1");
    }

    #[test]
    fn test_errors() {
        for bad in ["nothing", "{\"chapters\": [{\"panels\": []}]}", "{\"chapters\": "] {
            let out = render(bad, "");
            assert_eq!(out["ok"], false, "should fail: {bad}");
            assert!(!out["error"].as_str().unwrap().is_empty());
        }
    }

    #[test]
    fn test_clip() {
        assert_eq!(clip("  hi  ", 5), "hi");
        assert_eq!(clip("abcdef", 3), "abc…");
        assert_eq!(clip("ééééé", 2), "éé…");
    }
}
