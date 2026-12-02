/**
 * content.js – Content script injected into every page.
 *
 * This file is intentionally thin: all logic (HTML parsing, link extraction,
 * text cleaning) lives in the Rust/WASM engine.  This script only does what
 * only JavaScript can do: read the live DOM and manage the overlay element.
 */

// Wrapped in a function so the side panel can inject this file again (after the
// extension is reloaded, already-open tabs lose their copy) without
// "already declared" errors from the top-level constants.
(() => {

// PDFs shown inside the page (<iframe>, <embed>, <object>). Reads the live
// `src`, so it also sees viewers whose PDF is chosen by the page's script.
function findEmbeddedPdfs() {
  const urls = [];
  for (const el of document.querySelectorAll("iframe[src], embed[src], object[data]")) {
    const raw = el.tagName === "OBJECT" ? el.data : el.src;
    try {
      const url = new URL(raw, location.href);
      const isPdf = url.pathname.toLowerCase().endsWith(".pdf") ||
                    (el.getAttribute("type") || "").toLowerCase() === "application/pdf";
      if (isPdf && !urls.includes(url.href)) urls.push(url.href);
    } catch { /* ignore unparseable src */ }
  }
  return urls;
}

// ── Message listener ──────────────────────────────────────────────────────
chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {

  if (message.type === "EXTRACT_CONTENT") {
    // Hand the raw HTML to Rust for parsing — no JS logic here.
    sendResponse({
      html:         document.documentElement.outerHTML,
      pageUrl:      window.location.href,
      pageTitle:    document.title,
      embeddedPdfs: findEmbeddedPdfs(),
    });
  }

  if (message.type === "SHOW_STORY") {
    showStoryOverlay();
    sendResponse({ ok: true });
  }

  if (message.type === "HIDE_STORY") {
    closeStoryOverlay();
    sendResponse({ ok: true });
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
  document.body.style.marginRight = "";
}

// The panel's ✕ button (inside the overlay iframe) posts this message.
// Only accept it from our own extension's pages.
window.addEventListener("message", (event) => {
  if (event.origin !== EXTENSION_ORIGIN) return;
  if (event.data?.type === "FPF_CLOSE_OVERLAY") closeSplitScreen();
  if (event.data?.type === "FPF_CLOSE_STORY")   closeStoryOverlay();
});

// ── Full-page story overlay ───────────────────────────────────────────────
// An iframe covering the whole page, showing src/story/story.html. That page
// draws the dimmed backdrop and the story card itself.
const STORY_OVERLAY_ID = "fpf-story-overlay";
let savedOverflow = null;

function showStoryOverlay() {
  closeStoryOverlay(); // replace any previous story

  const iframe = document.createElement("iframe");
  iframe.id = STORY_OVERLAY_ID;
  iframe.src = chrome.runtime.getURL("src/story/story.html");
  iframe.title = "Fine Print Fiction retelling";
  iframe.style.cssText = [
    "position:fixed", "inset:0", "width:100vw", "height:100vh",
    "border:none", "margin:0", "padding:0",
    "z-index:2147483647", "background:transparent", "color-scheme:normal",
  ].join(";");
  // Move keyboard focus into the overlay so Esc and Tab work right away
  iframe.addEventListener("load", () => iframe.focus());

  // Stop the page behind from scrolling while the story is open
  savedOverflow = document.documentElement.style.overflow;
  document.documentElement.style.overflow = "hidden";
  document.documentElement.appendChild(iframe);
}

function closeStoryOverlay() {
  const existing = document.getElementById(STORY_OVERLAY_ID);
  if (!existing) return;
  existing.remove();
  document.documentElement.style.overflow = savedOverflow ?? "";
  savedOverflow = null;
}

function toggleSplitScreen(sidepanelUrl) {
  const existing = document.getElementById(OVERLAY_ID);
  if (existing) {
    closeSplitScreen();
    return;
  }

  // Docked on the right, matching the native side panel in Chromium
  document.body.style.transition = "margin-right 0.3s ease";
  document.body.style.marginRight = "40vw";

  const overlay = document.createElement("div");
  overlay.id = OVERLAY_ID;
  overlay.style.cssText = [
    "position:fixed", "top:0", "right:0", "width:40vw", "height:100vh",
    "z-index:2147483647", "background:#fff",
    "box-shadow:-4px 0 16px rgba(0,0,0,0.18)",
    "border-left:2px solid #e5e7eb",
    "overflow:hidden", "display:flex", "flex-direction:column",
  ].join(";");

  // No separate header: the panel has its own title bar, and its ✕ button
  // closes this overlay via the FPF_CLOSE_OVERLAY message above.
  const iframe = document.createElement("iframe");
  iframe.src = sidepanelUrl || chrome.runtime.getURL("src/sidepanel/sidepanel.html");
  iframe.title = "Fine Print Fiction";
  iframe.style.cssText = "flex:1;border:none;width:100%;";

  overlay.appendChild(iframe);
  document.documentElement.appendChild(overlay);
}

})();
