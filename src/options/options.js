/**
 * options.js – Settings page.
 * Supports Google Gemini (free), Groq (free), Mistral (free tier), and OpenAI (paid).
 */

import { initSync, validate_api_key } from "../wasm/fine_print_engine.js";

// ── Boot: load WASM ───────────────────────────────────────────────────────
(async () => {
  const wasmUrl    = chrome.runtime.getURL("src/wasm/fine_print_engine_bg.wasm");
  const response   = await fetch(wasmUrl);
  const wasmBuffer = await response.arrayBuffer();
  const wasmModule = new WebAssembly.Module(wasmBuffer);
  initSync({ module: wasmModule });

  // Load saved settings
  chrome.storage.sync.get(["ai_provider", "api_key", "ai_model"], (data) => {
    const provider = data.ai_provider || "gemini";
    providerSelect.value = provider;
    if (data.api_key)  apiKeyInput.value = data.api_key;
    if (data.ai_model) setModelValue(provider, data.ai_model);
    // A saved model that is no longer in the list (e.g. a retired one)
    // leaves the dropdown blank; show the first, current option instead.
    const modelSelect = document.getElementById(`model-${provider}`);
    if (modelSelect && modelSelect.selectedIndex === -1) modelSelect.selectedIndex = 0;
    updateProviderUI(provider);
  });
})();

// ── DOM refs ──────────────────────────────────────────────────────────────
const providerSelect = document.getElementById("provider-select");
const apiKeyInput    = document.getElementById("api-key");
const btnToggleKey   = document.getElementById("btn-toggle-key");
const btnSave        = document.getElementById("btn-save");
const saveStatus     = document.getElementById("save-status");
const btnSaveModel   = document.getElementById("btn-save-model");
const modelStatus    = document.getElementById("model-status");

// ── Provider switch — show/hide relevant hints and model dropdowns ─────────
providerSelect.addEventListener("change", () => {
  updateProviderUI(providerSelect.value);
});

function updateProviderUI(provider) {
  // Instruction cards
  document.querySelectorAll(".provider-instructions").forEach(el => el.hidden = true);
  const instructions = document.getElementById(`instructions-${provider}`);
  if (instructions) instructions.hidden = false;

  // Hide the placeholder hint once a provider is selected
  document.getElementById("key-placeholder-hint").hidden = true;

  // Model dropdowns
  document.querySelectorAll("[id^='model-field-']").forEach(el => el.hidden = true);
  const modelField = document.getElementById(`model-field-${provider}`);
  if (modelField) modelField.hidden = false;
}

function getModelValue(provider) {
  const el = document.getElementById(`model-${provider}`);
  return el ? el.value : "";
}

function setModelValue(provider, value) {
  const el = document.getElementById(`model-${provider}`);
  if (el) el.value = value;
}

// ── Toggle key visibility ─────────────────────────────────────────────────
btnToggleKey.addEventListener("click", () => {
  const hidden = apiKeyInput.type === "password";
  apiKeyInput.type = hidden ? "text" : "password";
  btnToggleKey.textContent = hidden ? "🙈" : "👁";
});

// ── Save API key + provider ───────────────────────────────────────────────
btnSave.addEventListener("click", () => {
  const key      = apiKeyInput.value.trim();
  const provider = providerSelect.value;

  // Gemini keys start with "AIza", Groq with "gsk_", OpenAI with "sk-".
  // Mistral keys have no fixed prefix, so they only get the length check.
  // Use the Rust validator for OpenAI; do a simple length check for others
  if (!key) {
    showStatus(saveStatus, "Please enter an API key.", true);
    return;
  }

  if (provider === "openai") {
    const result = JSON.parse(validate_api_key(key));
    if (!result.valid) {
      showStatus(saveStatus, result.error, true);
      return;
    }
  } else if (key.length < 10) {
    showStatus(saveStatus, "Key looks too short — double-check it.", true);
    return;
  }

  chrome.storage.sync.set({ ai_provider: provider, api_key: key }, () => {
    showStatus(saveStatus, `✓ Saved. Using ${providerSelect.options[providerSelect.selectedIndex].text.split("—")[0].trim()}.`);
  });
});

// ── Save model ────────────────────────────────────────────────────────────
btnSaveModel.addEventListener("click", () => {
  const provider = providerSelect.value;
  const model    = getModelValue(provider);
  chrome.storage.sync.set({ ai_model: model }, () => {
    showStatus(modelStatus, `✓ Model saved.`);
  });
});

// ── Helper ────────────────────────────────────────────────────────────────
function showStatus(el, msg, isError = false) {
  el.textContent = msg;
  el.classList.toggle("error", isError);
  el.hidden = false;
  setTimeout(() => { el.hidden = true; }, 3500);
}
