/**
 * browser.js – Cross-browser compatibility layer.
 *
 * The Side Panel API (chrome.sidePanel) only exists in Chromium browsers.
 * Firefox uses its own sidebarAction API. Safari has neither.
 *
 * This module detects which strategy is available at runtime and exposes
 * a single openPanel() function that all other JS files call.
 *
 * Strategy table:
 *   "sidePanel"     → Chrome, Edge, Brave  (chrome.sidePanel.open)
 *   "sidebarAction" → Firefox              (browser.sidebarAction.open)
 *   "overlay"       → Safari + fallback    (inject split-screen iframe into page)
 */

/**
 * Detect which panel strategy is available in the current browser.
 * @returns {"sidePanel"|"sidebarAction"|"overlay"}
 */
export function panelStrategy() {
  if (typeof chrome !== "undefined" && chrome.sidePanel?.open) {
    return "sidePanel";
  }
  // Firefox exposes `browser` as a global in background scripts
  if (typeof browser !== "undefined" && browser.sidebarAction?.open) {
    return "sidebarAction";
  }
  // Safari, old browsers, or anything else — use the overlay iframe
  return "overlay";
}

/**
 * Open the Fine Print Fiction summary panel using the best available strategy.
 *
 * @param {number} tabId  - ID of the active tab
 */
export async function openPanel(tabId) {
  const strategy = panelStrategy();

  if (strategy === "sidePanel") {
    // Chromium: open the native side panel
    await chrome.sidePanel.open({ tabId });
    return;
  }

  if (strategy === "sidebarAction") {
    // Firefox: open the browser sidebar
    // sidebarAction.open() is not available in content scripts — must be called
    // from background or popup context, which is always where we call openPanel().
    await browser.sidebarAction.open();
    return;
  }

  // Overlay fallback (Safari, unsupported browsers):
  // Ask the content script to inject the split-screen iframe directly into the page.
  const panelUrl = chrome.runtime.getURL("src/sidepanel/sidepanel.html");
  try {
    await sendTabMessage(tabId, {
      type: "TOGGLE_SPLIT",
      payload: { sidepanelUrl: panelUrl },
    });
  } catch {
    // Content script not ready yet — open in a new tab as a last resort
    await chrome.tabs.create({ url: panelUrl });
  }
}

/**
 * Returns true when running inside Firefox.
 */
export function isFirefox() {
  return panelStrategy() === "sidebarAction";
}

/**
 * Returns true when the Chromium Side Panel API is available.
 */
export function hasSidePanel() {
  return panelStrategy() === "sidePanel";
}

// ── Internal helper ───────────────────────────────────────────────────────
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
