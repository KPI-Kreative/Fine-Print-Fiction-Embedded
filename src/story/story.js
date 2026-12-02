/**
 * story.js – Full-page retelling overlay.
 *
 * content.js places this page in an iframe covering the website. The side
 * panel saves the rendered story (already escaped by the Rust engine) in
 * extension storage under STORY_KEY before asking for the overlay.
 */

import { makeCollapsible, addStorySpeakButtons, stopSpeaking } from "../sidepanel/ui.js";

const STORY_KEY = "fpf_story";
// storage.session keeps the story out of disk storage; older Firefox lacks it
const store = chrome.storage.session ?? chrome.storage.local;

const backdrop = document.getElementById("backdrop");
const output   = document.getElementById("story-output");
const titleEl  = document.getElementById("story-title");
const btnClose = document.getElementById("btn-close");

function close() {
  stopSpeaking();
  // content.js removes the overlay; it only accepts this from our extension
  window.parent.postMessage({ type: "FPF_CLOSE_STORY" }, "*");
}

btnClose.addEventListener("click", close);
backdrop.addEventListener("click", (e) => { if (e.target === backdrop) close(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); });

// Match the text size chosen in the side panel
const { text_scale } = await chrome.storage.local.get("text_scale");
if (text_scale > 0) document.documentElement.style.setProperty("--text-scale", text_scale);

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
