//! fine-print-engine — Rust/WASM core for the Fine Print Fiction browser extension.
//!
//! Everything that was previously scattered across JavaScript helpers now lives here:
//!
//! | Migrated from JS              | Rust function(s)                              |
//! |-------------------------------|-----------------------------------------------|
//! | extractPageText() DOM walk    | `extract_text_from_html()`                    |
//! | extractLinks() DOM walk       | `extract_links_from_html()`                   |
//! | markdownToHtml()              | `markdown_to_html()`                          |
//! | escapeHtml() / escapeAttr()   | `escape_html()` / `escape_attr()`             |
//! | safeHostname()                | `safe_hostname()`                             |
//! | API key validation            | `validate_api_key()`                          |
//! | render_summary_html()         | `render_summary_html()`  (new: full HTML out) |
//!
//! JavaScript files are now pure browser-API glue — no logic remains there.

use scraper::{Html, Selector, ElementRef, Node};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

/// Romance retelling: `build_story_prompt()` and `render_story_html()`.
pub mod clause;
pub mod manga;
pub mod story;

// ── Helper: lazy selector ────────────────────────────────────────────────────
macro_rules! sel {
    ($s:expr) => {
        Selector::parse($s).expect("valid selector")
    };
}

// ============================================================================
// Public data types
// ============================================================================

/// Structured page extraction result.
#[derive(Serialize, Deserialize)]
pub struct ExtractedPage {
    pub text: String,
    pub word_count: usize,
    pub reading_time_minutes: f32,
    pub paragraphs: Vec<String>,
}

/// A single anchor link found on the page.
#[derive(Serialize, Deserialize, Clone)]
pub struct SourceLink {
    pub text: String,
    pub url: String,
    /// e.g. "example.com"
    pub domain: String,
    /// "heading" | "content" | "external"
    pub link_type: String,
}

/// Full result handed back to the side-panel JS.
#[derive(Serialize, Deserialize)]
pub struct SummaryResult {
    pub cleaned_text: String,
    pub key_sentences: Vec<String>,
    pub word_count: usize,
    pub reading_time_minutes: f32,
    pub source_links: Vec<SourceLink>,
    pub prompt_text: String,
}

/// Validation result for an OpenAI API key.
#[derive(Serialize, Deserialize)]
pub struct KeyValidation {
    pub valid: bool,
    pub error: String,
}

// ============================================================================
// HTML parsing (migrated from content.js)
// ============================================================================

/// Extract readable plain text from a raw HTML string.
///
/// Strategy (in priority order):
///   1. Look for a semantic main content container:
///      `<article>`, `<main>`, `[role=main]`, `[role=article]`,
///      `#main`, `#content`, `.post-content`, `.article-body`, etc.
///      If found, extract only from there — ignoring the rest of the page.
///   2. Fall back to a full-page walk, skipping known noise elements.
///
/// Both paths skip: `<script>`, `<style>`, `<nav>`, `<footer>`, `<header>`,
/// `<aside>`, `<iframe>`, `<svg>`, and any element whose class/id matches
/// common ad/popup/cookie patterns.
#[wasm_bindgen]
pub fn extract_text_from_html(html: &str) -> String {
    let doc = Html::parse_document(html);

    // Tags that produce paragraph breaks
    const BLOCK: &[&str] = &[
        "p", "h1", "h2", "h3", "h4", "h5", "h6",
        "li", "blockquote", "section", "article", "div", "tr", "td",
    ];

    // Tags whose entire subtree we always skip
    const SKIP: &[&str] = &[
        "script", "style", "noscript", "svg", "iframe",
        "nav", "footer", "header", "aside", "form",
        "button", "input", "select", "textarea",
    ];

    // Try candidate selectors from most to least specific
    let candidates = [
        "article",
        "main",
        "[role=main]",
        "[role=article]",
        "#main-content",
        "#main",
        "#content",
        "#article",
        "#article-body",
        ".article-body",
        ".article__body",
        ".article-content",
        ".post-content",
        ".post-body",
        ".entry-content",
        ".story-body",
        ".story-content",
        ".news-article",
        ".content-body",
        ".body-content",
        ".page-content",
        ".td-post-content",
        ".single-content",
    ];

    let mut best: Option<ElementRef> = None;
    let mut best_word_count = 0usize;

    for selector_str in &candidates {
        if let Ok(sel) = Selector::parse(selector_str) {
            for el in doc.select(&sel) {
                // Skip elements that look like noise even if they match
                if is_noise_element(&el) { continue; }
                // Pick the candidate with the most words (most content)
                let text = extract_element_text(&el, SKIP, BLOCK);
                let wc   = text.split_whitespace().count();
                if wc > best_word_count {
                    best_word_count = wc;
                    best = Some(el);
                }
            }
        }
        // Stop as soon as we have a candidate with meaningful content
        if best_word_count > 100 { break; }
    }

    let raw = if let Some(el) = best {
        // Found a main content element — use only it
        extract_element_text(&el, SKIP, BLOCK)
    } else {
        // No semantic container found — fall back to full-page walk,
        // but still skip noise elements
        let mut out = String::with_capacity(html.len() / 4);
        walk_node(doc.root_element(), SKIP, BLOCK, &mut out);
        out
    };

    clean_and_normalize(&raw)
}

/// Returns true if an element looks like navigation, ads, or other noise.
fn is_noise_element(el: &ElementRef) -> bool {
    let noise_patterns = [
        "nav", "menu", "sidebar", "widget", "banner", "advertisement",
        "ad-", "-ad-", "ads-", "cookie", "popup", "modal", "overlay",
        "newsletter", "subscribe", "social", "share", "related",
        "recommended", "trending", "sponsored", "promo", "comment",
        "disqus", "footer", "header", "breadcrumb", "pagination",
        "tag-cloud", "search", "skip-link",
    ];

    let val = el.value();

    let class = val.attr("class").unwrap_or("").to_lowercase();
    let id    = val.attr("id").unwrap_or("").to_lowercase();
    let role  = val.attr("role").unwrap_or("").to_lowercase();

    // Skip known noise roles
    if matches!(role.as_str(), "navigation" | "banner" | "complementary" | "search") {
        return true;
    }

    // Check class and id against noise patterns
    for pattern in &noise_patterns {
        if class.contains(pattern) || id.contains(pattern) {
            return true;
        }
    }

    false
}

/// Extract text from a specific element, respecting skip/block lists.
fn extract_element_text(el: &ElementRef, skip: &[&str], block: &[&str]) -> String {
    let mut out = String::new();
    walk_node(*el, skip, block, &mut out);
    out
}

/// Extract meaningful links from a raw HTML string.
///
/// Priority order in the returned list:
///   1. **Heading links** — in-page `#anchor` links that target headings (h1–h6
///      with an `id`). These let the user jump directly to sections of the page.
///   2. **Content links** — external/internal links found inside the main content
///      area only (same content-container heuristic as `extract_text_from_html`).
///   3. **External links** — any other meaningful links, deduplicated.
///
/// Nav, footer, sidebar, and boilerplate links are excluded.
#[wasm_bindgen]
pub fn extract_links_from_html(html: &str, base_url: &str) -> String {
    let doc  = Html::parse_document(html);
    let base = base_url.trim_end_matches('/');

    let mut links: Vec<SourceLink> = Vec::new();
    let mut seen_urls = std::collections::HashSet::new();

    // ── 1. Heading anchor links ───────────────────────────────────────────
    // Find every h1–h6 that has an `id` attribute and create an in-page link.
    let heading_sel = sel!("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]");
    for el in doc.select(&heading_sel) {
        if is_noise_element(&el) { continue; }

        let id   = match el.value().attr("id") {
            Some(i) if !i.is_empty() => i,
            _ => continue,
        };
        let text = el.text().collect::<String>().trim().to_string();
        if text.len() < 2 { continue; }

        let url = format!("{}#{}", base_url.trim_end_matches('/'), id);
        if seen_urls.contains(&url) { continue; }
        seen_urls.insert(url.clone());

        links.push(SourceLink {
            text,
            url,
            domain: String::new(), // in-page — no domain
            link_type: "heading".into(),
        });
    }

    // ── 2. Content-area links ─────────────────────────────────────────────
    // Find the main content container (same logic as extract_text_from_html)
    // and collect links only from inside it.
    let content_candidates = [
        "article", "main", "[role=main]", "[role=article]",
        "#main-content", "#main", "#content", "#article",
        ".article-body", ".article__body", ".article-content",
        ".post-content", ".post-body", ".entry-content",
        ".story-body", ".story-content", ".content-body",
    ];

    let mut content_root: Option<ElementRef> = None;
    let mut best_wc = 0usize;

    for selector_str in &content_candidates {
        if let Ok(sel) = Selector::parse(selector_str) {
            for el in doc.select(&sel) {
                if is_noise_element(&el) { continue; }
                let wc = el.text().collect::<String>().split_whitespace().count();
                if wc > best_wc {
                    best_wc = wc;
                    content_root = Some(el);
                }
            }
        }
        if best_wc > 100 { break; }
    }

    // Collect <a href> elements from the content area (or whole doc as fallback)
    let anchor_sel = sel!("a[href]");
    let search_root = content_root.unwrap_or_else(|| doc.root_element());

    for el in search_root.select(&anchor_sel) {
        // Skip links inside noise elements
        if el.ancestors().any(|a| {
            ElementRef::wrap(a).map(|e| is_noise_element(&e)).unwrap_or(false)
        }) { continue; }

        let href = match el.value().attr("href") {
            Some(h) => h.trim().to_string(),
            None    => continue,
        };

        // Skip javascript: and empty
        if href.starts_with("javascript:") || href.is_empty() { continue; }

        // In-page anchor pointing to a heading → already captured above, skip
        if href.starts_with('#') {
            let target_id = &href[1..];
            // Only add if it doesn't duplicate a heading link already found
            let full_url = format!("{}#{}", base.trim_end_matches('/'), target_id);
            if seen_urls.contains(&full_url) { continue; }

            // Check if the target element is actually a heading
            if let Ok(target_sel) = Selector::parse(&format!("#{}", target_id)) {
                let is_heading = doc.select(&target_sel).any(|el| {
                    matches!(el.value().name(), "h1"|"h2"|"h3"|"h4"|"h5"|"h6")
                });
                if is_heading {
                    let text = el.text().collect::<String>().trim().to_string();
                    if text.len() < 2 { continue; }
                    seen_urls.insert(full_url.clone());
                    links.push(SourceLink {
                        text,
                        url: full_url,
                        domain: String::new(),
                        link_type: "heading".into(),
                    });
                    continue;
                }
            }
            continue; // skip non-heading anchors
        }

        // Resolve to absolute URL
        let url = if href.starts_with("http://") || href.starts_with("https://") {
            href.clone()
        } else if href.starts_with("//") {
            format!("https:{}", href)
        } else if href.starts_with('/') {
            format!("{}{}", base, href)
        } else {
            format!("{}/{}", base, href)
        };

        if seen_urls.contains(&url) { continue; }

        let text = el.text().collect::<String>().trim().to_string();
        if text.len() < 3 { continue; }

        // Determine if external or same-site
        let link_domain   = hostname_from_url(&url);
        let source_domain = hostname_from_url(base_url);
        let link_type = if link_domain != source_domain && !link_domain.is_empty() {
            "external"
        } else {
            "content"
        };

        seen_urls.insert(url.clone());
        links.push(SourceLink {
            text,
            url,
            domain: link_domain,
            link_type: link_type.into(),
        });
    }

    // Sort: heading first, then content, then external
    links.sort_by_key(|l| match l.link_type.as_str() {
        "heading"  => 0,
        "content"  => 1,
        _          => 2,
    });

    serde_json::to_string(&links).unwrap_or_else(|_| "[]".to_string())
}

// ============================================================================
// Rendering helpers (migrated from sidepanel.js)
// ============================================================================

/// Convert the subset of Markdown that OpenAI returns into safe HTML.
///
/// Replaces the JavaScript `markdownToHtml()` function.
/// Input is treated as untrusted — all embedded HTML is escaped first.
#[wasm_bindgen]
pub fn markdown_to_html(markdown: &str) -> String {
    // We work line-by-line so list detection is reliable
    let mut html   = String::with_capacity(markdown.len() * 2);
    let mut in_ul  = false;
    let mut in_ol  = false;
    let mut in_p   = false;

    for line in markdown.lines() {
        let trimmed = line.trim();

        // Headings
        if let Some(rest) = trimmed.strip_prefix("### ") {
            close_open(&mut html, &mut in_ul, &mut in_ol, &mut in_p);
            html.push_str(&format!("<h4>{}</h4>", inline_format(rest)));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            close_open(&mut html, &mut in_ul, &mut in_ol, &mut in_p);
            html.push_str(&format!("<h3>{}</h3>", inline_format(rest)));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            close_open(&mut html, &mut in_ul, &mut in_ol, &mut in_p);
            html.push_str(&format!("<h2>{}</h2>", inline_format(rest)));
            continue;
        }

        // Unordered list items  "- item" or "* item"
        if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            if in_p  { html.push_str("</p>"); in_p  = false; }
            if in_ol { html.push_str("</ol>"); in_ol = false; }
            if !in_ul { html.push_str("<ul>"); in_ul = true; }
            html.push_str(&format!("<li>{}</li>", inline_format(rest)));
            continue;
        }

        // Ordered list items  "1. item"
        if let Some(pos) = trimmed.find(". ") {
            let prefix = &trimmed[..pos];
            if prefix.chars().all(|c| c.is_ascii_digit()) {
                let rest = &trimmed[pos + 2..];
                if in_p  { html.push_str("</p>"); in_p  = false; }
                if in_ul { html.push_str("</ul>"); in_ul = false; }
                if !in_ol { html.push_str("<ol>"); in_ol = true; }
                html.push_str(&format!("<li>{}</li>", inline_format(rest)));
                continue;
            }
        }

        // Blank line → close paragraph / lists
        if trimmed.is_empty() {
            close_open(&mut html, &mut in_ul, &mut in_ol, &mut in_p);
            continue;
        }

        // Regular paragraph text
        if in_ul { html.push_str("</ul>"); in_ul = false; }
        if in_ol { html.push_str("</ol>"); in_ol = false; }
        if !in_p { html.push_str("<p>"); in_p = true; } else { html.push_str("<br>"); }
        html.push_str(&inline_format(trimmed));
    }

    // Close anything left open
    if in_ul { html.push_str("</ul>"); }
    if in_ol { html.push_str("</ol>"); }
    if in_p  { html.push_str("</p>"); }

    html
}

/// Escape a string for safe insertion between HTML tags.
/// Replaces the JavaScript `escapeHtml()` function.
#[wasm_bindgen]
pub fn escape_html(s: &str) -> String {
    escape_html_inner(s)
}

/// Escape a string for safe use inside an HTML attribute value.
/// Replaces the JavaScript `escapeAttr()` function.
#[wasm_bindgen]
pub fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
     .replace('"', "&quot;")
     .replace('<', "&lt;")
     .replace('>', "&gt;")
     .replace('\'', "&#39;")
}

/// Extract the hostname from a URL string.
/// Replaces the JavaScript `safeHostname()` / `new URL(url).hostname` pattern.
#[wasm_bindgen]
pub fn safe_hostname(url: &str) -> String {
    hostname_from_url(url)
}

/// Build a fully rendered HTML string for the entire summary panel result.
///
/// This is the highest-level rendering function — JavaScript only needs to do
/// `element.innerHTML = render_summary_html(result_json)` with no logic of its own.
#[wasm_bindgen]
pub fn render_summary_html(result_json: &str, ai_summary_md: &str, ai_error: &str) -> String {
    let result: SummaryResult = match serde_json::from_str(result_json) {
        Ok(r)  => r,
        Err(e) => return format!("<p class='error'>Failed to parse result: {}</p>", escape_html_inner(&e.to_string())),
    };

    let mut html = String::new();

    // ── AI summary section ───────────────────────────────────
    if !ai_summary_md.is_empty() {
        html.push_str(r#"<section class="section" id="section-ai">"#);
        html.push_str(r#"<h2 class="section-title">AI Summary</h2>"#);
        html.push_str(r#"<div class="summary-content">"#);
        html.push_str(&markdown_to_html(ai_summary_md));
        html.push_str("</div></section>");
    } else if !ai_error.is_empty() {
        html.push_str(r#"<section class="section" id="section-ai">"#);
        html.push_str(r#"<h2 class="section-title">AI Summary</h2>"#);
        html.push_str(r#"<div class="summary-content">"#);
        html.push_str(&format!(
            r#"<span class="error-inline">{}</span>"#,
            escape_html_inner(ai_error)
        ));
        html.push_str("</div></section>");
    }

    // ── Key sentences (Rust extractive fallback) ─────────────
    if !result.key_sentences.is_empty() {
        html.push_str(r#"<section class="section" id="section-key">"#);
        html.push_str(r#"<h2 class="section-title">Key Sentences <span class="badge">offline</span></h2>"#);
        html.push_str(r#"<ul class="key-list">"#);
        for sentence in &result.key_sentences {
            html.push_str(&format!("<li>{}</li>", escape_html_inner(sentence)));
        }
        html.push_str("</ul></section>");
    }

    // ── Source links ─────────────────────────────────────────
    if !result.source_links.is_empty() {
        let heading_links: Vec<&SourceLink> = result.source_links.iter()
            .filter(|l| l.link_type == "heading")
            .collect();
        let other_links: Vec<&SourceLink> = result.source_links.iter()
            .filter(|l| l.link_type != "heading")
            .take(20)
            .collect();

        // Heading anchors — jump-to-section links
        if !heading_links.is_empty() {
            html.push_str(r#"<section class="section" id="section-headings">"#);
            html.push_str(r#"<h2 class="section-title">§ Page Sections</h2>"#);
            html.push_str(r#"<ul class="links-list heading-links">"#);
            for link in &heading_links {
                html.push_str(&format!(
                    r#"<li><a href="{href}" target="_blank" rel="noopener noreferrer"><span class="link-anchor">§</span> {text}</a></li>"#,
                    href = escape_attr(&link.url),
                    text = escape_html_inner(&link.text),
                ));
            }
            html.push_str("</ul></section>");
        }

        // Other content / external links
        if !other_links.is_empty() {
            html.push_str(r#"<section class="section" id="section-links">"#);
            html.push_str(r#"<h2 class="section-title">Page Links</h2>"#);
            html.push_str(r#"<ul class="links-list">"#);
            for link in &other_links {
                let type_badge = if link.link_type == "external" {
                    r#"<span class="link-badge">↗</span>"#
                } else {
                    ""
                };
                html.push_str(&format!(
                    r#"<li><a href="{href}" target="_blank" rel="noopener noreferrer">{badge}{text}</a><span class="link-domain">{domain}</span></li>"#,
                    href   = escape_attr(&link.url),
                    badge  = type_badge,
                    text   = escape_html_inner(&link.text),
                    domain = escape_html_inner(&link.domain),
                ));
            }
            html.push_str("</ul></section>");
        }
    }

    html
}

/// Render the meta-bar chips as an HTML fragment.
/// Returns `<span>` elements the JS can drop straight into the meta bar.
#[wasm_bindgen]
pub fn render_meta_html(word_count: usize, reading_time_minutes: f32, page_url: &str) -> String {
    let rt = if reading_time_minutes < 1.0 {
        "< 1".to_string()
    } else {
        format!("{}", reading_time_minutes.round() as usize)
    };

    // Format word count with thousands separator
    let wc = format_number(word_count);

    format!(
        r#"<span class="meta-chip" title="Word count">📝 {wc} words</span>
<span class="meta-chip" title="Reading time">⏱ {rt} min read</span>
<a class="meta-chip meta-link" href="{url}" target="_blank" rel="noopener noreferrer" title="Open original page">🔗 Source</a>"#,
        wc  = wc,
        rt  = rt,
        url = escape_attr(page_url),
    )
}

// ============================================================================
// API key validation (migrated from options.js)
// ============================================================================

/// Validate an OpenAI API key string.
///
/// Returns a JSON `{ valid: bool, error: string }`.
/// Replaces the inline validation logic in `options.js`.
#[wasm_bindgen]
pub fn validate_api_key(key: &str) -> String {
    let key = key.trim();

    let result = if key.is_empty() {
        KeyValidation { valid: false, error: "Please enter an API key.".into() }
    } else if !key.starts_with("sk-") {
        KeyValidation {
            valid: false,
            error: "Key should start with 'sk-'. Double-check your key.".into(),
        }
    } else if key.len() < 20 {
        KeyValidation { valid: false, error: "Key looks too short. Double-check your key.".into() }
    } else {
        KeyValidation { valid: true, error: String::new() }
    };

    serde_json::to_string(&result).unwrap_or_else(|_| r#"{"valid":false,"error":"internal error"}"#.into())
}

// ============================================================================
// Existing pipeline exports (unchanged API, internals improved)
// ============================================================================

#[wasm_bindgen]
pub fn clean_text(raw: &str) -> String {
    clean_and_normalize(raw)
}

#[wasm_bindgen]
pub fn extract_page(raw_text: &str) -> JsValue {
    let text = clean_and_normalize(raw_text);
    let paragraphs: Vec<String> = text
        .split('\n')
        .map(|p| p.trim().to_string())
        .filter(|p| p.len() > 30)
        .collect();
    let word_count           = count_words(&text);
    let reading_time_minutes = word_count as f32 / 238.0;
    let page = ExtractedPage { text, word_count, reading_time_minutes, paragraphs };
    serde_wasm_bindgen::to_value(&page).unwrap_or(JsValue::NULL)
}

/// Build the full SummaryResult.  Now also accepts raw HTML so it can parse
/// links itself; `links_json` is kept for callers that pre-extracted links.
#[wasm_bindgen]
pub fn build_summary_result(raw_text: &str, links_json: &str, max_prompt_chars: usize) -> JsValue {
    let cleaned              = clean_and_normalize(raw_text);
    let word_count           = count_words(&cleaned);
    let reading_time_minutes = word_count as f32 / 238.0;
    let key_sentences        = extract_key_sentences(&cleaned, 5);
    let source_links: Vec<SourceLink> = serde_json::from_str(links_json).unwrap_or_default();

    let prompt_text = truncate_for_prompt(&cleaned, max_prompt_chars);

    let result = SummaryResult {
        cleaned_text: cleaned,
        key_sentences,
        word_count,
        reading_time_minutes,
        source_links,
        prompt_text,
    };
    serde_wasm_bindgen::to_value(&result).unwrap_or(JsValue::NULL)
}

/// Build a summary result directly from raw HTML — no JS pre-processing needed.
/// JS just calls `document.documentElement.outerHTML` and passes it here.
#[wasm_bindgen]
pub fn build_summary_result_from_html(html: &str, base_url: &str, max_prompt_chars: usize) -> String {
    let raw_text        = extract_text_from_html(html);
    let links_json_str  = extract_links_from_html(html, base_url);
    let cleaned         = clean_and_normalize(&raw_text);
    let word_count      = count_words(&cleaned);
    let reading_time_minutes = word_count as f32 / 238.0;
    let key_sentences   = extract_key_sentences(&cleaned, 5);
    let source_links: Vec<SourceLink> = serde_json::from_str(&links_json_str).unwrap_or_default();

    let prompt_text = truncate_for_prompt(&cleaned, max_prompt_chars);

    let result = SummaryResult {
        cleaned_text: cleaned,
        key_sentences,
        word_count,
        reading_time_minutes,
        source_links,
        prompt_text,
    };
    serde_json::to_string(&result).unwrap_or_else(|_| "{}".to_string())
}

/// Truncate `text` to at most `max_chars` bytes, ending on a full sentence
/// when possible. Never splits a multi-byte UTF-8 character (slicing a
/// `&str` mid-character would panic and crash the WASM engine).
fn truncate_for_prompt(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars {
        return text.to_string();
    }
    let mut end = max_chars;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let truncated = &text[..end];
    match truncated.rfind(". ") {
        Some(i) => truncated[..=i].to_string(),
        None    => truncated.to_string(),
    }
}

#[wasm_bindgen]
pub fn build_llm_prompt(page_text: &str, page_url: &str, page_title: &str) -> String {
    let system = "You explain contracts, agreements, terms of service, policies, and other \
        fine print to the person who has to follow them. Write in plain language for a \
        non-lawyer. Focus on what the reader must do, what it costs, what they gain, and \
        what happens if they don't comply.\n\n\
        Use exactly these Markdown sections, in this order. Use ## headings and - bullets. \
        Do not use tables.\n\n\
        ## In Short\n\
        1-2 sentences: what this document is, who the parties are, and the main result for the reader.\n\n\
        ## What You Must Do\n\
        Every action, obligation, or requirement. Start each bullet with the party it applies \
        to in bold (for example **Consultant:**), then the action. Include deadlines, notice \
        periods, approvals, and conditions.\n\n\
        ## Costs and Money\n\
        Every fee, price, payment, payment schedule, spending cap, reimbursement rule, deposit, \
        interest, late fee, penalty, and refund rule. Say who pays whom, how much, and when.\n\n\
        ## Benefits for You\n\
        Rights, protections, guarantees, refunds, discounts, and other advantages worth knowing.\n\n\
        ## Risks If You Don't Comply\n\
        What happens if an obligation is missed or a rule is broken: unpaid or withheld money, \
        penalties, extra costs, termination, loss of rights, liability, or legal action. \
        List consequences that cost money first.\n\n\
        ## Watch Out For\n\
        Unusual, one-sided, or easy-to-miss terms, such as automatic renewals, cancellation \
        limits, liability waivers, indemnities, insurance requirements, arbitration clauses, \
        and amounts or dates left blank.\n\n\
        Rules:\n\
        - Use only information in the document. Never guess or add outside facts.\n\
        - Give exact amounts, percentages, and dates as written, in bold.\n\
        - Add the section or clause number in parentheses when the document has one, for example (Section 2.B).\n\
        - Write blank fill-in fields as [blank], not underscores.\n\
        - If a section has nothing to report, write: - None found in this document.\n\
        - If the document is not an agreement, keep the same sections and fill in what applies.\n\
        - If the text appears to be cut off, say so in In Short.";

    let user = format!(
        "Explain this document for the person who must follow it.\n\nTitle: {}\nURL: {}\n\nContent:\n{}",
        page_title, page_url, page_text
    );
    serde_json::json!({ "system": system, "user": user }).to_string()
}

#[wasm_bindgen]
pub fn chunk_text(text: &str, max_chars: usize) -> String {
    let chunks = chunk_by_sentences(text, max_chars);
    serde_json::to_string(&chunks).unwrap_or_else(|_| "[]".to_string())
}

#[wasm_bindgen]
pub fn reading_time(text: &str) -> f32 {
    count_words(text) as f32 / 238.0
}

#[wasm_bindgen]
pub fn word_count(text: &str) -> usize {
    count_words(text)
}

// ============================================================================
// Private helpers
// ============================================================================

/// Recursively walk an HTML element tree, collecting visible text.
fn walk_node<'a>(el: ElementRef<'a>, skip: &[&str], block: &[&str], out: &mut String) {
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                out.push_str(&t.text);
            }
            Node::Element(e) => {
                let tag = e.name().to_lowercase();
                if skip.contains(&tag.as_str()) {
                    continue;
                }
                // Skip elements with aria/role that mark navigation
                let role = e.attr("role").unwrap_or("");
                if matches!(role, "banner" | "navigation" | "complementary" | "search") {
                    continue;
                }
                // Skip noise elements by class/id
                if let Some(child_el) = ElementRef::wrap(child) {
                    if is_noise_element(&child_el) { continue; }
                    let is_block = block.contains(&tag.as_str());
                    if is_block { out.push('\n'); }
                    walk_node(child_el, skip, block, out);
                    if is_block { out.push('\n'); }
                }
            }
            _ => {}
        }
    }
}

fn clean_and_normalize(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    let mut last_was_space   = false;
    let mut last_was_newline = false;
    let mut newline_count    = 0usize;

    for ch in raw.chars() {
        match ch {
            '\u{00A0}' | '\u{200B}' | '\u{FEFF}' | '\u{200C}' | '\u{200D}' => {
                if !last_was_space {
                    result.push(' ');
                    last_was_space = true; last_was_newline = false; newline_count = 0;
                }
            }
            '\r' => {}
            '\n' => {
                newline_count += 1;
                if newline_count <= 2 { result.push('\n'); }
                last_was_space = false; last_was_newline = true;
            }
            '\t' => {
                if !last_was_space {
                    result.push(' ');
                    last_was_space = true; last_was_newline = false; newline_count = 0;
                }
            }
            ' ' => {
                if !last_was_space && !last_was_newline {
                    result.push(' ');
                    last_was_space = true; newline_count = 0;
                }
            }
            c => {
                result.push(c);
                last_was_space = false; last_was_newline = false; newline_count = 0;
            }
        }
    }
    result.trim().to_string()
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn extract_key_sentences(text: &str, n: usize) -> Vec<String> {
    let sentences: Vec<&str> = text
        .split(|c| c == '.' || c == '!' || c == '?')
        .map(|s| s.trim())
        .filter(|s| s.split_whitespace().count() >= 6)
        .collect();

    if sentences.is_empty() { return vec![]; }

    let stop_words = stop_words_set();
    let mut freq: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for word in text.split_whitespace() {
        let w = word.to_lowercase().trim_matches(|c: char| !c.is_alphabetic()).to_string();
        if w.len() > 2 && !stop_words.contains(w.as_str()) {
            *freq.entry(w).or_insert(0) += 1;
        }
    }

    let mut scored: Vec<(usize, f64)> = sentences.iter().enumerate().map(|(i, s)| {
        let wc = s.split_whitespace().count().max(1);
        let score: usize = s.split_whitespace().map(|w| {
            let w = w.to_lowercase().trim_matches(|c: char| !c.is_alphabetic()).to_string();
            freq.get(&w).copied().unwrap_or(0)
        }).sum();
        (i, score as f64 / wc as f64)
    }).collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let mut top_n: Vec<usize> = scored.iter().take(n).map(|(i, _)| *i).collect();
    top_n.sort_unstable();
    top_n.iter().map(|&i| format!("{}.", sentences[i])).collect()
}

fn chunk_by_sentences(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();

    for sentence in text.split(". ") {
        let candidate = if current.is_empty() {
            sentence.to_string()
        } else {
            format!("{}. {}", current, sentence)
        };

        if candidate.len() > max_chars && !current.is_empty() {
            chunks.push(current.trim().to_string());
            current = sentence.to_string();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() { chunks.push(current.trim().to_string()); }
    chunks
}

/// Extract hostname from a URL string without regex.
fn hostname_from_url(url: &str) -> String {
    // Find "://" then take up to the next "/" or end
    if let Some(after_scheme) = url.find("://").map(|i| &url[i + 3..]) {
        let host_part = after_scheme.split('/').next().unwrap_or("");
        // Strip port and userinfo
        let host = host_part.split('@').last().unwrap_or(host_part);
        let host = host.split(':').next().unwrap_or(host);
        host.to_string()
    } else {
        String::new()
    }
}

/// Format a number with thousands separators (e.g. 12345 → "12,345").
fn format_number(n: usize) -> String {
    let s = n.to_string();
    let mut result = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 { result.push(','); }
        result.push(ch);
    }
    result.chars().rev().collect()
}

fn escape_html_inner(s: &str) -> String {
    s.replace('&', "&amp;")
     .replace('<', "&lt;")
     .replace('>', "&gt;")
     .replace('"', "&quot;")
}

/// Apply inline Markdown formatting to a single line (bold, italic, code).
fn inline_format(s: &str) -> String {
    let s = escape_html_inner(s);
    // Bold: **text** or __text__
    let s = replace_delimited(&s, "**", "<strong>", "</strong>");
    let s = replace_delimited(&s, "__", "<strong>", "</strong>");
    // Italic: *text* or _text_
    let s = replace_delimited(&s, "*", "<em>", "</em>");
    let s = replace_delimited(&s, "_", "<em>", "</em>");
    // Inline code: `code`
    replace_delimited(&s, "`", "<code>", "</code>")
}

/// Replace matched pairs of `delim` with open/close HTML tags.
fn replace_delimited(s: &str, delim: &str, open: &str, close: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut rest = s;
    let mut open_next = true;
    while let Some(pos) = rest.find(delim) {
        result.push_str(&rest[..pos]);
        result.push_str(if open_next { open } else { close });
        rest = &rest[pos + delim.len()..];
        open_next = !open_next;
    }
    result.push_str(rest);
    result
}

fn close_open(html: &mut String, in_ul: &mut bool, in_ol: &mut bool, in_p: &mut bool) {
    if *in_ul { html.push_str("</ul>"); *in_ul = false; }
    if *in_ol { html.push_str("</ol>"); *in_ol = false; }
    if *in_p  { html.push_str("</p>");  *in_p  = false; }
}

fn stop_words_set() -> std::collections::HashSet<&'static str> {
    [
        "the","a","an","and","or","but","in","on","at","to","for","of","with","by",
        "from","as","is","was","are","were","be","been","being","have","has","had",
        "do","does","did","will","would","could","should","may","might","shall","can",
        "it","its","this","that","these","those","he","she","they","we","you","i",
        "me","him","her","us","them","my","your","his","their","our","what","which",
        "who","when","where","how","if","not","no","so","up","out","about","into",
        "than","then","also","more","just","over","after","before","such","each",
    ].iter().copied().collect()
}

// ============================================================================
// Tests
// ============================================================================
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_text_normalises_whitespace() {
        let cleaned = clean_and_normalize("Hello   world\n\n\n\nFoo");
        assert!(!cleaned.contains("   "));
        assert!(cleaned.contains("Hello world"));
    }

    #[test]
    fn test_word_count() {
        assert_eq!(count_words("one two three"), 3);
        assert_eq!(count_words("  spaces  everywhere  "), 2);
    }

    #[test]
    fn test_reading_time() {
        let text = "word ".repeat(238);
        let rt   = text.split_whitespace().count() as f32 / 238.0;
        assert!((rt - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_chunk_by_sentences() {
        let chunks = chunk_by_sentences(
            "First sentence. Second sentence. Third sentence.", 30
        );
        assert!(!chunks.is_empty());
        for chunk in &chunks { assert!(chunk.len() <= 40); }
    }

    #[test]
    fn test_extract_key_sentences() {
        let text = "The quick brown fox jumps over the lazy dog. \
            Rust is a systems programming language focused on safety. \
            WebAssembly enables high performance in browsers. \
            This sentence talks about fox and dog again. \
            Programming with Rust and WebAssembly is powerful.";
        assert!(extract_key_sentences(text, 3).len() <= 3);
    }

    #[test]
    fn test_hostname_from_url() {
        assert_eq!(hostname_from_url("https://www.example.com/path?q=1"), "www.example.com");
        assert_eq!(hostname_from_url("https://example.com:8080/"),        "example.com");
        assert_eq!(hostname_from_url("not-a-url"),                        "");
    }

    #[test]
    fn test_escape_html() {
        // Single quotes are safe in HTML text content — no escaping needed there.
        assert_eq!(escape_html_inner("<script>alert('xss')</script>"),
                   "&lt;script&gt;alert('xss')&lt;/script&gt;");
        // But escape_attr should escape single quotes for attribute safety.
        let attr_result = escape_attr("say 'hello' & <bye>");
        assert!(attr_result.contains("&#39;"));
        assert!(attr_result.contains("&amp;"));
        assert!(attr_result.contains("&lt;"));
    }

    #[test]
    fn test_validate_api_key() {
        let ok:  KeyValidation = serde_json::from_str(&validate_api_key("sk-abcdefghijklmnopqrstuvwx")).unwrap();
        let bad: KeyValidation = serde_json::from_str(&validate_api_key("not-a-key")).unwrap();
        assert!(ok.valid);
        assert!(!bad.valid);
        assert!(!bad.error.is_empty());
    }

    #[test]
    fn test_markdown_to_html_basic() {
        let md  = "**Bold** and *italic*\n\n- item one\n- item two";
        let out = markdown_to_html(md);
        assert!(out.contains("<strong>Bold</strong>"));
        assert!(out.contains("<em>italic</em>"));
        assert!(out.contains("<ul>"));
        assert!(out.contains("<li>item one</li>"));
    }

    #[test]
    fn test_extract_text_from_html() {
        let html = r#"<html><body>
            <nav>Skip me</nav>
            <article><p>Hello world.</p><p>Rust is great.</p></article>
            <script>evil()</script>
            <div class="advertisement">Skip ad</div>
            <div class="sidebar">Skip sidebar</div>
        </body></html>"#;
        let text = extract_text_from_html(html);
        assert!(text.contains("Hello world"));
        assert!(text.contains("Rust is great"));
        assert!(!text.contains("evil()"));
        assert!(!text.contains("Skip me"));
        assert!(!text.contains("Skip ad"));
    }

    #[test]
    fn test_extract_links_from_html() {
        let html = concat!(
            "<html><body>",
            r#"<h2 id="section-one">Section One</h2>"#,
            r#"<a href="/about">About</a>"#,
            r#"<a href="https://external.com/page">External</a>"#,
            r##"<a href="#">Anchor only</a>"##,
            "</body></html>"
        );
        let json  = extract_links_from_html(html, "https://mysite.com");
        let links: Vec<SourceLink> = serde_json::from_str(&json).unwrap();

        // Should find the heading anchor first
        assert!(links.iter().any(|l| l.link_type == "heading" && l.text == "Section One"));
        // Should find the content link
        assert!(links.iter().any(|l| l.text == "About"));
        // Should find the external link
        assert!(links.iter().any(|l| l.url.contains("external.com")));
        // Should NOT include bare # anchors
        assert!(!links.iter().any(|l| l.text == "Anchor only"));
        // Heading links should come before others
        let heading_pos = links.iter().position(|l| l.link_type == "heading").unwrap();
        let content_pos = links.iter().position(|l| l.link_type == "content"
                                                    || l.link_type == "external").unwrap_or(999);
        assert!(heading_pos < content_pos);
    }

    #[test]
    fn test_format_number() {
        assert_eq!(format_number(1234567), "1,234,567");
        assert_eq!(format_number(999),     "999");
        assert_eq!(format_number(0),       "0");
    }

    #[test]
    fn test_render_meta_html() {
        let out = render_meta_html(1500, 6.3, "https://example.com");
        assert!(out.contains("1,500 words"));
        assert!(out.contains("6 min read"));
        assert!(out.contains("example.com"));
    }
    #[test]
    fn test_truncate_for_prompt_multibyte() {
        // "é" is 2 bytes; a limit of 2 lands inside it and must not panic
        let out = truncate_for_prompt("aé rest of text", 2);
        assert_eq!(out, "a");
        // Ends on a sentence when one fits
        let out = truncate_for_prompt("One. Two three four.", 10);
        assert_eq!(out, "One.");
        // Short text is returned unchanged
        assert_eq!(truncate_for_prompt("Short.", 100), "Short.");
    }
    #[test]
    fn test_build_llm_prompt_sections() {
        let json = build_llm_prompt("Body text", "https://example.com", "Title");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let system = v["system"].as_str().unwrap();
        for heading in ["## In Short", "## What You Must Do", "## Costs and Money",
                        "## Benefits for You", "## Risks If You Don't Comply", "## Watch Out For"] {
            assert!(system.contains(heading), "missing {heading}");
        }
        assert!(v["user"].as_str().unwrap().contains("Body text"));
    }
}
