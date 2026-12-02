/**
 * background.js – Service worker (Chromium) / background script (Firefox).
 *
 * Supports:
 *   - Regular web pages  (via content script)
 *   - PDF files          (fetched & parsed here using PDF.js)
 *
 * AI providers:
 *   - Google Gemini  (free tier)
 *   - Groq           (free tier)
 *   - Mistral        (free "Experiment" tier on La Plateforme)
 *   - OpenAI         (paid / free trial)
 */

// ── Panel strategy ────────────────────────────────────────────────────────
function panelStrategy() {
  if (typeof chrome !== "undefined" && chrome.sidePanel?.open) return "sidePanel";
  if (typeof browser !== "undefined" && browser.sidebarAction?.open) return "sidebarAction";
  return "overlay";
}

async function openPanel(tabId) {
  const strategy = panelStrategy();
  if (strategy === "sidePanel") { await chrome.sidePanel.open({ tabId }); return; }
  if (strategy === "sidebarAction") { await browser.sidebarAction.open(); return; }
  const panelUrl = chrome.runtime.getURL("src/sidepanel/sidepanel.html");
  try {
    await sendTabMessage(tabId, { type: "TOGGLE_SPLIT", payload: { sidepanelUrl: panelUrl } });
  } catch { chrome.tabs.create({ url: panelUrl }); }
}

function sendTabMessage(tabId, msg) {
  return new Promise((resolve, reject) => {
    chrome.tabs.sendMessage(tabId, msg, (response) => {
      if (chrome.runtime.lastError) reject(new Error(chrome.runtime.lastError.message));
      else resolve(response);
    });
  });
}

// ── Toolbar click ─────────────────────────────────────────────────────────
chrome.action.onClicked.addListener((tab) => openPanel(tab.id));

// ── Message router ────────────────────────────────────────────────────────
chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  switch (message.type) {

    case "SUMMARIZE_PAGE":
      handleSummarize(message.payload, sendResponse);
      return true;

    case "GET_API_CONFIG":
      chrome.storage.sync.get(["ai_provider", "api_key", "ai_model"], (data) => {
        sendResponse({
          provider: data.ai_provider || "gemini",
          apiKey:   data.api_key    || "",
          model:    data.ai_model   || "",
        });
      });
      return true;

    case "EXTRACT_PDF":
      extractPdfViaOffscreen(message.payload.url, sendResponse);
      return true;

    default: break;
  }
});

// ── PDF extraction via offscreen document ─────────────────────────────────
// Service workers cannot use dynamic import() so PDF.js runs in a hidden
// offscreen page instead. We create it on demand and close it when done.
async function extractPdfViaOffscreen(pdfUrl, sendResponse) {
  // Firefox/Safari have no offscreen API; the side panel extracts PDFs itself there.
  if (!chrome.offscreen) {
    sendResponse({ error: "NO_OFFSCREEN" });
    return;
  }
  const offscreenUrl = chrome.runtime.getURL("src/offscreen/offscreen.html");

  // Create the offscreen document if it doesn't already exist
  const existing = await chrome.offscreen.hasDocument?.() ?? false;
  if (!existing) {
    try {
      await chrome.offscreen.createDocument({
        url: offscreenUrl,
        reasons: ["WORKERS"],
        justification: "Run PDF.js to extract text from PDF files",
      });
    } catch (e) {
      // Already exists — that's fine
      if (!e.message?.includes("already")) {
        sendResponse({ error: `Could not create offscreen document: ${e.message}` });
        return;
      }
    }
  }

  // Give the offscreen page a moment to initialise its message listener
  await new Promise(r => setTimeout(r, 200));

  // Ask the offscreen page to do the extraction
  chrome.runtime.sendMessage(
    { type: "EXTRACT_PDF_OFFSCREEN", payload: { url: pdfUrl } },
    (result) => {
      // Close the offscreen document to free resources
      chrome.offscreen.closeDocument?.().catch(() => {});
      sendResponse(result ?? { error: "No response from offscreen document" });
    }
  );
}

// ── AI summarization dispatcher ───────────────────────────────────────────
// Output-token cap per request. Callers may pass a larger `maxTokens`
// (the romance retelling does); it is clamped to this range.
const DEFAULT_MAX_TOKENS = 4096;
const LIMIT_MAX_TOKENS   = 8192;

async function handleSummarize({ system, user, provider, apiKey, model, maxTokens }, sendResponse) {
  if (!apiKey) {
    sendResponse({ error: "No API key configured. Open ⚙ Settings to add one." });
    return;
  }
  const tokens = Math.min(Math.max(Number(maxTokens) || DEFAULT_MAX_TOKENS, 256), LIMIT_MAX_TOKENS);
  try {
    let summary;
    if (provider === "gemini")       summary = await callGemini(system, user, apiKey, model, tokens);
    else if (provider === "groq")    summary = await callGroq(system, user, apiKey, model, tokens);
    else if (provider === "mistral") summary = await callMistral(system, user, apiKey, model, tokens);
    else                             summary = await callOpenAI(system, user, apiKey, model, tokens);
    sendResponse({ summary });
  } catch (err) {
    sendResponse({ error: err.message });
  }
}

// ── Google Gemini ─────────────────────────────────────────────────────────
// Models Google has shut down. Saved settings may still contain these.
const RETIRED_GEMINI_MODELS = ["gemini-2.0-flash", "gemini-1.5-flash", "gemini-1.5-pro"];
const DEFAULT_GEMINI_MODEL  = "gemini-3.8-flash";

async function callGemini(system, user, apiKey, model, maxTokens = DEFAULT_MAX_TOKENS) {
  // Fall back to the default if nothing is saved, the saved model is retired,
  // or the saved model belongs to another provider (e.g. "gpt-4o-mini").
  const m = model && model.startsWith("gemini-") && !RETIRED_GEMINI_MODELS.includes(model)
    ? model
    : DEFAULT_GEMINI_MODEL;
  const url = `https://generativelanguage.googleapis.com/v1beta/models/${m}:generateContent?key=${apiKey}`;
  const res = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      system_instruction: { parts: [{ text: system }] },
      contents: [{ role: "user", parts: [{ text: user }] }],
      generationConfig: { maxOutputTokens: maxTokens, temperature: 0.2 },
    }),
  });
  if (!res.ok) {
    const err = await res.json().catch(() => ({}));
    throw new Error(`Gemini error ${res.status}: ${err?.error?.message || res.statusText}`);
  }
  const data = await res.json();
  return data.candidates?.[0]?.content?.parts?.[0]?.text ?? "";
}

// ── Groq ──────────────────────────────────────────────────────────────────
// Models Groq has shut down (see console.groq.com/docs/deprecations).
// Saved settings may still contain these.
const RETIRED_GROQ_MODELS = [
  "llama-3.1-8b-instant", "llama-3.3-70b-versatile",
  "llama3-70b-8192", "llama3-8b-8192", "mixtral-8x7b-32768",
  "gemma2-9b-it", "qwen/qwen3-32b", "qwen/qwen3.6-27b",
];
const DEFAULT_GROQ_MODEL = "openai/gpt-oss-20b";

async function callGroq(system, user, apiKey, model, maxTokens = DEFAULT_MAX_TOKENS) {
  // Fall back to the default if nothing is saved, the saved model is retired,
  // or the saved model belongs to another provider (Gemini / OpenAI names).
  const m = model && !RETIRED_GROQ_MODELS.includes(model) &&
            !model.startsWith("gemini-") && !model.startsWith("gpt-") &&
            !isMistralModel(model)
    ? model
    : DEFAULT_GROQ_MODEL;

  const body = {
    model: m,
    messages: [{ role: "system", content: system }, { role: "user", content: user }],
    // Reasoning models count their thinking toward this limit, so allow more
    // room than the 1024 used for non-reasoning models.
    max_completion_tokens: maxTokens,
    temperature: 0.2,
  };
  // Keep reasoning short and out of the summary text.
  if (m.startsWith("openai/gpt-oss")) {
    body.reasoning_effort  = "low";
    body.include_reasoning = false;
  } else if (m.startsWith("qwen/")) {
    body.reasoning_effort = "none";
  }

  const res = await fetch("https://api.groq.com/openai/v1/chat/completions", {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${apiKey}` },
    body: JSON.stringify(body),
  });
  if (!res.ok) {
    const err = await res.json().catch(() => ({}));
    throw new Error(`Groq error ${res.status}: ${err?.error?.message || res.statusText}`);
  }
  const data = await res.json();
  const text = data.choices?.[0]?.message?.content ?? "";
  // Safety net: drop any <think>…</think> block a model returns inline
  return text.replace(/<think>[\s\S]*?<\/think>/g, "").trim();
}

// ── Mistral ───────────────────────────────────────────────────────────────
// OpenAI-compatible chat completions API. The "-latest" aliases track
// Mistral's current model in each tier, so they don't need updating.
const DEFAULT_MISTRAL_MODEL = "mistral-small-latest";

function isMistralModel(model) {
  return /^(mistral|ministral|magistral|open-mistral|codestral)/.test(model || "");
}

async function callMistral(system, user, apiKey, model, maxTokens = DEFAULT_MAX_TOKENS) {
  // Fall back to the default if nothing is saved or the saved model belongs
  // to another provider (Gemini / Groq / OpenAI names).
  const m = isMistralModel(model) ? model : DEFAULT_MISTRAL_MODEL;

  const res = await fetch("https://api.mistral.ai/v1/chat/completions", {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${apiKey}` },
    body: JSON.stringify({
      model: m,
      messages: [{ role: "system", content: system }, { role: "user", content: user }],
      max_tokens: maxTokens,
      temperature: 0.2,
    }),
  });
  if (!res.ok) {
    const err = await res.json().catch(() => ({}));
    const detail = err?.message || err?.error?.message || res.statusText;
    throw new Error(`Mistral error ${res.status}: ${detail}`);
  }
  const data = await res.json();
  const content = data.choices?.[0]?.message?.content ?? "";
  // Newer models can return content as an array of typed chunks
  if (Array.isArray(content)) {
    return content.map((c) => (typeof c === "string" ? c : c?.text ?? "")).join("").trim();
  }
  return content;
}

// ── OpenAI ────────────────────────────────────────────────────────────────
async function callOpenAI(system, user, apiKey, model, maxTokens = DEFAULT_MAX_TOKENS) {
  // Ignore a saved model that belongs to another provider
  const m   = model && /^(gpt-|o\d|chatgpt-)/.test(model) ? model : "gpt-4o-mini";
  const res = await fetch("https://api.openai.com/v1/chat/completions", {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${apiKey}` },
    body: JSON.stringify({
      model: m,
      messages: [{ role: "system", content: system }, { role: "user", content: user }],
      // The summary previously used 2048 here; keep it unless a caller asks for more.
      max_tokens: maxTokens === DEFAULT_MAX_TOKENS ? 2048 : maxTokens,
      temperature: 0.2,
    }),
  });
  if (!res.ok) {
    const err = await res.json().catch(() => ({}));
    throw new Error(`OpenAI error ${res.status}: ${err?.error?.message || res.statusText}`);
  }
  const data = await res.json();
  return data.choices?.[0]?.message?.content ?? "";
}
