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
const DEMO_URL = "https://www.termsfeed.com/public/uploads/2022/01/sample-small-business-terms-conditions-template.pdf";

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
  idleMsg.innerHTML = "Demo loaded: a sample terms and conditions PDF. Click <strong>Summarize</strong> to see a summary.";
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
// Every font size in sidepanel.css is multiplied by --text-scale.
// The choice is saved so it carries over to the next time the panel opens.
const TEXT_SCALES = [1, 1.15, 1.3, 1.5, 1.75];
const btnTextSmaller = document.getElementById("btn-text-smaller");
const btnTextLarger  = document.getElementById("btn-text-larger");
let textScaleIndex = 0;

function applyTextScale(index) {
  textScaleIndex = Math.max(0, Math.min(TEXT_SCALES.length - 1, index));
  document.documentElement.style.setProperty("--text-scale", TEXT_SCALES[textScaleIndex]);
  btnTextSmaller.disabled = textScaleIndex === 0;
  btnTextLarger.disabled  = textScaleIndex === TEXT_SCALES.length - 1;
  const pct = Math.round(TEXT_SCALES[textScaleIndex] * 100);
  btnTextSmaller.title = btnTextLarger.title = `Text size: ${pct}%`;
}

function changeTextScale(step) {
  applyTextScale(textScaleIndex + step);
  chrome.storage.local.set({ text_scale: TEXT_SCALES[textScaleIndex] });
}

btnTextSmaller.addEventListener("click", () => changeTextScale(-1));
btnTextLarger.addEventListener("click",  () => changeTextScale(+1));

applyTextScale(0);
chrome.storage.local.get("text_scale").then(({ text_scale }) => {
  const saved = TEXT_SCALES.indexOf(text_scale);
  if (saved > 0) applyTextScale(saved);
});

// ── Collapsible cards ─────────────────────────────────────────────────────
// Every `.section` card with a `.section-title` gets a toggle button in its
// title. Clicking it hides the rest of the card. Cards start open.
// Call again after rendering new HTML; already-enhanced cards are skipped.
let collapseId = 0;

function makeCollapsible(root) {
  root.querySelectorAll(".section").forEach((section) => {
    const title = section.querySelector(":scope > .section-title");
    if (!title || section.dataset.collapsible) return;
    section.dataset.collapsible = "1";

    // Everything after the title goes into a body that can be hidden
    const body = document.createElement("div");
    body.className = "section-body";
    body.id = `section-body-${++collapseId}`;
    while (title.nextSibling) body.appendChild(title.nextSibling);
    section.appendChild(body);

    // Title text moves into the toggle; a 🔊 button stays outside it
    // (buttons can't be nested)
    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.className = "section-toggle";
    toggle.setAttribute("aria-expanded", "true");
    toggle.setAttribute("aria-controls", body.id);
    const chevron = document.createElement("span");
    chevron.className = "section-chevron";
    chevron.setAttribute("aria-hidden", "true");
    chevron.textContent = "▾";
    const label = document.createElement("span");
    label.className = "section-label";
    for (const node of [...title.childNodes]) {
      const isButton = node instanceof Element && node.matches(".speak-btn, .copy-btn");
      if (!isButton) label.appendChild(node);
    }
    toggle.append(chevron, label);
    title.prepend(toggle);

    toggle.addEventListener("click", () => {
      const open = toggle.getAttribute("aria-expanded") !== "true";
      toggle.setAttribute("aria-expanded", String(open));
      body.hidden = !open;
      section.classList.toggle("collapsed", !open);
    });
  });
}

// ── Read aloud (browser text-to-speech) ───────────────────────────────────
// Uses the Web Speech API: free, no permissions, and the text stays on the
// user's device. Buttons are hidden if the browser has no speech support.
const tts = "speechSynthesis" in window ? window.speechSynthesis : null;
let speakingBtn = null;
let speakToken  = 0;   // bumps on every start/stop so stale speech events are ignored

function setSpeakState(btn, speaking) {
  btn.textContent = speaking ? "⏹" : "🔊";
  btn.setAttribute("aria-pressed", String(speaking));
  btn.setAttribute("aria-label", speaking ? "Stop reading" : btn.dataset.label);
  btn.title = speaking ? "Stop reading" : btn.dataset.label;
}

function stopSpeaking() {
  speakToken++;
  tts?.cancel();
  if (speakingBtn) setSpeakState(speakingBtn, false);
  speakingBtn = null;
}

// Stop only if the button being read sits inside `container`
function stopSpeakingIn(container) {
  if (speakingBtn && container.contains(speakingBtn)) stopSpeaking();
}

// Emoji would be read out by name ("pushpin"), so drop them
function cleanForSpeech(text) {
  return text.replace(/\p{Extended_Pictographic}|\uFE0F/gu, "").trim();
}

// Chrome stops long utterances after about 15 seconds, so speak the text
// in sentence-sized pieces.
function chunkText(text, max = 220) {
  const parts  = text.match(/[^.!?\n]+[.!?]*\s*|\n+/g) ?? [text];
  const chunks = [];
  let cur = "";
  for (const part of parts) {
    if (cur && (cur + part).length > max) { chunks.push(cur.trim()); cur = ""; }
    cur += part;
  }
  if (cur.trim()) chunks.push(cur.trim());
  return chunks.filter(Boolean);
}

function speak(btn, text) {
  stopSpeaking();
  const chunks = chunkText(cleanForSpeech(text));
  if (!chunks.length) return;

  const token = ++speakToken;
  const done  = () => {
    if (token !== speakToken) return;
    setSpeakState(btn, false);
    speakingBtn = null;
  };

  speakingBtn = btn;
  setSpeakState(btn, true);
  chunks.forEach((chunk, i) => {
    const u = new SpeechSynthesisUtterance(chunk);
    u.lang = document.documentElement.lang || "en";
    u.onerror = done;
    if (i === chunks.length - 1) u.onend = done;
    tts.speak(u);
  });
}

// Prepend a 🔊 toggle button to `parent`. `getText` is read at click time.
function addSpeakButton(parent, label, getText) {
  if (!tts) return;
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "speak-btn";
  btn.dataset.label = label;
  setSpeakState(btn, false);
  btn.addEventListener("click", () => {
    if (speakingBtn === btn) stopSpeaking();
    else speak(btn, getText());
  });
  parent.prepend(btn);
}

// One button per chapter: heading, story, then the real point
function addStorySpeakButtons() {
  storyOutput.querySelectorAll(".story-chapter").forEach((chapter, i) => {
    const heading = chapter.querySelector(".chapter-heading");
    if (!heading) return;
    addSpeakButton(heading, `Read chapter ${i + 1} aloud`, () => {
      // Heading text without the "Chapter N" label or the button itself
      const copy = heading.cloneNode(true);
      copy.querySelectorAll(".chapter-num, .speak-btn").forEach((el) => el.remove());
      const title = copy.textContent.trim();
      const story = chapter.querySelector(".chapter-text")?.innerText ?? "";
      const point = chapter.querySelector(".real-point p")?.innerText ?? "";
      return [
        `Chapter ${i + 1}. ${title}`,
        story,
        point ? `The real point. ${point}` : "",
      ].join("\n");
    });
  });
}

// Stop reading when the panel closes or navigates away
window.addEventListener("pagehide", () => tts?.cancel());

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

function resetStory() {
  stopSpeakingIn(storyOutput);
  storyOutput.innerHTML = "";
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
    storyOutput.innerHTML = out.html;
    lastClauses = out.clauses ?? [];
    addStorySpeakButtons();
    makeCollapsible(storyOutput);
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
async function getPageContent(tabId) {
  try {
    return await sendTabMessage(tabId, { type: "EXTRACT_CONTENT" });
  } catch {
    await chrome.scripting.executeScript({ target: { tabId }, files: ["src/content.js"] });
    return await sendTabMessage(tabId, { type: "EXTRACT_CONTENT" });
  }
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
