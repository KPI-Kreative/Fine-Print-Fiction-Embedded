/**
 * ui.js – UI helpers shared by the side panel and the full-page story overlay
 * (src/story/story.html): collapsible cards and read-aloud buttons.
 */

// ── Collapsible cards ─────────────────────────────────────────────────────
// Every `.section` card with a `.section-title` gets a toggle button in its
// title. Clicking it hides the rest of the card. Cards start open.
// Call again after rendering new HTML; already-enhanced cards are skipped.
let collapseId = 0;

export function makeCollapsible(root) {
  root.querySelectorAll(".section").forEach((section) => {
    const title = section.querySelector(":scope > .section-title");
    if (!title || section.dataset.collapsible) return;
    section.dataset.collapsible = "1";

    // Everything after the title goes into a body that can be hidden
    const body = document.createElement("div");
    body.className = "section-body";
    body.id = `section-body-${++collapseId}`;
    while (title.nextSibling) body.appendChild(title.nextSibling);
    section.appendChild(body);

    // Title text moves into the toggle; a 🔊 button stays outside it
    // (buttons can't be nested)
    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.className = "section-toggle";
    toggle.setAttribute("aria-expanded", "true");
    toggle.setAttribute("aria-controls", body.id);
    const chevron = document.createElement("span");
    chevron.className = "section-chevron";
    chevron.setAttribute("aria-hidden", "true");
    chevron.textContent = "▾";
    const label = document.createElement("span");
    label.className = "section-label";
    for (const node of [...title.childNodes]) {
      const isButton = node instanceof Element && node.matches(".speak-btn, .copy-btn");
      if (!isButton) label.appendChild(node);
    }
    toggle.append(chevron, label);
    title.prepend(toggle);

    toggle.addEventListener("click", () => {
      const open = toggle.getAttribute("aria-expanded") !== "true";
      toggle.setAttribute("aria-expanded", String(open));
      body.hidden = !open;
      section.classList.toggle("collapsed", !open);
    });
  });
}

// ── Read aloud (browser text-to-speech) ───────────────────────────────────
// Uses the Web Speech API: free, no permissions, and the text stays on the
// user's device. Buttons are hidden if the browser has no speech support.
const tts = "speechSynthesis" in window ? window.speechSynthesis : null;
let speakingBtn = null;
let speakToken  = 0;   // bumps on every start/stop so stale speech events are ignored

function setSpeakState(btn, speaking) {
  btn.textContent = speaking ? "⏹" : "🔊";
  btn.setAttribute("aria-pressed", String(speaking));
  btn.setAttribute("aria-label", speaking ? "Stop reading" : btn.dataset.label);
  btn.title = speaking ? "Stop reading" : btn.dataset.label;
}

export function stopSpeaking() {
  speakToken++;
  tts?.cancel();
  if (speakingBtn) setSpeakState(speakingBtn, false);
  speakingBtn = null;
}

// Stop only if the button being read sits inside `container`
export function stopSpeakingIn(container) {
  if (speakingBtn && container.contains(speakingBtn)) stopSpeaking();
}

// Emoji would be read out by name ("pushpin"), so drop them
function cleanForSpeech(text) {
  return text.replace(/\p{Extended_Pictographic}|\uFE0F/gu, "").trim();
}

// Chrome stops long utterances after about 15 seconds, so speak the text
// in sentence-sized pieces.
function chunkText(text, max = 220) {
  const parts  = text.match(/[^.!?\n]+[.!?]*\s*|\n+/g) ?? [text];
  const chunks = [];
  let cur = "";
  for (const part of parts) {
    if (cur && (cur + part).length > max) { chunks.push(cur.trim()); cur = ""; }
    cur += part;
  }
  if (cur.trim()) chunks.push(cur.trim());
  return chunks.filter(Boolean);
}

function speak(btn, text) {
  stopSpeaking();
  const chunks = chunkText(cleanForSpeech(text));
  if (!chunks.length) return;

  const token = ++speakToken;
  const done  = () => {
    if (token !== speakToken) return;
    setSpeakState(btn, false);
    speakingBtn = null;
  };

  speakingBtn = btn;
  setSpeakState(btn, true);
  chunks.forEach((chunk, i) => {
    const u = new SpeechSynthesisUtterance(chunk);
    u.lang = document.documentElement.lang || "en";
    u.onerror = done;
    if (i === chunks.length - 1) u.onend = done;
    tts.speak(u);
  });
}

// Prepend a 🔊 toggle button to `parent`. `getText` is read at click time.
export function addSpeakButton(parent, label, getText) {
  if (!tts) return;
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "speak-btn";
  btn.dataset.label = label;
  setSpeakState(btn, false);
  btn.addEventListener("click", () => {
    if (speakingBtn === btn) stopSpeaking();
    else speak(btn, getText());
  });
  parent.prepend(btn);
}

// One button per chapter: heading, story, then the real point
export function addStorySpeakButtons(root) {
  root.querySelectorAll(".story-chapter").forEach((chapter, i) => {
    const heading = chapter.querySelector(".chapter-heading");
    if (!heading) return;
    addSpeakButton(heading, `Read chapter ${i + 1} aloud`, () => {
      // Heading text without the "Chapter N" label or the button itself
      const copy = heading.cloneNode(true);
      copy.querySelectorAll(".chapter-num, .speak-btn").forEach((el) => el.remove());
      const title = copy.textContent.trim();
      const story = chapter.querySelector(".chapter-text")?.innerText ?? "";
      const point = chapter.querySelector(".real-point p")?.innerText ?? "";
      return [
        `Chapter ${i + 1}. ${title}`,
        story,
        point ? `The real point. ${point}` : "",
      ].join("\n");
    });
  });
}

// Stop reading when the page closes or navigates away
window.addEventListener("pagehide", () => tts?.cancel());
