/**
 * sidepanel.js – Side panel application logic.
 *
 * This file is intentionally thin.  All logic is in the Rust/WASM engine:
 *   • HTML parsing & text extraction  → build_summary_result_from_html()
 *   • Markdown → HTML rendering       → markdown_to_html()
 *   • HTML escaping                   → escape_html() / escape_attr()
 *   • Hostname extraction             → safe_hostname()
 *   • Full panel HTML rendering       → render_summary_html()
 *   • Meta bar HTML                   → render_meta_html()
 *   • LLM prompt construction         → build_llm_prompt()
 *
 * JavaScript here only: browser API calls, DOM writes, event wiring.
 */

// Collapsible cards and read-aloud buttons, shared with the story overlay page
import {
  makeCollapsible, stopSpeaking, stopSpeakingIn,
  addSpeakButton, addStorySpeakButtons, setupTextSize,
} from "./ui.js";

// Loaded dynamically (not a static import) so a missing src/wasm build shows an
// error in the panel instead of silently disabling every button.
let initSync, build_summary_result_from_html, build_llm_prompt,
    render_summary_html, render_meta_html,
    build_story_prompt, render_story_html;

// ── DOM refs ──────────────────────────────────────────────────────────────
const btnSummarize = document.getElementById("btn-summarize");
const btnRetry     = document.getElementById("btn-retry");
const btnSettings  = document.getElementById("btn-settings");
const btnUpload    = document.getElementById("btn-upload");
const fileUpload   = document.getElementById("file-upload");

const metaChips   = document.getElementById("meta-chips");
const btnDemo     = document.getElementById("btn-demo");
const idleMsg     = document.getElementById("idle-msg");
const viewIdle    = document.getElementById("view-idle");
const viewLoading = document.getElementById("view-loading");
const viewError   = document.getElementById("view-error");
const viewResult  = document.getElementById("view-result");
const loadingMsg  = document.getElementById("loading-msg");
const errorMsg    = document.getElementById("error-msg");

const viewStory      = document.getElementById("view-story");
const storyAuthor    = document.getElementById("story-author");
const storyGenre     = document.getElementById("story-genre");
const storyHeading   = document.getElementById("story-heading");
const btnStory       = document.getElementById("btn-story");
const storyStatus    = document.getElementById("story-status");
const storyStatusMsg = document.getElementById("story-status-msg");
const storyOutput    = document.getElementById("story-output");
const storyModal     = document.getElementById("story-modal");
const storyModalTitle = document.getElementById("story-modal-title");
const btnStoryClose  = document.getElementById("btn-story-close");
const btnStoryOpen   = document.getElementById("btn-story-open");

// Output-token budget for the story: 4–8 chapters of 80–150 words plus JSON.
const STORY_MAX_TOKENS = 6144;

// Characters of document text sent to the AI. Contracts often put payment,
// termination, and penalty terms near the end, so this is high enough to
// include a typical full contract (~40,000 characters is about 10,000 tokens).
const MAX_PROMPT_CHARS = 40000;

// Below this many words, a page with an embedded PDF is treated as a wrapper
// around the PDF, and the PDF is summarized instead of the page.
const MIN_PAGE_WORDS = 150;

// ── State ─────────────────────────────────────────────────────────────────
let wasmReady      = false;
let lastSummary    = "";
let lastPageTitle  = "";
let lastSourceText = "";    // document text the summary was made from (kept in memory only)
let lastStoryHtml  = "";    // story HTML from Rust, before buttons/collapse toggles are added
let lastClauses    = [];    // per chapter: matched clause {start, end, section, text, ...} or null
let summaryRunId   = 0;     // bumps on every Summarize; stale story replies are dropped
let storyBusy      = false;
let pendingRun     = false; // true if user clicked before WASM finished loading

// ── Boot: load WASM ───────────────────────────────────────────────────────
(async () => {
  try {
    ({ initSync, build_summary_result_from_html, build_llm_prompt,
       render_summary_html, render_meta_html,
       build_story_prompt, render_story_html } =
      await import("../wasm/fine_print_engine.js"));

    // Use initSync with a manually compiled WebAssembly.Module.
    // This completely avoids the async init() path in the wasm-bindgen glue
    // which always attempts instantiateStreaming (requires application/wasm
    // MIME type that extension pages never provide).
    const wasmUrl    = chrome.runtime.getURL("src/wasm/fine_print_engine_bg.wasm");
    const response   = await fetch(wasmUrl);
    const wasmBuffer = await response.arrayBuffer();
    const wasmModule = new WebAssembly.Module(wasmBuffer);
    initSync({ module: wasmModule });
    wasmReady = true;

    // If the user already clicked Summarize while WASM was loading, run now
    if (pendingRun) {
      pendingRun = false;
      safeRun();
    } else {
      // Popup button was clicked before this panel opened
      consumeAutoSummarize();
    }
  } catch (e) {
    showError(
      `Failed to load WASM engine: ${e.message ?? e}. ` +
      "Build it with: cd wasm-engine && wasm-pack build --target web --out-dir ../src/wasm"
    );
  }
})();

// ── Events ────────────────────────────────────────────────────────────────
// Wrap so any unexpected exception shows in the panel instead of a stuck spinner
async function safeRun() {
  try {
    await runSummarize();
  } catch (e) {
    showError(`Something went wrong: ${e?.message ?? e}`);
  }
}

btnSummarize.addEventListener("click", safeRun);
btnRetry.addEventListener("click", safeRun);
btnSettings.addEventListener("click", () => chrome.runtime.openOptionsPage());
btnDemo.addEventListener("click", loadDemo);

// "Limitations" box in the disclaimer: CSS shows it on hover and focus.
// Esc hides it until the pointer or focus leaves.
const limits = document.querySelector(".limits");
limits?.addEventListener("keydown", (e) => {
  if (e.key === "Escape") limits.classList.add("dismissed");
});
limits?.addEventListener("mouseleave", () => limits.classList.remove("dismissed"));
limits?.addEventListener("focusout",   () => limits.classList.remove("dismissed"));
btnUpload.addEventListener("click", () => fileUpload.click());
fileUpload.addEventListener("change", async () => {
  const file = fileUpload.files?.[0];
  fileUpload.value = ""; // forget the selection so the same file can be chosen again
  if (!file) return;
  try {
    await runUpload(file);
  } catch (e) {
    showError(`Something went wrong: ${e?.message ?? e}`);
  }
});
btnStory.addEventListener("click", runStory);
storyGenre.addEventListener("change", applyGenre);
document.getElementById("btn-close").addEventListener("click", closePanel);

// Close the panel in whichever container it is running in.
// Must stay synchronous: Firefox only allows sidebarAction.close() directly
// inside a user click handler.
function closePanel() {
  // Split-screen overlay: this page is an iframe inside the web page,
  // so ask content.js in the parent page to remove the overlay.
  if (window.top !== window) {
    window.parent.postMessage({ type: "FPF_CLOSE_OVERLAY" }, "*");
    return;
  }
  // Firefox sidebar
  if (typeof browser !== "undefined" && browser.sidebarAction?.close) {
    browser.sidebarAction.close();
    return;
  }
  // Chrome / Edge / Brave side panel (or the panel opened as a tab)
  window.close();
}

// Popup "Summarize" button sets this flag; handle it whether the panel was
// already open (onChanged) or opened by the click (checked after WASM loads).
async function consumeAutoSummarize() {
  const { auto_summarize } = await chrome.storage.local.get("auto_summarize");
  if (!auto_summarize) return;
  await chrome.storage.local.remove("auto_summarize");
  // Ignore stale flags (e.g. left over from a failed open)
  if (Date.now() - auto_summarize < 15000) safeRun();
}

chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && changes.auto_summarize?.newValue && wasmReady) {
    consumeAutoSummarize();
  }
});

// ── Main flow ─────────────────────────────────────────────────────────────
async function runSummarize() {
  if (!wasmReady) {
    showLoading("Loading WASM engine…");
    pendingRun = true;
    return;
  }

  showLoading("Extracting page content…");

  // 1. Get active tab
  const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  if (!tab) {
    showError("Could not find the active tab. Click on the webpage first, then retry.");
    return;
  }

  const pageUrl   = tab.url ?? "";
  const pageTitle = tab.title ?? pageUrl;

  if (looksLikePdfUrl(pageUrl)) {
    await summarizePdf(pageUrl, pageTitle, { reportErrors: true });
  } else {
    // ── Normal web page path: content script extracts HTML ─────────────
    let pageData;
    try {
      pageData = await getPageContent(tab.id);
    } catch {
      // Content scripts don't run in the browser's PDF viewer, so a PDF whose
      // URL doesn't end in ".pdf" lands here. Try reading it as a PDF before
      // giving up.
      if (/^(https?|file):/i.test(pageUrl)) {
        setLoadingMsg("Checking whether this is a PDF…");
        if (await summarizePdf(pageUrl, pageTitle, { reportErrors: false })) return;
      }
      showError(
        pageUrl.startsWith("file:")
          ? "Could not read this local file. In brave://extensions, open this extension's " +
            "Details and turn on \"Allow access to file URLs\", or use 📄 Upload instead."
          : "Could not read this page. Browser internal pages (brave://, about:) " +
            "cannot be accessed. Try a regular website or PDF URL."
      );
      return;
    }

    if (!pageData?.html) {
      showError("No readable content found on this page.");
      return;
    }

    setLoadingMsg("Processing with Rust/WASM engine…");
    const resultJson = build_summary_result_from_html(pageData.html, pageData.pageUrl, MAX_PROMPT_CHARS);
    const result     = JSON.parse(resultJson);

    // A page that only wraps a PDF viewer has little text of its own. In that
    // case summarize the embedded PDF, which holds the actual document.
    const embeddedPdf = pageData.embeddedPdfs?.[0];
    if (embeddedPdf && result.word_count < MIN_PAGE_WORDS) {
      await summarizePdf(embeddedPdf, pageData.pageTitle, { reportErrors: true });
      return; // on failure summarizePdf has already shown the error
    }

    metaChips.innerHTML = render_meta_html(result.word_count, result.reading_time_minutes, pageData.pageUrl);

    await runAiAndRender(result, resultJson, pageData.pageUrl, pageData.pageTitle);
  }
}

// ── Demo ──────────────────────────────────────────────────────────────────
const DEMO_URL = "https://kreativity.ca/sample-contract-pdf/?doc=terms-of-service";

async function loadDemo() {
  try {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    if (tab) await chrome.tabs.update(tab.id, { url: DEMO_URL });
    else     await chrome.tabs.create({ url: DEMO_URL });
  } catch (e) {
    showError(`Could not open the demo: ${e?.message ?? e}`);
    return;
  }
  // Clear any previous result and tell the user what to do next
  summaryRunId++;
  lastSummary    = "";
  metaChips.innerHTML = "";
  resetStory();
  idleMsg.innerHTML = "Demo loaded: a sample Terms of Service. Click <strong>Summarize</strong> to see a summary.";
  showView("idle");
}

// ── Uploaded document ─────────────────────────────────────────────────────
// The file is read in memory only. It is never written to storage, and the
// text goes only to the AI provider the user configured.
const MAX_UPLOAD_BYTES = 20 * 1024 * 1024;

function escapeHtml(s) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

async function runUpload(file) {
  if (!wasmReady) {
    showError("The engine is still loading. Try again in a moment.");
    return;
  }
  if (file.size > MAX_UPLOAD_BYTES) {
    showError("That file is larger than 20 MB. Choose a smaller document.");
    return;
  }

  showLoading(`Reading ${file.name}…`);
  const name = file.name.toLowerCase();
  let html;

  if (name.endsWith(".pdf") || file.type === "application/pdf") {
    const pdf = await extractPdfLocally(await file.arrayBuffer());
    if (pdf.error) {
      showError(`Could not read PDF: ${pdf.error}`);
      return;
    }
    html = `<html><body><article>${escapeHtml(pdf.text).replace(/\n/g, "<br>")}</article></body></html>`;
  } else if (name.endsWith(".html") || name.endsWith(".htm") || file.type === "text/html") {
    html = await file.text();
  } else if (/\.(txt|md|markdown)$/.test(name) || file.type.startsWith("text/")) {
    html = `<html><body><article>${escapeHtml(await file.text()).replace(/\n/g, "<br>")}</article></body></html>`;
  } else {
    showError("Unsupported file type. Upload a PDF, TXT, MD, or HTML file.");
    return;
  }

  setLoadingMsg("Processing with Rust/WASM engine…");
  const resultJson = build_summary_result_from_html(html, "", MAX_PROMPT_CHARS);
  const result     = JSON.parse(resultJson);

  if (!result.word_count) {
    showError("No readable text found in that file.");
    return;
  }

  metaChips.innerHTML = render_meta_html(result.word_count, result.reading_time_minutes, "");
  metaChips.querySelector(".meta-link")?.remove(); // an upload has no source page

  await runAiAndRender(result, resultJson, "", file.name);
}

// ── Shared: call AI then render ───────────────────────────────────────────
async function runAiAndRender(result, resultJson, pageUrl, pageTitle) {
  setLoadingMsg("Calling AI…");

  // A new summary replaces any story written for the previous one
  summaryRunId++;
  lastSummary   = "";
  lastPageTitle = pageTitle ?? "";
  lastSourceText = result.prompt_text ?? "";
  resetStory();
  const { provider, apiKey, model } = await chrome.runtime.sendMessage({ type: "GET_API_CONFIG" });

  let aiSummaryMd = "";
  let aiError     = "";

  if (apiKey) {
    const promptJson   = build_llm_prompt(result.prompt_text, pageUrl, pageTitle);
    const { system, user } = JSON.parse(promptJson);

    const llmResult = await chrome.runtime.sendMessage({
      type: "SUMMARIZE_PAGE",
      payload: { system, user, provider, apiKey, model },
    });

    if (llmResult.error) {
      aiError = llmResult.error;
    } else {
      aiSummaryMd = llmResult.summary ?? "";
      lastSummary = aiSummaryMd;
    }
  } else {
    aiError = "No API key set — showing offline summary only. Click ⚙ Settings to add one.";
  }

  viewResult.innerHTML = render_summary_html(resultJson, aiSummaryMd, aiError);
  if (aiSummaryMd) {
    const title   = viewResult.querySelector("#section-ai .section-title");
    const content = viewResult.querySelector("#section-ai .summary-content");
    if (title && content) {
      addSpeakButton(title, "Read summary aloud", () => content.innerText);
      // Copies the Markdown, so headings and bold amounts survive pasting
      addCopyButton(title, "Copy summary", () => aiSummaryMd);
    }
  }
  const keyTitle = viewResult.querySelector("#section-key .section-title");
  if (keyTitle) {
    addCopyButton(keyTitle, "Copy key sentences", () =>
      [...viewResult.querySelectorAll("#section-key .key-list li")]
        .map((li) => `- ${li.textContent.trim()}`)
        .join("\n"));
  }
  makeCollapsible(viewResult);
  showView("result");
}

// Append a 📋 button to a card title. `getText` is read at click time.
function addCopyButton(parent, label, getText) {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "copy-btn";
  btn.textContent = "📋";
  btn.title = label;
  btn.setAttribute("aria-label", label);
  let resetTimer = 0;
  btn.addEventListener("click", async () => {
    let ok = true;
    try {
      await navigator.clipboard.writeText(getText());
    } catch {
      ok = false;
    }
    btn.textContent = ok ? "✓ Copied" : "Copy failed";
    clearTimeout(resetTimer);
    resetTimer = setTimeout(() => { btn.textContent = "📋"; }, 1500);
  });
  parent.append(btn);
}

// ── Text size ─────────────────────────────────────────────────────────────
// Logic lives in ui.js. The header and the story modal each have A− / A+;
// all of them share one saved setting.
setupTextSize(
  document.getElementById("btn-text-smaller"),
  document.getElementById("btn-text-larger"),
);
setupTextSize(
  document.getElementById("btn-story-text-smaller"),
  document.getElementById("btn-story-text-larger"),
);

// The retelling controls card is static HTML, so enhance it now
makeCollapsible(viewStory);

// ── View state ────────────────────────────────────────────────────────────
function showView(name) {
  viewIdle.hidden    = name !== "idle";
  viewLoading.hidden = name !== "loading";
  viewError.hidden   = name !== "error";
  viewResult.hidden  = name !== "result";
  // The story needs an AI summary to retell
  viewStory.hidden   = name !== "result" || !lastSummary;
}

// ── Story retelling (romance or adventure) ────────────────────────────────
const GENRE_LABELS = {
  romance:   { heading: "💌 Retell as a Romance",    button: "💌 Retell" },
  adventure: { heading: "🧭 Retell as an Adventure", button: "🧭 Retell" },
  manga:     { heading: "🎌 Retell as a Manga",      button: "🎌 Retell" },
};

// Genres with a single style don't need the author picker
const SINGLE_STYLE_GENRES = new Set(["manga"]);

// Show only the authors for the chosen genre and select the first one
function applyGenre() {
  const genre = storyGenre.value;
  for (const group of storyAuthor.querySelectorAll("optgroup")) {
    const match = group.dataset.genre === genre;
    group.hidden   = !match;
    group.disabled = !match;
  }
  storyAuthor.value = storyAuthor.querySelector(`optgroup[data-genre="${genre}"] option`).value;
  const single = SINGLE_STYLE_GENRES.has(genre);
  storyAuthor.hidden = single;
  document.getElementById("story-author-label").hidden = single;
  // The heading text lives inside the collapse toggle once that is added
  (storyHeading.querySelector(".section-label") ?? storyHeading).textContent = GENRE_LABELS[genre].heading;
  btnStory.textContent     = GENRE_LABELS[genre].button;
}

// ── Story modal ───────────────────────────────────────────────────────────
function openStoryModal() {
  if (!storyOutput.hasChildNodes()) return;
  if (!storyModal.open) storyModal.showModal();
  storyOutput.scrollTop = 0;
}

function closeStoryModal() {
  if (storyModal.open) storyModal.close();
}

// ── Full-page story overlay ───────────────────────────────────────────────
// Shows the story over the whole website (src/story/story.html, placed by
// content.js). Returns false where extensions can't add to the page, such as
// the browser's PDF viewer or brave:// pages; callers then use the modal.
const STORY_KEY   = "fpf_story";
const storyStore  = chrome.storage.session ?? chrome.storage.local;

async function showStoryOverPage() {
  if (!storyOutput.hasChildNodes()) return false;
  try {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    if (!tab?.id || !/^(https?|file):/i.test(tab.url ?? "") || looksLikePdfUrl(tab.url)) {
      return false;
    }
    await storyStore.set({ [STORY_KEY]: { html: lastStoryHtml, title: storyModalTitle.textContent } });
    const reply = await sendToPage(tab.id, { type: "SHOW_STORY" });
    return reply?.ok === true;
  } catch {
    return false;
  }
}

async function hideStoryOverPage() {
  closeStoryWindow();
  try {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    if (tab?.id) await sendTabMessage(tab.id, { type: "HIDE_STORY" });
  } catch { /* no content script on this tab: nothing to hide */ }
  storyStore.remove(STORY_KEY);
}

// ── Story window (PDFs and browser pages) ─────────────────────────────────
// Where the overlay can't be placed on the page, open the same story page in
// its own small window, centered over the browser window. A modal inside the
// side panel could only be centered within the narrow panel.
const STORY_WINDOW = { maxWidth: 820, maxHeight: 900, margin: 80 };
let storyWindowId = null;

function closeStoryWindow() {
  if (storyWindowId === null) return;
  chrome.windows.remove(storyWindowId).catch(() => { /* already closed */ });
  storyWindowId = null;
}

async function showStoryWindow() {
  if (!storyOutput.hasChildNodes() || !chrome.windows?.create) return false;
  try {
    await storyStore.set({ [STORY_KEY]: { html: lastStoryHtml, title: storyModalTitle.textContent } });
    closeStoryWindow(); // replace any previous story window

    // The side panel belongs to the browser window that was last focused
    const browserWin = await chrome.windows.getLastFocused();
    const bw = browserWin.width  ?? 1024;
    const bh = browserWin.height ?? 768;
    const width  = Math.max(360, Math.min(STORY_WINDOW.maxWidth,  bw - STORY_WINDOW.margin));
    const height = Math.max(400, Math.min(STORY_WINDOW.maxHeight, bh - STORY_WINDOW.margin));

    const win = await chrome.windows.create({
      url: chrome.runtime.getURL("src/story/story.html"),
      type: "popup",
      width,
      height,
      left: Math.round((browserWin.left ?? 0) + (bw - width) / 2),
      top:  Math.round((browserWin.top  ?? 0) + (bh - height) / 2),
      focused: true,
    });
    storyWindowId = win?.id ?? null;
    return true;
  } catch {
    return false;
  }
}

chrome.windows?.onRemoved?.addListener((id) => {
  if (id === storyWindowId) storyWindowId = null;
});

async function showStory() {
  if (await showStoryOverPage()) return;
  if (await showStoryWindow()) return;
  openStoryModal(); // last resort, e.g. browsers without the windows API
}

btnStoryOpen.addEventListener("click", showStory);
btnStoryClose.addEventListener("click", closeStoryModal);
// Esc and the ✕ button both end up here: stop any read-aloud from the story
storyModal.addEventListener("close", () => stopSpeakingIn(storyOutput));
// Clicking the dimmed backdrop (outside the dialog box) closes it too
storyModal.addEventListener("click", (e) => {
  if (e.target === storyModal) closeStoryModal();
});

function resetStory() {
  closeStoryModal();
  if (lastStoryHtml) hideStoryOverPage();
  lastStoryHtml = "";
  stopSpeakingIn(storyOutput);
  storyOutput.innerHTML = "";
  btnStoryOpen.hidden = true;
  lastClauses = [];
  storyStatus.hidden    = true;
  storyStatus.classList.remove("error");
}

function setStoryStatus(msg, { busy = false, error = false } = {}) {
  storyStatusMsg.textContent = msg;
  storyStatus.querySelector(".spinner").hidden = !busy;
  storyStatus.classList.toggle("error", error);
  storyStatus.hidden = false;
}

async function runStory() {
  if (storyBusy || !lastSummary) return;
  const runId  = summaryRunId;
  const author = storyAuthor.value;

  storyBusy = true;
  btnStory.disabled = true;
  stopSpeakingIn(storyOutput);
  storyOutput.innerHTML = "";
  btnStoryOpen.hidden = true;
  setStoryStatus(`Writing your ${storyGenre.value}… this can take up to a minute.`, { busy: true });

  try {
    const { provider, apiKey, model } = await chrome.runtime.sendMessage({ type: "GET_API_CONFIG" });
    if (!apiKey) {
      setStoryStatus("No API key set. Click ⚙ Settings to add one.", { error: true });
      return;
    }

    const { system, user } = JSON.parse(build_story_prompt(lastSummary, lastPageTitle, author));
    const reply = await chrome.runtime.sendMessage({
      type: "SUMMARIZE_PAGE",
      payload: { system, user, provider, apiKey, model, maxTokens: STORY_MAX_TOKENS },
    });

    // The user summarized another page while the story was being written
    if (runId !== summaryRunId) return;

    if (reply?.error) {
      setStoryStatus(`Could not write the story: ${reply.error}`, { error: true });
      return;
    }

    // Rust parses the AI's JSON and returns escaped, ready-to-insert HTML
    // Rust also matches each chapter to its closest clause in the source text
    const out = JSON.parse(render_story_html(reply?.summary ?? "", author, lastSourceText));
    if (!out.ok) {
      setStoryStatus(out.error, { error: true });
      return;
    }
    storyStatus.hidden = true;
    lastStoryHtml = out.html; // unenhanced copy for the full-page overlay
    storyOutput.innerHTML = out.html;
    lastClauses = out.clauses ?? [];
    addStorySpeakButtons(storyOutput);
    makeCollapsible(storyOutput);
    // Title the modal after the genre option, e.g. "💌 Romance retelling"
    storyModalTitle.textContent = `${storyGenre.options[storyGenre.selectedIndex].text} retelling`;
    btnStoryOpen.hidden = false;
    await showStory();
  } catch (e) {
    if (runId === summaryRunId) setStoryStatus(`Something went wrong: ${e?.message ?? e}`, { error: true });
  } finally {
    storyBusy = false;
    btnStory.disabled = false;
  }
}

function showLoading(msg) {
  stopSpeaking(); // the text being read is about to be replaced
  setLoadingMsg(msg);
  showView("loading");
}

function setLoadingMsg(msg) {
  loadingMsg.textContent = msg;
}

function showError(msg) {
  errorMsg.textContent = msg;
  showView("error");
}

// ── PDF tab handling ──────────────────────────────────────────────────────
// True when the URL's path ends in ".pdf", ignoring any ?query or #fragment
// (e.g. "contract.pdf#page=3" or "contract.pdf?download=1").
function looksLikePdfUrl(url) {
  try {
    return new URL(url).pathname.toLowerCase().endsWith(".pdf");
  } catch {
    return false;
  }
}

// Extract the PDF at `url`, then summarize it. Returns true on success.
// With reportErrors false, failures return false silently so the caller can
// show its own message (used when we're only guessing the tab is a PDF).
async function summarizePdf(url, title, { reportErrors }) {
  setLoadingMsg("Reading PDF…");
  let pdfResult = await chrome.runtime.sendMessage({
    type: "EXTRACT_PDF",
    payload: { url },
  });

  // Browsers without the offscreen API (Firefox, Safari): run PDF.js here
  if (pdfResult?.error === "NO_OFFSCREEN") {
    pdfResult = await extractPdfLocally(url);
  }

  if (!pdfResult || pdfResult.error || !pdfResult.text?.trim()) {
    if (reportErrors) {
      if (url.startsWith("file:") && pdfResult?.error) {
        showError(
          "Could not read this local PDF. In brave://extensions, open this extension's " +
          "Details and turn on \"Allow access to file URLs\", or use 📄 Upload instead."
        );
      } else {
        const reason = pdfResult?.error ||
          "no text found. It may be a scanned image; a PDF needs selectable text.";
        showError(`Could not read PDF: ${reason}`);
      }
    }
    return false;
  }

  setLoadingMsg("Processing PDF with Rust/WASM engine…");

  // The PDF is plain text already. Wrap it in minimal HTML so the Rust HTML
  // parser can handle it, escaping it so text like "<b>" isn't read as markup.
  const wrappedHtml = `<html><body><article>${escapeHtml(pdfResult.text).replace(/\n/g, "<br>")}</article></body></html>`;
  const resultJson  = build_summary_result_from_html(wrappedHtml, url, MAX_PROMPT_CHARS);
  const result      = JSON.parse(resultJson);

  metaChips.innerHTML = render_meta_html(result.word_count, result.reading_time_minutes, url);

  await runAiAndRender(result, resultJson, url, title || `PDF (${pdfResult.pageCount} pages)`);
  return true;
}

// ── PDF extraction without an offscreen document ──────────────────────────
// `source` is a URL string, or an ArrayBuffer for an uploaded file.
async function extractPdfLocally(source) {
  try {
    const { getDocument, GlobalWorkerOptions } = await import("../lib/pdf.min.mjs");
    GlobalWorkerOptions.workerSrc = chrome.runtime.getURL("src/lib/pdf.worker.min.mjs");

    let data = source;
    if (typeof source === "string") {
      const res = await fetch(source);
      if (!res.ok) throw new Error(`HTTP ${res.status} fetching PDF`);
      data = await res.arrayBuffer();
    }
    const pdf = await getDocument({ data }).promise;

    const parts = [];
    for (let i = 1; i <= pdf.numPages; i++) {
      const content = await (await pdf.getPage(i)).getTextContent();
      parts.push(content.items.map((item) => item.str).join(" "));
    }
    return { text: parts.join("\n\n"), pageCount: pdf.numPages };
  } catch (err) {
    return { error: err.message };
  }
}

// ── Browser API helpers ───────────────────────────────────────────────────

// Ask the tab's content script for the page. Tabs that were open before the
// extension was installed or reloaded have no working content script, so
// inject a fresh copy and ask again.
async function sendToPage(tabId, msg) {
  try {
    return await sendTabMessage(tabId, msg);
  } catch {
    await chrome.scripting.executeScript({ target: { tabId }, files: ["src/content.js"] });
    return await sendTabMessage(tabId, msg);
  }
}

function getPageContent(tabId) {
  return sendToPage(tabId, { type: "EXTRACT_CONTENT" });
}
function sendTabMessage(tabId, msg) {
  return new Promise((resolve, reject) => {
    chrome.tabs.sendMessage(tabId, msg, (response) => {
      if (chrome.runtime.lastError) {
        reject(new Error(chrome.runtime.lastError.message));
      } else {
        resolve(response);
      }
    });
  });
}
