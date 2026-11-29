/**
 * popup.js – Toolbar popup logic.
 *
 * No ES module imports — compatible with both Chromium and Firefox.
 * Browser compat logic is inlined here.
 */

// ── Browser compat (inlined) ──────────────────────────────────────────────

function panelStrategy() {
  if (typeof chrome !== "undefined" && chrome.sidePanel?.open) return "sidePanel";
  if (typeof browser !== "undefined" && browser.sidebarAction?.open) return "sidebarAction";
  return "overlay";
}

async function openPanel(tabId) {
  const strategy = panelStrategy();

  if (strategy === "sidePanel") {
    await chrome.sidePanel.open({ tabId });
    return;
  }

  if (strategy === "sidebarAction") {
    await browser.sidebarAction.open();
    return;
  }

  // Overlay fallback
  const panelUrl = chrome.runtime.getURL("src/sidepanel/sidepanel.html");
  chrome.tabs.sendMessage(tabId, {
    type: "TOGGLE_SPLIT",
    payload: { sidepanelUrl: panelUrl },
  });
}

// ── Adapt UI to the current browser ──────────────────────────────────────

const btnSummarize = document.getElementById("btn-summarize");
const btnSplit     = document.getElementById("btn-split");
const linkOptions  = document.getElementById("link-options");

const strategy = panelStrategy();

if (strategy === "sidebarAction") {
  // Firefox — sidebar is toggled from the browser UI, rename for clarity
  btnSummarize.textContent = "✨ Open summary sidebar";
}

if (strategy === "overlay") {
  // Safari / fallback — split-screen IS the only mode, hide redundant button
  btnSummarize.textContent = "✨ Summarize (split view)";
  btnSplit.hidden = true;
}

// ── Settings link ─────────────────────────────────────────────────────────
linkOptions.addEventListener("click", (e) => {
  e.preventDefault();
  chrome.runtime.openOptionsPage();
});

// ── Summarize button ──────────────────────────────────────────────────────
const statusEl = document.getElementById("status");

function showStatus(msg) {
  statusEl.textContent = msg;
  statusEl.hidden = false;
}

btnSummarize.addEventListener("click", async () => {
  try {
    // Ask the side panel to start summarizing as soon as it is open.
    // The panel reads this flag on load, or via storage.onChanged if already open.
    await chrome.storage.local.set({ auto_summarize: Date.now() });

    if (strategy === "sidebarAction") {
      // Firefox only allows sidebarAction.open() close to the user's click.
      await browser.sidebarAction.open();
    } else {
      const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
      await openPanel(tab.id);
    }
    window.close();
  } catch (e) {
    showStatus(`Could not open the panel: ${e?.message ?? e}`);
  }
});

// ── Split-screen button ───────────────────────────────────────────────────
btnSplit.addEventListener("click", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });

  // Chromium's native side panel already sits beside the page on the right,
  // so it is the split view. Injecting the overlay as well showed the panel twice.
  // Firefox uses its sidebar; other browsers get the overlay from openPanel().
  await openPanel(tab.id);

  window.close();
});
