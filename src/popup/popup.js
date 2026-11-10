/**
 * popup.js – Toolbar popup logic.
 *
 * "Summarize this page" opens the side panel.
 * "Split-screen view"   opens the side panel AND injects the split overlay.
 */

const btnSummarize = document.getElementById("btn-summarize");
const btnSplit     = document.getElementById("btn-split");
const statusEl     = document.getElementById("status");
const linkOptions  = document.getElementById("link-options");

linkOptions.addEventListener("click", (e) => {
  e.preventDefault();
  chrome.runtime.openOptionsPage();
});

btnSummarize.addEventListener("click", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  await chrome.sidePanel.open({ tabId: tab.id });
  window.close();
});

btnSplit.addEventListener("click", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });

  setStatus("Opening split view…");

  // Open the side panel first so the iframe URL is ready
  await chrome.sidePanel.open({ tabId: tab.id });

  // Tell the content script to inject the split overlay
  chrome.tabs.sendMessage(tab.id, {
    type: "TOGGLE_SPLIT",
    payload: { sidepanelUrl: chrome.runtime.getURL("src/sidepanel/sidepanel.html") },
  });

  window.close();
});

function setStatus(msg) {
  statusEl.textContent = msg;
  statusEl.hidden = false;
}
