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

import init, {
  build_summary_result_from_html,
  build_llm_prompt,
  render_summary_html,
  render_meta_html,
} from "../wasm/fine_print_engine.js";

// ── DOM refs ──────────────────────────────────────────────────────────────
const btnSummarize = document.getElementById("btn-summarize");
const btnCopy      = document.getElementById("btn-copy");
const btnRetry     = document.getElementById("btn-retry");
const btnSettings  = document.getElementById("btn-settings");

const metaBar  = document.getElementById("meta-bar");
const viewIdle    = document.getElementById("view-idle");
const viewLoading = document.getElementById("view-loading");
const viewError   = document.getElementById("view-error");
const viewResult  = document.getElementById("view-result");
const loadingMsg  = document.getElementById("loading-msg");
const errorMsg    = document.getElementById("error-msg");

// ── State ─────────────────────────────────────────────────────────────────
let wasmReady   = false;
let lastSummary = "";

// ── Boot ──────────────────────────────────────────────────────────────────
(async () => {
  await init();
  wasmReady = true;
})();

// ── Events ────────────────────────────────────────────────────────────────
btnSummarize.addEventListener("click", runSummarize);
btnRetry.addEventListener("click", runSummarize);
btnCopy.addEventListener("click", () => {
  if (lastSummary) navigator.clipboard.writeText(lastSummary);
});
btnSettings.addEventListener("click", () => chrome.runtime.openOptionsPage());

// ── Main flow ─────────────────────────────────────────────────────────────
async function runSummarize() {
  if (!wasmReady) {
    showError("WASM engine not ready yet — please try again in a moment.");
    return;
  }

  showLoading("Extracting page content…");

  // 1. Get active tab
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });

  // 2. Ask content script for raw HTML (all logic is in Rust now)
  let pageData;
  try {
    pageData = await sendTabMessage(tab.id, { type: "EXTRACT_CONTENT" });
  } catch {
    showError(
      "Could not read this page. Some pages (chrome://, PDFs, extension pages) " +
      "cannot be accessed by extensions."
    );
    return;
  }

  if (!pageData?.html) {
    showError("No readable content found on this page.");
    return;
  }

  setLoadingMsg("Processing with Rust/WASM engine…");

  // 3. All text extraction, link parsing, cleaning → Rust
  const resultJson = build_summary_result_from_html(
    pageData.html,
    pageData.pageUrl,
    12000
  );

  const result = JSON.parse(resultJson);

  // 4. Render meta bar — HTML string from Rust
  metaBar.innerHTML = render_meta_html(
    result.word_count,
    result.reading_time_minutes,
    pageData.pageUrl
  );
  metaBar.hidden = false;

  // 5. Fetch API key, call OpenAI
  setLoadingMsg("Calling AI…");
  const { apiKey } = await chrome.runtime.sendMessage({ type: "GET_API_KEY" });

  let aiSummaryMd = "";
  let aiError     = "";

  if (apiKey) {
    const promptJson  = build_llm_prompt(
      result.prompt_text,
      pageData.pageUrl,
      pageData.pageTitle
    );
    const { system, user } = JSON.parse(promptJson);

    const llmResult = await chrome.runtime.sendMessage({
      type: "SUMMARIZE_PAGE",
      payload: { system, user, apiKey },
    });

    if (llmResult.error) {
      aiError = llmResult.error;
    } else {
      aiSummaryMd = llmResult.summary ?? "";
      lastSummary = aiSummaryMd;
    }
  }

  // 6. Full panel HTML rendered entirely by Rust
  viewResult.innerHTML = render_summary_html(resultJson, aiSummaryMd, aiError);
  showView("result");

  if (aiSummaryMd) btnCopy.hidden = false;
}

// ── View state ────────────────────────────────────────────────────────────
function showView(name) {
  viewIdle.hidden    = name !== "idle";
  viewLoading.hidden = name !== "loading";
  viewError.hidden   = name !== "error";
  viewResult.hidden  = name !== "result";
}

function showLoading(msg) {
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

// ── Browser API helpers ───────────────────────────────────────────────────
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
