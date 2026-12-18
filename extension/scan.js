"use strict";

// Runs in the extension's isolated world and reads URLs already exposed by
// the current page. It makes no requests and reads no browsing credentials.
globalThis.auraScan = (mode) => {
  const found = new Set();
  const media = /\.(mp4|m4v|mov|webm|ogv|mkv|mp3|m4a|wav|flac|ogg|opus|aac|m3u8|mpd)$/i;
  const image = /\.(png|jpe?g|avif|webp|gif|svg|bmp|ico|tiff?)$/i;
  function offer(raw, known = null) {
    if (typeof raw !== "string" || !raw || raw.length > 8192 || found.size >= 500) return;
    try {
      const u = new URL(raw, document.baseURI);
      if (
        !/^https?:$/.test(u.protocol) ||
        u.username ||
        u.password ||
        /(^|\.)googlevideo\.com$/i.test(u.hostname)
      )
        return;
      if (mode === "media" && known !== "media" && !media.test(u.pathname)) return;
      if (mode === "images" && known !== "images" && !image.test(u.pathname)) return;
      u.hash = "";
      found.add(u.href);
    } catch {}
  }

  if (mode !== "images") {
    for (const node of document.querySelectorAll("video,audio,video source,audio source")) {
      offer(node.currentSrc || node.src, "media");
      if (found.size >= 500) return [...found];
    }
  }
  if (mode !== "media") {
    for (const node of document.images) {
      offer(node.currentSrc || node.getAttribute("data-src") || node.src, "images");
      if (found.size >= 500) return [...found];
    }
  }
  const tags =
    mode === "images"
      ? 'meta[property="og:image"],link[as="image"]'
      : mode === "media"
        ? 'meta[property="og:video"],meta[property="og:video:url"],meta[property="og:audio"],link[as="video"],link[as="audio"]'
        : "";
  if (tags) {
    for (const tag of document.querySelectorAll(tags)) offer(tag.content || tag.href, mode);
    for (const resource of performance.getEntriesByType("resource")) {
      if (mode === "images" && !["img", "css"].includes(resource.initiatorType)) continue;
      offer(resource.name, mode === "images" && resource.initiatorType === "img" ? "images" : null);
      if (found.size >= 500) return [...found];
    }
  }
  for (const link of document.querySelectorAll("a[href]")) {
    offer(link.href);
    if (found.size >= 500) break;
  }
  return [...found];
};
