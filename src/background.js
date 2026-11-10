/**
 * background.js – Service worker (Manifest V3)
 *
 * Responsibilities:
 *  - Open the side panel when the toolbar icon is clicked
 *  - Relay messages between content scripts and the side panel
 *  - Call the OpenAI API (avoids CORS issues from content scripts)
 */

// Open the side panel on toolbar icon click
chrome.action.onClicked.addListener((tab) => {
  chrome.sidePanel.open({ tabId: tab.id });
});

// -------------------------------------------------------------------------
// Message router
// -------------------------------------------------------------------------
chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  switch (message.type) {
    case "SUMMARIZE_PAGE":
      handleSummarize(message.payload, sendResponse);
      return true; // keep channel open for async response

    case "GET_API_KEY":
      chrome.storage.sync.get("openai_api_key", (data) => {
        sendResponse({ apiKey: data.openai_api_key || "" });
      });
      return true;

    default:
      break;
  }
});

// -------------------------------------------------------------------------
// Summarization via OpenAI Chat Completions
// -------------------------------------------------------------------------
async function handleSummarize({ promptText, system, user, apiKey }, sendResponse) {
  if (!apiKey) {
    sendResponse({ error: "No API key configured. Open the extension options to add one." });
    return;
  }

  // Read user-preferred model (default gpt-4o-mini)
  const { openai_model: model = "gpt-4o-mini" } = await chrome.storage.sync.get("openai_model");

  try {
    const response = await fetch("https://api.openai.com/v1/chat/completions", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${apiKey}`,
      },
      body: JSON.stringify({
        model,
        messages: [
          { role: "system", content: system },
          { role: "user",   content: user   },
        ],
        max_tokens: 1024,
        temperature: 0.3,
      }),
    });

    if (!response.ok) {
      const err = await response.json().catch(() => ({}));
      sendResponse({
        error: `OpenAI error ${response.status}: ${err?.error?.message || response.statusText}`,
      });
      return;
    }

    const data = await response.json();
    const summary = data.choices?.[0]?.message?.content ?? "";
    sendResponse({ summary });
  } catch (err) {
    sendResponse({ error: `Network error: ${err.message}` });
  }
}
