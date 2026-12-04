---
inclusion: always
---

# Fine Print Fiction – project rules

Fine Print Fiction is a Chromium and Firefox browser extension (Manifest V3).
It summarizes web pages, PDFs and uploaded files with the user's own AI
provider, then retells the summary as a romance, adventure or manga story.

## Architecture

- Logic lives in the Rust engine (`wasm-engine/src`), compiled to WebAssembly.
  Parsing, prompts, Markdown rendering, HTML escaping, clause matching and
  story/manga rendering all belong there.
- JavaScript stays thin: browser APIs, messages, DOM writes and event wiring.
  - `src/sidepanel/` – side panel (`sidepanel.js`, shared helpers in `ui.js`)
  - `src/story/` – full-page story overlay, also opened as its own window on PDFs
  - `src/content.js` – reads the page and places overlays
  - `src/background.js` – AI provider calls and PDF extraction
- The side panel loads the engine with `initSync` and a manually compiled
  `WebAssembly.Module`. Keep that pattern.
- The extension's CSP is `script-src 'self' 'wasm-unsafe-eval'`. No inline
  scripts and no remote code.

## Safety

- All AI output and document text must be escaped in Rust before it is
  inserted as HTML. Never put AI text into `innerHTML` unescaped.
- Links and image paths shown to readers are hard-coded (author cards, manga
  faces, art credit). The AI never supplies URLs or file names.
- Uploaded files are read in memory only and are never stored.
- API keys are entered by the user and kept in browser storage. Never commit
  keys or put them in code or logs.

## Build and test

- Rust tests: `cargo test --lib` (run in `wasm-engine`).
- Rebuild after any Rust change:
  `wasm-pack build --target web --out-dir ../src/wasm` (run in `wasm-engine`).
  The output in `src/wasm/` is committed.
- Never commit `wasm-engine/target/`. It is build output and is in `.gitignore`.
- There is no Node.js setup, so JavaScript can't be syntax-checked locally.
  Test changes by reloading the unpacked extension.

## Conventions

- Font sizes use `calc(<size> * var(--text-scale))` so A− / A+ work everywhere.
- Every `.section` card with a `.section-title` becomes collapsible through
  `makeCollapsible()`. Buttons in titles (🔊, 📋) must stay outside the toggle.
- Manga art lives in `src/art/manga/faces/<character>-<expression>.png`. The
  allowed characters and expressions are listed in `wasm-engine/src/manga.rs`.
- Keep user-facing text short and plain. The disclaimer and the Limitations
  box in `sidepanel.html` must match what the code actually does.

## Team

- Two people push to `main` (Joann and Lei). Run `git pull` before starting
  work, and say when a change touches files the other person is working on.
