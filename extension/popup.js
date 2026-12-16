"use strict";
const api = globalThis.browser || chrome;
const host = "com.internet_aura.manager";
const $ = (id) => document.getElementById(id);
const chosen = new Set();
let links = [];
let filterMedia = false;
function youtubeVideo(raw) {
  try {
    const url = new URL(raw);
    if (!/^https?:$/.test(url.protocol) || url.username || url.password || url.port) return "";
    const path = url.pathname.split("/");
    const id = /^(www\.)?youtu\.be$/.test(url.hostname)
      ? path[1]
      : /^(?:(www|m|music)\.)?youtube\.com$|^(www\.)?youtube-nocookie\.com$/.test(url.hostname)
        ? path[1] === "watch"
          ? url.searchParams.get("v")
          : ["shorts", "embed", "v", "live"].includes(path[1])
            ? path[2]
            : ""
        : "";
    return /^[\w-]{11}$/.test(id || "") ? "https://www.youtube.com/watch?v=" + id : "";
  } catch {
    return "";
  }
}
// Executed in the selected tab only after a user clicks Find media or Page links.
// Sources are URLs exposed by that page. Never request cookies or request headers.
function pageLinks(onlyMedia) {
  const found = new Set();
  function offer(raw, fromPlayer = false) {
    if (!raw || typeof raw !== "string" || raw.length > 8192 || found.size >= 500) return;
    try {
      const url = new URL(raw, document.baseURI);
      if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) return;
      if (/(^|\.)googlevideo\.com$/i.test(url.hostname)) return;
      const media = /\.(mp4|m4v|mov|webm|ogv|mkv|mp3|m4a|wav|flac|ogg|opus|aac|m3u8)$/i.test(url.pathname);
      if (onlyMedia && !media && !fromPlayer) return;
      url.hash = "";
      found.add(url.href);
    } catch {}
  }
  for (const node of document.querySelectorAll("video,audio,video source,audio source")) {
    offer(node.currentSrc, true);
    offer(node.src, true);
  }
  if (onlyMedia) {
    for (const tag of document.querySelectorAll(
      'meta[property="og:video"],meta[property="og:video:url"],meta[property="og:audio"],meta[property="og:audio:url"],link[as="video"],link[as="audio"]',
    )) {
      offer(tag.content || tag.href);
    }
    // Includes .m3u8 URLs that a player loaded behind a blob: video element.
    for (const entry of performance.getEntriesByType("resource")) offer(entry.name);
  }
  for (const node of document.querySelectorAll(
    onlyMedia ? "a[href]" : "a[href],img[src],picture source[src]",
  )) {
    offer(node.href || node.currentSrc || node.src);
    if (found.size === 500) break;
  }
  return [...found];
}
function status(text, ok = false) {
  $("status").hidden = !text;
  $("status").textContent = text;
  $("status").className = ok ? "good" : "bad";
}
function showLinks() {
  const term = $("search").value.trim().toLowerCase();
  const visible = links.filter((link) => link.toLowerCase().includes(term));
  $("total").textContent = chosen.size + " selected · " + visible.length + " shown";
  $("select").checked = visible.length > 0 && visible.every((v) => chosen.has(v));
  $("select").onchange = () => {
    for (const link of visible) $("select").checked ? chosen.add(link) : chosen.delete(link);
    showLinks();
  };
  const rows = visible.map((link) => {
    const row = document.createElement("label");
    const check = document.createElement("input");
    check.type = "checkbox";
    check.checked = chosen.has(link);
    check.onchange = () => {
      check.checked ? chosen.add(link) : chosen.delete(link);
      showLinks();
    };
    let desc = document.createElement("span");
    const url = new URL(link);
    desc.textContent = youtubeVideo(link)
      ? "YouTube video · " + url.searchParams.get("v")
      : (url.pathname.split("/").pop() || url.hostname) + " · " + url.hostname;
    desc.title = url.origin + url.pathname;
    row.append(check);
    if (filterMedia) {
      const tag = document.createElement("b");
      const ext = url.pathname.match(/\.([a-z0-9]{2,5})$/i)?.[1].toUpperCase();
      tag.textContent = youtubeVideo(link) ? "MP4" : ext === "M3U8" ? "HLS" : ext || "Media";
      row.append(tag);
    }
    row.append(desc);
    return row;
  });
  $("results").replaceChildren(...rows);
}
function selectPanel(id) {
  for (const b of document.querySelectorAll(".tools button")) b.classList.toggle("selected", b.id === id);
  $("archive").hidden = id !== "offline";
  $("picker").hidden = true;
  $("search").value = "";
  chosen.clear();
  links = [];
  status("");
}
async function scan(onlyMedia) {
  const id = onlyMedia ? "media" : "scan";
  selectPanel(id);
  filterMedia = onlyMedia;
  try {
    const [tab] = await api.tabs.query({ active: true, currentWindow: true });
    const video = onlyMedia && youtubeVideo(tab.url);
    const [page] = video
      ? [{ result: [video] }]
      : await api.scripting.executeScript({
          target: { tabId: tab.id },
          func: pageLinks,
          args: [onlyMedia],
        });
    if (!$(id).classList.contains("selected")) return;
    links = page.result;
    chosen.clear();
    $("picker").hidden = false;
    showLinks();
    status(
      links.length
        ? ""
        : onlyMedia
          ? "No direct media found. Try playing it first. Protected streams are unsupported."
          : "No direct links on this page.",
    );
  } catch {
    status("Open a regular webpage to choose links.");
  }
}
$("scan").onclick = () => scan(false);
$("media").onclick = () => scan(true);
$("offline").onclick = () => selectPanel("offline");
$("save").onclick = async () => {
  $("save").disabled = true;
  try {
    const [tab] = await api.tabs.query({ active: true, currentWindow: true });
    if (!/^https?:\/\//.test(tab?.url || "")) throw Error("Open an HTTP or HTTPS page first.");
    const reply = await api.runtime.sendNativeMessage(host, {
      action: "add",
      urls: [tab.url],
      kind: $("site").checked ? "site" : "page",
    });
    if (!reply?.ok) throw Error(reply?.error || "Unable to save this page.");
    status("Offline ZIP added to the queue.", true);
  } catch (e) {
    status(e.message);
  } finally {
    $("save").disabled = false;
  }
};
$("search").oninput = showLinks;
$("auto").onchange = () => api.storage.local.set({ automatic: $("auto").checked });
$("showVideo").onchange = () => api.storage.local.set({ showVideo: $("showVideo").checked });
let probed = "";
$("formats").onclick = async () => {
  const button = $("formats");
  button.disabled = true;
  button.textContent = "Checking…";
  try {
    const [tab] = await api.tabs.query({ active: true, currentWindow: true });
    const url = youtubeVideo(tab.url) || tab.url;
    const reply = await api.runtime.sendNativeMessage(host, { action: "qualities", url });
    if (!reply?.ok) throw Error(reply?.error || "No resolutions found.");
    probed = url;
    $("quality").replaceChildren(new Option("Best", "0"));
    for (const { value, width, height, fps, hdr, bytes } of reply.levels) {
      const option = new Option(value + "p", value);
      option.title = [
        width + " × " + height,
        fps && fps + " fps",
        hdr,
        bytes && "~" + (bytes / 1048576).toFixed(1) + " MiB",
      ]
        .filter(Boolean)
        .join(" · ");
      option.textContent = [
        value + "p",
        fps && fps + " fps",
        hdr,
        bytes && "~" + (bytes / 1048576).toFixed(1) + " MiB",
      ]
        .filter(Boolean)
        .join(" · ");
      $("quality").append(option);
    }
    button.textContent = "Refresh";
    status(
      (reply.levels.length || "No") +
        " resolutions · Best is " +
        (reply.levels[0]?.width || "—") +
        " × " +
        (reply.levels[0]?.height || "—"),
      true,
    );
  } catch (e) {
    status(e.message);
    button.textContent = "Try again";
  } finally {
    button.disabled = false;
  }
};
$("saveVideo").onclick = async () => {
  $("saveVideo").disabled = true;
  try {
    const [tab] = await api.tabs.query({ active: true, currentWindow: true });
    const url = youtubeVideo(tab.url) || tab.url;
    if (!/^https?:\/\//i.test(url)) throw Error("Open a public video page first.");
    if (probed && probed !== url) throw Error("Page changed. Check quality again.");
    const res = await api.runtime.sendNativeMessage(host, {
      action: "add",
      urls: [url],
      kind: "video",
      quality: Number($("quality").value),
    });
    if (!res?.ok) throw Error(res?.error || "Could not add this video.");
    status("Video added to Internet Aura Manager.", true);
  } catch (e) {
    status(e.message);
  } finally {
    $("saveVideo").disabled = false;
  }
};
$("queue").onclick = async () => {
  const urls = [
    ...new Set([
      ...$("links")
        .value.split(/\r?\n/)
        .map((v) => v.trim())
        .filter(Boolean),
      ...chosen,
    ]),
  ];
  if (!urls.length || urls.length > 500) return status("Choose 1–500 direct links.");
  $("queue").disabled = true;
  try {
    const res = await api.runtime.sendNativeMessage(host, {
      action: "add",
      urls,
      quality: Number($("quality").value),
    });
    if (!res?.ok) throw Error(res?.error || "Could not add downloads.");
    selectPanel("");
    status(urls.length === 1 ? "Link sent." : urls.length + " links sent.", true);
    $("links").value = "";
    $("picker").hidden = true;
  } catch (e) {
    status(e.message);
  } finally {
    $("queue").disabled = false;
  }
};
(async () => {
  const prefs = await api.storage.local.get(["automatic", "lastError", "showVideo"]);
  $("showVideo").checked = prefs.showVideo !== false;
  const [tab] = await api.tabs.query({ active: true, currentWindow: true });
  $("youtube").hidden = !/^https?:\/\//i.test(tab?.url || "");
  $("auto").checked = !!prefs.automatic;
  if (prefs.lastError) {
    status(prefs.lastError);
    await api.storage.local.remove("lastError");
    await api.action.setBadgeText({ text: "" });
  }
  try {
    const reply = await api.runtime.sendNativeMessage(host, { action: "ping" });
    if (!reply?.ok) throw Error();
    $("bridge").textContent = "Connected";
    $("bridge").className = "good";
  } catch {
    $("bridge").textContent = "Not connected";
    $("bridge").className = "bad";
    status("In the app, open Browser extension and enable or refresh the bridge.");
  }
})();
