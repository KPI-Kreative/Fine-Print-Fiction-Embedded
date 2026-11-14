/**
 * offscreen.js – Runs in a hidden offscreen document.
 *
 * Purpose: PDF.js requires dynamic import() and a module context, both of
 * which are banned in service workers. This page provides that context.
 * The background service worker creates this document on demand, sends it
 * a PDF URL, and receives the extracted text back via chrome.runtime.onMessage.
 */

import { getDocument, GlobalWorkerOptions } from "../lib/pdf.min.mjs";

// Point PDF.js worker at our local bundled copy
GlobalWorkerOptions.workerSrc = chrome.runtime.getURL("src/lib/pdf.worker.min.mjs");

// Listen for extraction requests from the background service worker
chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message.type === "EXTRACT_PDF_OFFSCREEN") {
    extractPdf(message.payload.url).then(sendResponse);
    return true; // keep channel open for async response
  }
});

async function extractPdf(pdfUrl) {
  try {
    const res    = await fetch(pdfUrl);
    if (!res.ok) throw new Error(`HTTP ${res.status} fetching PDF`);
    const buffer = await res.arrayBuffer();

    const pdf    = await getDocument({ data: buffer }).promise;
    const parts  = [];

    for (let i = 1; i <= pdf.numPages; i++) {
      const page    = await pdf.getPage(i);
      const content = await page.getTextContent();
      // Join text items; add space between items, newline between pages
      const text = content.items.map(item => item.str).join(" ");
      parts.push(text);
    }

    return { text: parts.join("\n\n"), pageCount: pdf.numPages };
  } catch (err) {
    return { error: err.message };
  }
}
