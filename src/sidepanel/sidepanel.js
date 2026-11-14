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

import { initSync,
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

const metaBar     = document.getElementById("meta-bar");
const viewIdle    = document.getElementById("view-idle");
const viewLoading = document.getElementById("view-loading");
const viewError   = document.getElementById("view-error");
const viewResult  = document.getElementById("view-result");
const loadingMsg  = document.getElementById("loading-msg");
const errorMsg    = document.getElementById("error-msg");

// ── State ─────────────────────────────────────────────────────────────────
let wasmReady      = false;
let lastSummary    = "";
let pendingRun     = false; // true if user clicked before WASM finished loading

// ── Boot: load WASM ───────────────────────────────────────────────────────
(async () => {
  try {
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
      runSummarize();
    }
  } catch (e) {
    showError(`Failed to load WASM engine: ${e.message ?? e}`);
  }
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

  const isPdf = tab.url?.toLowerCase().endsWith(".pdf") ||
                tab.url?.toLowerCase().includes(".pdf?");

  let rawText  = "";
  let pageUrl  = tab.url  ?? "";
  let pageTitle = tab.title ?? pageUrl;

  if (isPdf) {
    // ── PDF path: background fetches & parses with PDF.js ──────────────
    setLoadingMsg("Reading PDF…");
    const pdfResult = await chrome.runtime.sendMessage({
      type: "EXTRACT_PDF",
      payload: { url: tab.url },
    });

    if (pdfResult.error) {
      showError(`Could not read PDF: ${pdfResult.error}`);
      return;
    }

    rawText   = pdfResult.text;
    pageTitle = pageTitle || `PDF (${pdfResult.pageCount} pages)`;

    setLoadingMsg("Processing PDF with Rust/WASM engine…");

    // For PDFs we have plain text already — wrap it in minimal HTML so the
    // Rust HTML parser can handle it normally
    const wrappedHtml = `<html><body><article>${rawText.replace(/\n/g, "<br>")}</article></body></html>`;
    const resultJson  = build_summary_result_from_html(wrappedHtml, pageUrl, 12000);
    const result      = JSON.parse(resultJson);

    metaBar.innerHTML = render_meta_html(result.word_count, result.reading_time_minutes, pageUrl);
    metaBar.hidden    = false;

    await runAiAndRender(result, resultJson, pageUrl, pageTitle);

  } else {
    // ── Normal web page path: content script extracts HTML ─────────────
    let pageData;
    try {
      pageData = await sendTabMessage(tab.id, { type: "EXTRACT_CONTENT" });
    } catch {
      showError(
        "Could not read this page. Browser internal pages (brave://, about:) " +
        "cannot be accessed. Try a regular website or PDF URL."
      );
      return;
    }

    if (!pageData?.html) {
      showError("No readable content found on this page.");
      return;
    }

    setLoadingMsg("Processing with Rust/WASM engine…");
    const resultJson = build_summary_result_from_html(pageData.html, pageData.pageUrl, 12000);
    const result     = JSON.parse(resultJson);

    metaBar.innerHTML = render_meta_html(result.word_count, result.reading_time_minutes, pageData.pageUrl);
    metaBar.hidden    = false;

    await runAiAndRender(result, resultJson, pageData.pageUrl, pageData.pageTitle);
  }
}

// ── Shared: call AI then render ───────────────────────────────────────────
async function runAiAndRender(result, resultJson, pageUrl, pageTitle) {
  setLoadingMsg("Calling AI…");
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
