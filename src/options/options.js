/**
 * options.js – Settings page logic.
 *
 * Thin browser-API glue only.  Validation logic lives in the Rust/WASM engine
 * via validate_api_key().
 */

import init, { validate_api_key } from "../wasm/fine_print_engine.js";

const apiKeyInput  = document.getElementById("api-key");
const btnToggleKey = document.getElementById("btn-toggle-key");
const btnSave      = document.getElementById("btn-save");
const saveStatus   = document.getElementById("save-status");

const modelSelect  = document.getElementById("model-select");
const btnSaveModel = document.getElementById("btn-save-model");
const modelStatus  = document.getElementById("model-status");

// ── Boot ──────────────────────────────────────────────────────────────────
(async () => {
  await init();

  // Load saved values
  chrome.storage.sync.get(["openai_api_key", "openai_model"], (data) => {
    if (data.openai_api_key) apiKeyInput.value = data.openai_api_key;
    if (data.openai_model)   modelSelect.value = data.openai_model;
  });
})();

// ── Toggle key visibility ─────────────────────────────────────────────────
btnToggleKey.addEventListener("click", () => {
  const hidden       = apiKeyInput.type === "password";
  apiKeyInput.type   = hidden ? "text" : "password";
  btnToggleKey.textContent = hidden ? "🙈" : "👁";
});

// ── Save API key — validation done in Rust ────────────────────────────────
btnSave.addEventListener("click", () => {
  const key        = apiKeyInput.value.trim();
  const validation = JSON.parse(validate_api_key(key)); // ← Rust

  if (!validation.valid) {
    showStatus(saveStatus, validation.error, true);
    return;
  }

  chrome.storage.sync.set({ openai_api_key: key }, () => {
    showStatus(saveStatus, "✓ API key saved.");
  });
});

// ── Save model ────────────────────────────────────────────────────────────
btnSaveModel.addEventListener("click", () => {
  const model = modelSelect.value;
  chrome.storage.sync.set({ openai_model: model }, () => {
    showStatus(modelStatus, `✓ Model set to ${model}.`);
  });
});

// ── Helper ────────────────────────────────────────────────────────────────
function showStatus(el, msg, isError = false) {
  el.textContent = msg;
  el.classList.toggle("error", isError);
  el.hidden = false;
  setTimeout(() => { el.hidden = true; }, 3000);
}
