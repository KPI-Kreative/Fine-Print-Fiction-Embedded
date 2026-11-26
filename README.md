# 📖 Fine Print Fiction

A cross-browser extension that reads any webpage, summarizes it with AI, links back to its sources, and shows everything in a split-screen view — right inside your browser.

Built with **Rust + WebAssembly** for all processing logic and **OpenAI** for AI-powered summaries. JavaScript is used only as thin browser-API glue — every bit of logic lives in Rust.

---

## Features

| Feature | Details |
|---|---|
| **AI Summary** | Structured TL;DR, key bullet points, and important details |
| **Source Links** | Every link on the page collected and displayed for easy reference |
| **Split-Screen** | Summary panel slides in alongside the original page |
| **Rust/WASM Engine** | HTML parsing, text extraction, link extraction, cleaning, chunking, Markdown rendering, HTML escaping, and LLM prompt building — all in Rust |
| **Offline Fallback** | Key sentences extracted by the WASM engine even without an API key |
| **Word Count & Read Time** | Instant stats for every page |
| **Model Choice** | Switch between `gpt-4o-mini`, `gpt-4o`, or `gpt-3.5-turbo` in settings |
| **Romance Retelling** | Retells the summary as a chaptered romance in the style of Jane Austen, Charlotte Brontë, Elizabeth Gaskell, or a blend, with a plain "The real point" box per chapter and author cards linking to Wikipedia, Project Gutenberg, and Open Library |

---

## Architecture

```
Fine-Print-Fiction-Embedded/
├── manifest.json               # Chrome/Edge Manifest V3
├── README.md
│
├── wasm-engine/                # Rust source — all logic lives here
│   ├── Cargo.toml
│   └── src/
│       └── lib.rs              # HTML parsing, text extraction, link extraction,
│                               # text cleaning, chunking, extractive summarization,
│                               # Markdown→HTML rendering, HTML escaping,
│                               # LLM prompt building, API key validation,
│                               # full panel HTML rendering
│
└── src/
    ├── background.js           # Browser API glue only: routes messages, calls OpenAI
    ├── content.js              # Browser API glue only: reads DOM outerHTML,
    │                           #   manages the split-screen overlay element
    ├── icons/                  # SVG icons (16 / 48 / 128 px)
    ├── popup/
    │   ├── popup.html/css/js   # Toolbar popup — Summarize & Split-screen buttons
    ├── sidepanel/
    │   ├── sidepanel.html/css  # Side panel UI shell
    │   └── sidepanel.js        # Browser API glue only: wires events, writes innerHTML
    ├── options/
    │   ├── options.html/css    # Settings page UI
    │   └── options.js          # Browser API glue only: storage reads/writes
    └── wasm/                   # Compiled WASM output (generated — do not edit)
        ├── fine_print_engine.js
        └── fine_print_engine_bg.wasm
```

### What lives in Rust vs JavaScript

| Responsibility | Where |
|---|---|
| HTML parsing & text extraction | Rust (`extract_text_from_html`) |
| Anchor link extraction | Rust (`extract_links_from_html`) |
| Text cleaning & normalisation | Rust (`clean_and_normalize`) |
| Word count / reading time | Rust (`word_count`, `reading_time`) |
| Extractive summarization | Rust (`extract_key_sentences`) |
| Text chunking | Rust (`chunk_by_sentences`) |
| LLM prompt construction | Rust (`build_llm_prompt`) |
| Markdown → HTML rendering | Rust (`markdown_to_html`) |
| HTML escaping | Rust (`escape_html`, `escape_attr`) |
| Hostname extraction | Rust (`safe_hostname`) |
| Full panel HTML output | Rust (`render_summary_html`) |
| Meta bar HTML output | Rust (`render_meta_html`) |
| API key validation | Rust (`validate_api_key`) |
| Romance retelling prompt | Rust (`story::build_story_prompt`) |
| Story JSON parsing & HTML (chapters, author cards) | Rust (`story::render_story_html`) |
| Browser API calls (tabs, storage, messaging) | JS (required by browser) |
| DOM reads (`outerHTML`, `title`, `href`) | JS (required by browser) |
| DOM writes (`innerHTML`, overlay element) | JS (required by browser) |
| OpenAI fetch (service worker) | JS (required by browser) |

### Data flow

```
User clicks "Summarize"
        │
        ▼
sidepanel.js  ──EXTRACT_CONTENT──▶  content.js
                                        │
                                        └── document.documentElement.outerHTML
        │
        ▼ raw HTML string
  WASM engine (Rust)
  · extract_text_from_html()     ← parse HTML, skip nav/script/style
  · extract_links_from_html()    ← collect anchor links, resolve relative URLs
  · clean_and_normalize()        ← strip unicode noise, normalise whitespace
  · extract_key_sentences()      ← offline extractive summary
  · build_llm_prompt()           ← system + user prompt JSON
        │
        ▼ prompt JSON
background.js  ──POST──▶  OpenAI API
        │
        ▼ AI summary (Markdown)
  WASM engine (Rust)
  · render_summary_html()        ← Markdown→HTML + escape + full panel markup
  · render_meta_html()           ← word count / reading time / source link chips
        │
        ▼ safe HTML strings
sidepanel.js sets innerHTML  (zero JS rendering logic)
```

---

## Prerequisites

| Tool | Purpose |
|---|---|
| [Rust](https://rustup.rs) | Compile the WASM engine |
| [wasm-pack](https://rustwasm.github.io/wasm-pack/installer/) | Package Rust → WASM |
| Chromium browser (Chrome/Edge/Brave 114+) | Side Panel API support |
| An [OpenAI API key](https://platform.openai.com/api-keys) | AI summaries (WASM fallback works without one) |

---

## Build

### 1. Install Rust (if not already installed)

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add wasm32-unknown-unknown
```

### 2. Install wasm-pack

```bash
cargo install wasm-pack
```

### 3. Compile the Rust/WASM engine

```bash
cd wasm-engine
wasm-pack build --target web --out-dir ../src/wasm
```

This generates `src/wasm/fine_print_engine.js` and `src/wasm/fine_print_engine_bg.wasm`.

### 4. Run Rust unit tests (optional but recommended)

```bash
cd wasm-engine
cargo test
```

Expected output:
```
running 13 tests
test tests::test_chunk_by_sentences              ... ok
test tests::test_clean_text_normalises_whitespace ... ok
test tests::test_escape_html                     ... ok
test tests::test_extract_key_sentences           ... ok
test tests::test_extract_links_from_html         ... ok
test tests::test_extract_text_from_html          ... ok
test tests::test_format_number                   ... ok
test tests::test_hostname_from_url               ... ok
test tests::test_markdown_to_html_basic          ... ok
test tests::test_reading_time                    ... ok
test tests::test_render_meta_html                ... ok
test tests::test_validate_api_key                ... ok
test tests::test_word_count                      ... ok
test result: ok. 13 passed; 0 failed
```

---

## Browser Compatibility

| Feature | Chrome / Edge / Brave | Firefox | Safari |
|---|---|---|---|
| AI Summary | ✅ | ✅ | ✅ |
| Side Panel (native) | ✅ `chrome.sidePanel` | ✅ `sidebarAction` | ⚠️ overlay fallback |
| Split-screen overlay | ✅ | ✅ | ✅ |
| WASM engine | ✅ | ✅ | ✅ |
| Settings page | ✅ | ✅ | ✅ |

The extension uses a runtime strategy selector (`src/browser.js`) to pick the right panel API automatically — no separate builds needed.

- **Chrome / Edge / Brave**: Uses the native Side Panel (`chrome.sidePanel`)
- **Firefox**: Uses the browser Sidebar (`sidebarAction`) — panel opens in Firefox's built-in sidebar
- **Safari**: No sidebar API available; the summary panel is injected as a split-screen overlay directly into the page

## Install the Extension

### Chrome / Edge / Brave

1. Open your browser and go to `chrome://extensions` (or `edge://extensions`)
2. Enable **Developer mode** (toggle in the top-right corner)
3. Click **Load unpacked**
4. Select the **root folder** of this project (`Fine-Print-Fiction-Embedded/`)
5. The 📖 icon appears in your toolbar

### Firefox

1. Navigate to `about:debugging#/runtime/this-firefox`
2. Click **Load Temporary Add-on**
3. Select `manifest.json` from the project root
4. The 📖 icon appears in the toolbar
5. Click it — the summary panel opens in Firefox's native sidebar

To install permanently (not just temporary), the extension needs to be signed by Mozilla. For development, the temporary add-on approach above is the fastest option.

### Safari

Safari requires extensions to be packaged as a native macOS app using Xcode:

1. Install Xcode from the Mac App Store
2. Run: `xcrun safari-web-extension-converter /path/to/Fine-Print-Fiction-Embedded`
3. Build and run the generated Xcode project
4. Enable the extension in Safari → Settings → Extensions
5. The summary panel opens as an overlay split-screen (Safari has no sidebar API)

---

## Setup

1. Click the 📖 icon in the toolbar
2. Click **⚙ Settings** (or right-click the icon → *Options*)
3. Paste your OpenAI API key (starts with `sk-`)
4. Click **Save**
5. Optionally choose a different model and save

Your key is stored in `chrome.storage.sync` — it never leaves your browser except when calling `api.openai.com` directly.

---

## How to Use

### Summarize a page

1. Navigate to any webpage
2. Click the 📖 toolbar icon
3. Click **✨ Summarize this page**
4. The side panel opens showing:
   - **AI Summary** — TL;DR, key points, important details (requires API key)
   - **Key Sentences** — extractive offline fallback from the Rust engine
   - **Page Links** — every meaningful link on the page, clickable
   - **Word count** and **estimated reading time** in the top bar
5. Click **📋 Copy** to copy the full AI summary to the clipboard

### Retell as a romance

1. Summarize a page first (needs an API key)
2. Under **💌 Retell as a Romance**, pick a style: Jane Austen, Charlotte Brontë, Elizabeth Gaskell, or *Blend all three*
3. Click **💌 Retell**. This makes a second AI call, so it only runs when you ask
4. The story appears in 4–8 chapters, one per key point of the summary, in order. Each chapter ends with a **📌 The real point** box stating the actual term in plain language
5. **✒️ About the Style** shows each author's dates, best-known novels, how their style was borrowed, and links to Wikipedia, Project Gutenberg, and Open Library

Author facts and links are fixed in `wasm-engine/src/story.rs`, not written by the AI. The story is for entertainment; always check the summary and the original document.

### Split-screen view

1. Click the 📖 toolbar icon
2. Click **⬛ Split-screen view**
3. The page shifts right; the summary panel slides in on the left
4. Read the summary and the original page side by side
5. Click **✕** in the panel header to close the split view

---

## Configuration

All settings are at **⚙ Settings** (gear icon in the side panel, or right-click the toolbar icon → *Options*).

| Setting | Default | Description |
|---|---|---|
| API Key | *(none)* | Your `sk-…` OpenAI key |
| Model | `gpt-4o-mini` | OpenAI model for summaries |

---

## Rebuilding after Rust changes

Any time you edit `wasm-engine/src/lib.rs`, re-run:

```bash
cd wasm-engine
wasm-pack build --target web --out-dir ../src/wasm
```

Then reload the extension at `chrome://extensions` by clicking the refresh icon on the extension card.

---

## Privacy

- The page's raw HTML is processed entirely locally by the WASM engine first
- Only the cleaned, truncated text (≤ 40,000 characters) is sent to the selected AI provider
- Your API key never leaves your browser except when calling `api.openai.com`
- No analytics, no telemetry, no external servers beyond OpenAI

---

## Troubleshooting

| Problem | Fix |
|---|---|
| "Could not read this page" | The page is a `chrome://` URL, PDF, or extension page — browsers block content scripts there |
| "No API key configured" | Open Settings and add your OpenAI key |
| `OpenAI error 401` | Your API key is invalid or expired |
| `OpenAI error 429` | Rate limit hit — wait a moment and retry |
| Side panel doesn't open | Make sure you're on Chrome/Edge 114+. Reload the extension |
| WASM not loading | Rebuild: `cd wasm-engine && wasm-pack build --target web --out-dir ../src/wasm`, then reload the extension |

---

## License

MIT
