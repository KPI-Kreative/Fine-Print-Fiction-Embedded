/**
 * story.js – Full-page retelling overlay.
 *
 * content.js places this page in an iframe covering the website. The side
 * panel saves the rendered story (already escaped by the Rust engine) in
 * extension storage under STORY_KEY before asking for the overlay.
 */

import {
  makeCollapsible, addStorySpeakButtons, stopSpeaking, setupTextSize,
} from "../sidepanel/ui.js";

const STORY_KEY = "fpf_story";
// storage.session keeps the story out of disk storage; older Firefox lacks it
const store = chrome.storage.session ?? chrome.storage.local;

const backdrop = document.getElementById("backdrop");
const output   = document.getElementById("story-output");
const titleEl  = document.getElementById("story-title");
const btnClose = document.getElementById("btn-close");

// On PDFs and browser pages the side panel opens this page as its own
// window instead of an iframe over the website
const isOwnWindow = window.top === window;
document.documentElement.classList.toggle("own-window", isOwnWindow);

function close() {
  stopSpeaking();
  if (isOwnWindow) {
    window.close();
    return;
  }
  // content.js removes the overlay; it only accepts this from our extension
  window.parent.postMessage({ type: "FPF_CLOSE_STORY" }, "*");
}

btnClose.addEventListener("click", close);
backdrop.addEventListener("click", (e) => { if (e.target === backdrop) close(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); });

// A− / A+ share the side panel's saved text size, in both directions
setupTextSize(
  document.getElementById("btn-text-smaller"),
  document.getElementById("btn-text-larger"),
);

const { [STORY_KEY]: story } = await store.get(STORY_KEY);
if (story?.html) {
  titleEl.textContent = story.title || "Retelling";
  output.innerHTML = story.html;
  addStorySpeakButtons(output);
  makeCollapsible(output);
} else {
  output.textContent = "The retelling is no longer available. Run Retell again from the side panel.";
}
btnClose.focus();
