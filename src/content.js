/**
 * content.js – Content script injected into every page.
 *
 * This file is intentionally thin: all logic (HTML parsing, link extraction,
 * text cleaning) lives in the Rust/WASM engine.  This script only does what
 * only JavaScript can do: read the live DOM and manage the overlay element.
 */

// ── Message listener ──────────────────────────────────────────────────────
chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {

  if (message.type === "EXTRACT_CONTENT") {
    // Hand the raw HTML to Rust for parsing — no JS logic here.
    sendResponse({
      html:      document.documentElement.outerHTML,
      pageUrl:   window.location.href,
      pageTitle: document.title,
    });
  }

  if (message.type === "TOGGLE_SPLIT") {
    toggleSplitScreen(message.payload?.sidepanelUrl);
    sendResponse({ ok: true });
  }

  return false;
});

// ── Split-screen overlay ──────────────────────────────────────────────────
const OVERLAY_ID = "fpf-split-overlay";
const EXTENSION_ORIGIN = new URL(chrome.runtime.getURL("")).origin;

function closeSplitScreen() {
  document.getElementById(OVERLAY_ID)?.remove();
  document.body.style.marginLeft = "";
}

// The panel's ✕ button (inside the overlay iframe) posts this message.
// Only accept it from our own extension's pages.
window.addEventListener("message", (event) => {
  if (event.origin !== EXTENSION_ORIGIN) return;
  if (event.data?.type === "FPF_CLOSE_OVERLAY") closeSplitScreen();
});

function toggleSplitScreen(sidepanelUrl) {
  const existing = document.getElementById(OVERLAY_ID);
  if (existing) {
    closeSplitScreen();
    return;
  }

  document.body.style.transition = "margin-left 0.3s ease";
  document.body.style.marginLeft = "40vw";

  const overlay = document.createElement("div");
  overlay.id = OVERLAY_ID;
  overlay.style.cssText = [
    "position:fixed", "top:0", "left:0", "width:40vw", "height:100vh",
    "z-index:2147483647", "background:#fff",
    "box-shadow:4px 0 16px rgba(0,0,0,0.18)",
    "border-right:2px solid #e5e7eb",
    "overflow:hidden", "display:flex", "flex-direction:column",
  ].join(";");

  const header = document.createElement("div");
  header.style.cssText = [
    "display:flex", "align-items:center", "justify-content:space-between",
    "padding:10px 14px", "background:#1a1a2e", "color:#fff",
    "font-family:system-ui,sans-serif", "font-size:14px",
    "font-weight:600", "flex-shrink:0",
  ].join(";");
  // Safe: only static strings, no user content
  header.innerHTML =
    '<span>📖 Fine Print Fiction</span>' +
    '<button id="fpf-close-btn" style="background:none;border:none;color:#fff;' +
    'font-size:18px;cursor:pointer;line-height:1;" title="Close">✕</button>';

  const iframe = document.createElement("iframe");
  iframe.src = sidepanelUrl || chrome.runtime.getURL("src/sidepanel/sidepanel.html");
  iframe.style.cssText = "flex:1;border:none;width:100%;";

  overlay.appendChild(header);
  overlay.appendChild(iframe);
  document.documentElement.appendChild(overlay);

  document.getElementById("fpf-close-btn").addEventListener("click", closeSplitScreen);
}
