"use strict";
const $ = (id) => document.getElementById(id);
const send = (action, data = {}) => window.ipc.postMessage(JSON.stringify({ action, ...data }));
const desktop = (command, text) => send("desktop", { command, text });
const esc = (s) =>
  String(s ?? "").replace(
    /[&<>"']/g,
    (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c],
  );
const icon = (name) => '<svg class="icon" aria-hidden="true"><use href="#i-' + name + '"/></svg>';
const btn = (cmd, text, image, cls = "secondary", extra = "") =>
  '<button type="button" class="' +
  cls +
  '" data-cmd="' +
  cmd +
  '" ' +
  extra +
  ">" +
  (image ? icon(image) : "") +
  text +
  "</button>";
const square = (cmd, image, title) =>
  btn(cmd, "", image, "square", 'aria-label="' + title + '" title="' + title + '"');
document.querySelectorAll("[data-icon]").forEach((i) => (i.outerHTML = icon(i.dataset.icon)));
const statuses = {
  all: ["All downloads", "inbox"],
  downloading: ["Downloading", "arrow-down-to-line"],
  queued: ["Queued", "clock"],
  paused: ["Paused", "circle-pause"],
  complete: ["Completed", "circle-check"],
  failed: ["Failed", "circle-exclamation-point"],
};
const types = {
  video: ["Videos", "film", "m4v mp4 mkv webm avi mov wmv mpeg mpg flv ts"],
  audio: ["Audio", "headphones", "mp3 wav aac m4a flac ogg opus wma"],
  images: ["Images", "image", "png webp jpg jpeg gif bmp svg avif heic ico tiff"],
  docs: ["Documents", "file-text", "pdf doc docx xls xlsx ppt pptx md txt rtf epub csv odt"],
  archives: ["Archives", "archive", "zip tar rar gz bz2 7z tgz xz zst cab"],
  programs: ["Programs", "app-window", "exe msi msix apk deb dmg appx iso pkg"],
  other: ["Other", "file", ""],
};
const filters = { ...statuses, ...types };
const category = (name) =>
  Object.keys(types).find((k) => types[k][2].split(" ").includes(name.split(".").pop().toLowerCase())) ||
  "other";
const orders = ["Newest first", "Oldest first", "Name A–Z", "Largest first"];
const rates = [],
  histories = new Map();
let installed = false,
  trayAvailable = false,
  updateMessage = "",
  clipLink = "",
  clipTimer;
let jobs = [],
  settings = {},
  connected = false,
  browserPath = "",
  filter = "all",
  order = 0,
  modal = "",
  selected = "",
  menuId = "",
  toastTimer;
const job = (id) => jobs.find((j) => j.id === id);
const matches = (j, k) => k === "all" || j.status === k || category(j.name) === k;
const active = (j) => ["downloading", "queued"].includes(j.status);
const fmtDate = (t) =>
  new Date(t * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
const pct = (j) => (j.status === "complete" ? 100 : j.total ? Math.min(100, (j.done * 100) / j.total) : 0);
const future = (j) => j.scheduled > Date.now() / 1000;
function bytes(n) {
  if (n == null) return "Unknown size";
  const k = n ? Math.min(4, Math.max(0, Math.floor(Math.log(n) / Math.log(1024)))) : 0;
  return +(n / 1024 ** k).toFixed(k ? 2 : 0) + " " + ["B", "KB", "MB", "GB", "TB"][k];
}
function eta(j) {
  if (!j.speed || !j.total || j.status !== "downloading") return "—";
  const s = Math.ceil((j.total - j.done) / j.speed);
  return s < 60
    ? s + "s"
    : s < 3600
      ? Math.floor(s / 60) + "m " + (s % 60) + "s"
      : Math.floor(s / 3600) + "h " + Math.floor((s % 3600) / 60) + "m";
}
function toast(msg) {
  if ($("dialog").open) {
    $("error").textContent = msg;
    $("error").hidden = false;
    return;
  }
  $("toast").textContent = msg;
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => ($("toast").hidden = true), 3500);
}
function update(el, html) {
  if (el._last !== html) {
    el.innerHTML = html;
    el._last = html;
  }
}
function nav() {
  for (const [id, group] of [
    ["library", statuses],
    ["types", types],
  ]) {
    update(
      $(id),
      Object.entries(group)
        .map(([k, [text, image]]) => {
          const count = jobs.filter((j) => matches(j, k)).length;
          return btn(
            "filter",
            text + (count ? "<small>" + count + "</small>" : ""),
            image,
            k === filter ? "active" : "",
            'data-value="' + k + '" aria-pressed="' + (k === filter) + '"',
          );
        })
        .join(""),
    );
  }
  $("connected").className = connected ? "dot" : "";
  $("heading").textContent = filters[filter][0];
  $("order").textContent = orders[order];
  const running = jobs.some(active);
  $("bulk").hidden = !running && !jobs.some((j) => j.status === "paused");
  update($("bulk"), running ? icon("pause") + "Pause all" : icon("play") + "Resume all");
  update($("theme"), icon(settings.dark ? "sun" : "moon"));
  $("widget").setAttribute("aria-pressed", Boolean(settings.widget));
  $("theme").title = "Switch to " + (settings.dark ? "light" : "dark") + " theme";
}
function footer() {
  const n = jobs.filter((j) => j.status === "downloading").length;
  const rate = jobs.reduce((s, j) => s + j.speed, 0);
  update($("activity"), '<span class="dot"></span>' + (n ? n + " active" : "Ready"));
  update($("speed"), icon("arrow-down") + bytes(rate) + "/s");
  update($("limit"), icon("gauge") + (settings.limit ? bytes(settings.limit * 1024) + "/s" : "Unlimited"));
  const folder = settings.folder || "";
  update(
    $("destination"),
    icon("folder-open") + '<span class="ellipsis">' + esc(folder.split(/[\\/]/).pop() || folder) + "</span>",
  );
  $("destination").title = folder;
}
function sample(points, value) {
  points.push(value);
  if (points.length > 60) points.shift();
}
function curve(points, width, height) {
  const max = Math.max(1, ...points);
  const values = [...Array(60 - points.length).fill(0), ...points];
  return values
    .map(
      (n, i) =>
        (i ? "L" : "M") +
        ((i * width) / 59).toFixed(1) +
        " " +
        (height - 3 - ((height - 8) * n) / max).toFixed(1),
    )
    .join("");
}
function chart(points, live) {
  const line = curve(points, 420, 116);
  const average = points.reduce((sum, n) => sum + n, 0) / Math.max(1, points.length);
  return (
    '<div class="chart"><div class="stats">' +
    [
      ["Current", live],
      ["Average", average],
      ["Peak", Math.max(0, ...points)],
    ]
      .map(([label, n]) => "<span>" + label + "<strong>" + bytes(n) + "/s</strong></span>")
      .join("") +
    '</div><svg viewBox="0 0 420 116" role="img" aria-label="Transfer speed over the last minute">' +
    '<defs><linearGradient id="area" x2="0" y2="1"><stop stop-color="currentColor" stop-opacity=".32"/><stop offset="1" stop-color="currentColor" stop-opacity=".015"/></linearGradient></defs>' +
    '<path d="M0 5H420M0 41H420M0 77H420M0 113H420" stroke="var(--border)" stroke-dasharray="3 5" fill="none"/>' +
    '<path d="' +
    line +
    'V116H0Z" fill="url(#area)"/><path d="' +
    line +
    '" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linejoin="round"/></svg>' +
    '<div class="ticks"><span>60s ago</span><span>30s</span><span>Now</span></div></div>'
  );
}
const totalRate = () => jobs.reduce((n, j) => n + j.speed, 0);
function drawMonitor() {
  update($("monitor"), chart(rates, totalRate()));
}
setInterval(() => {
  sample(rates, totalRate());
  const ids = new Set(jobs.map((j) => j.id));
  for (const id of histories.keys()) if (!ids.has(id)) histories.delete(id);
  for (const j of jobs) {
    if (j.status === "downloading" && !histories.has(j.id)) histories.set(j.id, []);
    const points = histories.get(j.id);
    if (points) {
      sample(points, j.speed);
      if (!active(j) && !points.some(Boolean)) histories.delete(j.id);
    }
  }
  const line = curve(rates, 92, 24);
  update(
    $("spark"),
    '<path d="' +
      line +
      'V24H0Z" fill="currentColor" opacity=".12"/><path d="' +
      line +
      '" stroke="currentColor" fill="none" stroke-width="1.6"/>',
  );
  if (modal === "speed") drawMonitor();
  if (modal === "detail") showDetails();
}, 1000);
function file(j) {
  const k = category(j.name),
    size = j.done && j.status !== "complete" ? bytes(j.done) + " of " + bytes(j.total) : bytes(j.total);
  return (
    '<div class="file"><span class="tile ' +
    k +
    '">' +
    icon(types[k][1]) +
    '</span><div><strong title="' +
    esc(j.name) +
    '">' +
    esc(j.name) +
    "</strong><small>" +
    size +
    (["youtube", "video"].includes(j.kind) && j.status === "complete"
      ? " · " + esc(j.summary.match(/\d+ × \d+/)?.[0] || "MP4")
      : "") +
    "</small></div></div>"
  );
}
function progress(j) {
  const k = j.status;
  let label = icon(filters[k][1]) + filters[k][0];
  if (k === "queued" && future(j))
    label = icon("clock") + (j.recoveries ? "Retry · " : "") + esc(fmtDate(j.scheduled));
  if (k === "downloading")
    label =
      j.phase === "Downloading"
        ? (j.total ? +pct(j).toFixed(1) + "%" : "Receiving") +
          " · " +
          j.active +
          " stream" +
          (j.active === 1 ? "" : "s")
        : (j.total && j.done && j.phase.startsWith("Downloading ") ? +pct(j).toFixed(1) + "% · " : "") +
          esc(j.phase);
  return (
    '<div class="progress ' +
    k +
    '"><span title="' +
    esc(j.error) +
    '">' +
    label +
    "</span>" +
    (k === "downloading" || k === "paused"
      ? '<div class="track"><div style="width:' + pct(j) + '%"></div></div>'
      : "") +
    "</div>"
  );
}
function controls(j) {
  let first = "";
  if (active(j)) first = square("pause", "pause", "Pause");
  else if (j.status === "paused") first = square("resume", "play", "Resume");
  else if (j.status === "failed") first = square("resume", "rotate-cw", "Retry");
  else first = square("detail", "info", "Details");
  return (
    first +
    square("reveal", "folder-open", "Show in folder") +
    square("rowMenu", "ellipsis", "Download actions")
  );
}
function render() {
  nav();
  footer();
  const term = $("search").value.trim().toLowerCase();
  let shown = jobs.filter(
    (j) => matches(j, filter) && (!term || [j.name, j.url].some((v) => v.toLowerCase().includes(term))),
  );
  shown.sort(
    [
      (a, b) => b.created - a.created,
      (a, b) => a.created - b.created,
      (a, b) => a.name.localeCompare(b.name),
      (a, b) => (b.total || 0) - (a.total || 0),
    ][order],
  );
  $("count").textContent = shown.length;
  $("empty").hidden = !!shown.length;
  $("list").hidden = !shown.length;
  if (!shown.length) {
    const empty = filter === "all" && !term;
    $("empty-title").textContent = empty
      ? "No downloads yet"
      : term
        ? "No matches found"
        : "Nothing here yet";
    $("hint").innerHTML = empty
      ? "Drop a link here or press <kbd>Ctrl</kbd> <kbd>V</kbd> to paste one."
      : term
        ? "Try a different filename or link."
        : "Downloads in this group will appear here.";
    $("empty-action").dataset.cmd = empty ? "add" : "reset";
    update(
      $("empty-action"),
      empty ? icon("link-horizontal") + "Add a link" : icon("inbox") + "All downloads",
    );
  }
  const parent = $("rows");
  if (parent._ids !== shown.map((j) => j.id).join()) {
    parent._ids = shown.map((j) => j.id).join();
    parent.replaceChildren(
      ...shown.map((j) => {
        const el = document.createElement("div");
        el.className = "row item";
        el.tabIndex = 0;
        el.dataset.id = j.id;
        el.innerHTML =
          '<div style="min-width:0"></div><div></div><span></span><span></span><div class="row-actions"></div>';
        return el;
      }),
    );
  }
  shown.forEach((j, i) => {
    const cells = parent.children[i].children;
    [file(j), progress(j), j.speed ? bytes(j.speed) + "/s" : "—", eta(j), controls(j)].forEach((v, k) =>
      update(cells[k], v),
    );
  });
  if (modal === "detail") showDetails();
  if (modal === "browser") bridgeControls();
}
function popup(title, content, actions = "", kind = "") {
  modal = kind;
  $("form").innerHTML =
    "<h3>" +
    esc(title) +
    "</h3>" +
    square("cancel", "x", "Close").replace('class="square"', 'class="close square"') +
    content +
    '<div id="error" class="error" hidden></div>' +
    (actions ? '<div class="actions">' + actions + "</div>" : "");
  if (!$("dialog").open) $("dialog").showModal();
}
const cancel = () => btn("cancel", "Cancel", "", "plain");
const submit = (label, image = "", cls = "primary") =>
  '<button class="' + cls + '" type="submit">' + (image ? icon(image) : "") + label + "</button>";
function folderField(label) {
  return (
    "<label>" +
    label +
    '<span class="folder-field"><input id="folder" required value="' +
    esc(settings.folder) +
    '">' +
    square("browse", "folder-open", "Choose folder") +
    "</span></label>"
  );
}
function add(urls = "", kind = "", quality = 0) {
  popup(
    "Add download",
    '<label>Save as<select id="kind"><option value="">Auto · file, YouTube or HLS</option><option value="video">Video page · MP4</option><option value="file">Original file</option><option value="hls">HLS recording</option><option value="page">Offline page · ZIP</option><option value="site">Offline site · ZIP</option></select></label>' +
      '<p class="small" id="modeHint" hidden></p>' +
      '<label>Download links<textarea id="urls" required spellcheck="false" placeholder="One HTTP, HTTPS or anonymous FTP link per line">' +
      esc(urls) +
      "</textarea></label>" +
      '<label id="quality-field" hidden>Video quality<span class="folder-field"><select id="quality"><option value="0">Best available</option></select><button type="button" data-cmd="qualities" class="secondary" id="probe">Check quality</button></span></label>' +
      '<label id="single">Filename <span class="muted small">· optional</span><input id="name" placeholder="Name automatically" maxlength="112"></label>' +
      folderField("Save to") +
      '<details><summary>Schedule & verification</summary><label>Start time <span class="small">· leave blank to start now</span><input type="datetime-local" id="schedule"></label>' +
      '<label id="hash-label">SHA-256 checksum <span class="small">· optional</span><input id="hash" maxlength="64" placeholder="Expected hash"></label></details>',
    cancel() + submit("Download", "arrow-down-to-line"),
    "add",
  );
  $("kind").value = kind === "youtube" ? "video" : kind;
  if (quality) $("quality").add(new Option("Up to " + quality + "p", quality, true, true));
  let lastVideo = links().join("\n");
  $("urls").oninput =
    $("schedule").oninput =
    $("kind").onchange =
      () => {
        const n = links().length;
        const hints = {
          youtube:
            "Best saves the highest available resolution with audio. Use a public video page. Live and protected videos are unsupported.",
          page: "Saves the page and same-site images in a reading layout. Extract the ZIP and open index.html.",
          site: "Saves up to 20 pages within two links of the starting page on the same site. Extract the ZIP and open index.html.",
          hls: "Saves the highest-bandwidth combined, unencrypted recording on the same site. Live playlists and separate audio tracks are unsupported.",
        };
        const mode = $("kind").value;
        const video =
          mode === "video" ||
          (["", "file"].includes(mode) &&
            /(^|\n)https?:\/\/(?:(?:www|m|music)\.)?(?:youtube(?:-nocookie)?\.com|youtu\.be)\//i.test(
              $("urls").value,
            ));
        $("quality-field").hidden = !video;
        const next = links().join("\n");
        if (next !== lastVideo) {
          lastVideo = next;
          $("quality").replaceChildren(new Option("Best available", "0"));
          $("probe").disabled = false;
          $("probe").textContent = "Check quality";
        }
        $("probe").hidden = n !== 1;
        $("modeHint").textContent =
          (video ? hints.youtube : hints[mode]) ||
          (mode === "" && /\.m3u8([?#]|$)/im.test($("urls").value)
            ? hints.hls
            : /(^|\n)ftp:/i.test($("urls").value)
              ? "Anonymous FTP is unencrypted. Use HTTPS when available."
              : "");
        $("modeHint").hidden = !$("modeHint").textContent;
        $("name").placeholder = video
          ? "Automatic · .mp4"
          : mode === "page" || mode === "site"
            ? "Automatic · .zip"
            : "Name automatically";
        $("single").hidden = $("hash-label").hidden = n > 1;
        $("form").querySelector("[type=submit]").textContent =
          ($("schedule").value ? "Schedule" : "Download") + (n > 1 ? " " + n + " files" : "");
      };
  $("urls").oninput();
  $("urls").focus();
}
function links() {
  return [
    ...new Set(
      $("urls")
        .value.split(/\r?\n/)
        .map((v) => v.trim())
        .filter(Boolean),
    ),
  ];
}
const options = ["adaptive", "recovery", "background", "widget", "notifications", "clipboard", "updates"];
function choice(key, title, hint = "", disabled = false) {
  return (
    '<label class="choice"><input id="' +
    key +
    'Option" type="checkbox" ' +
    (settings[key] ? "checked " : "") +
    (disabled ? "disabled" : "") +
    "><span>" +
    title +
    (hint ? "<small>" + hint + "</small>" : "") +
    "</span></label>"
  );
}
function prefs() {
  popup(
    "Settings",
    '<div class="tabs">' +
      ["Downloads", "Desktop", "Updates"]
        .map((tab, i) => btn("tab", tab, "", "", 'data-tab="' + i + '" aria-pressed="' + (i === 0) + '"'))
        .join("") +
      "</div>" +
      '<section class="preferences">' +
      folderField("Default download folder") +
      '<div class="flex"><label>Simultaneous files<input id="parallel" type="number" required min="1" max="8" value="' +
      settings.parallel +
      '"></label>' +
      '<label>Connections per file<input id="connections" type="number" required min="1" max="16" value="' +
      settings.connections +
      '"></label></div>' +
      '<label>Speed limit in KB/s <span class="small">· 0 for unlimited</span><input id="cap" type="number" required min="0" max="1000000" value="' +
      settings.limit +
      '"></label>' +
      choice(
        "adaptive",
        "Adaptive acceleration",
        "Adjust connections as throughput changes, up to your maximum.",
      ) +
      choice(
        "recovery",
        "Recover interrupted downloads",
        "Retry temporary failures and restart interrupted jobs on launch.",
      ) +
      '</section><section class="preferences" hidden>' +
      '<label>Appearance<select id="appearance"><option>Light</option><option ' +
      (settings.dark ? "selected" : "") +
      ">Dark</option></select></label>" +
      choice(
        "background",
        "Close to the system tray",
        trayAvailable
          ? "Keep downloading in the background. Choose Exit to quit."
          : "Tray unavailable. Closing the window will quit.",
        !trayAvailable,
      ) +
      choice("widget", "Show floating progress widget", "Keep a compact view above other windows.") +
      choice(
        "clipboard",
        "Detect copied links",
        "Offer to add a copied URL. Nothing downloads without your approval.",
      ) +
      choice(
        "notifications",
        "Windows notifications",
        "Notify me when downloads finish or fail.",
        !trayAvailable,
      ) +
      (trayAvailable
        ? "<div>" +
          btn("testNotification", "Send a test notification", "") +
          '</div><p class="small" id="notificationStatus" role="status"></p>'
        : "") +
      '</section><section class="preferences" hidden>' +
      choice(
        "updates",
        "Update Aura and browser files automatically",
        installed
          ? "Check GitHub daily. Verified updates install when you choose Exit."
          : "Use the Windows installer to enable updates.",
        !installed,
      ) +
      (installed ? "<div>" + btn("checkUpdates", "Check for updates", "refresh-cw") + "</div>" : "") +
      '<p class="small" id="updateStatus" role="status">' +
      esc(updateMessage) +
      '</p><div class="box"><strong>Browser updates</strong>Load the unpacked extension from the Browser extension panel. Keep it in that folder so it can reload new files. Browsers may ask you to approve new permissions.</div></section>',
    cancel() + submit("Save settings"),
    "prefs",
  );
}
function bridgeControls() {
  update(
    $("bridge"),
    '<div id="browser-state">' +
      (connected ? '<span class="dot"></span> Browser bridge enabled' : "Browser bridge disabled") +
      "</div>" +
      (connected
        ? '<p class="small">Load the extension from one of these folders. Enable automatic handoff in its popup if you want it.</p>' +
          '<div class="box"><strong>Chrome, Edge, Brave & Chromium</strong>Open your browser’s extensions page, enable Developer mode and choose Load unpacked. Select this folder.<br><code>' +
          esc(browserPath) +
          "</code><br>" +
          btn("chromium", "Open Chromium folder", "folder-open") +
          "</div>" +
          '<div class="box"><strong>Firefox</strong>Open <code>about:debugging#/runtime/this-firefox</code>, choose Load Temporary Add-on and select manifest.json. Reload after restarting Firefox.<br>' +
          btn("firefox", "Open Firefox folder", "folder-open") +
          "</div>"
        : "<p>Connect the app to your browser for right-click downloads, batch imports and optional automatic handoff.</p>" +
          '<div class="box">Enabling the bridge writes the extension files and registers this copy of Internet Aura Manager for your Windows account. You choose which browsers to install it in. Keep the app in its current location.</div>') +
      '<div class="actions">' +
      (connected
        ? btn("connect", "Disable bridge", "", "plain") + btn("refresh", "Refresh files", "refresh-cw")
        : btn("connect", "Enable browser bridge", "puzzle", "primary")) +
      "</div>",
  );
}
function browser() {
  popup("Browser extension", '<div id="bridge" style="display:grid;gap:15px"></div>', "", "browser");
  bridgeControls();
}
function showDetails() {
  const j = job(selected);
  if (!j) {
    $("dialog").close();
    return;
  }
  const fields = [
    [
      "Format",
      {
        page: "Offline page",
        site: "Offline site",
        hls: "HLS recording",
        video: "Video · " + (j.quality ? "up to " + j.quality + "p" : "best available"),
        youtube: "YouTube · " + (j.quality ? "up to " + j.quality + "p" : "best available"),
        file: new URL(j.url).protocol.slice(0, -1).toUpperCase(),
      }[j.kind],
    ],
    ["Source", new URL(j.url).hostname],
    ["Folder", j.folder],
    ["Added", fmtDate(j.created)],
  ];
  if (j.summary) fields.push(["Contents", j.summary]);
  if (j.finished) fields.push(["Completed", fmtDate(j.finished)]);
  else {
    fields.push([
      "Resume",
      j.validator
        ? "Supported"
        : j.total != null || ["page", "site", "youtube", "video"].includes(j.kind)
          ? "Restarts from zero"
          : "Waiting for server",
    ]);
    if (future(j)) fields.push(["Scheduled", fmtDate(j.scheduled)]);
    if (j.status === "downloading") fields.push(["Speed", bytes(j.speed) + "/s"], ["Time left", eta(j)]);
  }
  if (j.expected) fields.push(["SHA-256", j.expected]);
  const lanes = j.parts.length
    ? '<div class="segments">' +
      [...j.parts]
        .sort((a, b) => a.start - b.start)
        .map(
          (p) =>
            '<div style="flex:' +
            (p.end - p.start) +
            ";--pct:" +
            (100 * (p.next - p.start)) / (p.end - p.start) +
            '%"></div>',
        )
        .join("") +
      "</div>"
    : "";
  update(
    $("detail-meta"),
    file(j) +
      progress(j) +
      lanes +
      (histories.has(j.id) || j.status === "downloading" ? chart(histories.get(j.id) || [], j.speed) : "") +
      (j.error ? '<div class="error">' + esc(j.error) + "</div>" : "") +
      "<dl>" +
      fields.map(([name, value]) => "<dt>" + name + "</dt><dd>" + esc(value) + "</dd>").join("") +
      "</dl>",
  );
  update(
    $("detail-actions"),
    btn("copy", "Copy link", "copy", "plain") +
      '<div class="space"></div>' +
      (j.status === "complete"
        ? btn("reveal", "Show in folder", "folder-open", "primary")
        : active(j)
          ? btn("pause", "Pause", "pause")
          : btn("resume", j.status === "failed" ? "Retry" : "Resume", "play", "primary")),
  );
}
function detail(id) {
  selected = id;
  popup(
    "Download details",
    '<div id="detail-meta"></div><div class="actions" id="detail-actions"></div>',
    "",
    "detail",
  );
  showDetails();
}
function confirmRemove(id) {
  selected = id;
  popup(
    id ? "Remove download?" : "Clear completed downloads?",
    "<p>" +
      (id
        ? esc(job(id).name) +
          " will be removed from the queue. Any partial data for this download will be discarded."
        : "Completed items will be removed from your history.") +
      " Saved files will stay in their folders.</p>",
    cancel() + submit(id ? "Remove" : "Clear completed", "", "primary danger"),
    id ? "remove" : "clear",
  );
}
function menu(anchor, items, id) {
  menuId = id;
  const el = $("menu");
  el.hidden = false;
  el.innerHTML = items.join("");
  const rect = anchor.getBoundingClientRect();
  el.style.left = Math.max(6, rect.right - el.offsetWidth) + "px";
  el.style.top =
    (rect.bottom + el.offsetHeight > innerHeight - 8 ? rect.top - el.offsetHeight - 5 : rect.bottom + 5) +
    "px";
}
function reset() {
  filter = "all";
  $("search").value = "";
  $("rows").scrollTop = 0;
  render();
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-cmd]"),
    row = e.target.closest("[data-id]");
  const id = row?.dataset.id || (e.target.closest("#menu") ? menuId : modal ? selected : null);
  $("menu").hidden = true;
  if (!b) {
    if (row) detail(id);
    return;
  }
  const cmd = b.dataset.cmd,
    j = job(id);
  switch (cmd) {
    case "tab":
      document.querySelectorAll("[data-tab]").forEach((t) => t.setAttribute("aria-pressed", b === t));
      document
        .querySelectorAll(".preferences")
        .forEach((page, i) => (page.hidden = i !== Number(b.dataset.tab)));
      break;
    case "widget":
    case "checkUpdates":
    case "testNotification":
    case "exit":
    case "hide":
      desktop(cmd);
      break;
    case "acceptLink":
      if (clipLink) add(clipLink);
      dismissLink();
      break;
    case "dismissLink":
      dismissLink();
      break;
    case "speed":
      popup(
        "Transfer speed",
        '<div id="monitor"></div><p class="small">All downloads · last 60 seconds</p>',
        "",
        "speed",
      );
      drawMonitor();
      break;
    case "qualities":
      if (links().length === 1) {
        b.disabled = true;
        b.textContent = "Checking…";
        send("qualities", { url: links()[0] });
      }
      break;
    case "filter":
      filter = b.dataset.value;
      $("rows").scrollTop = 0;
      render();
      break;
    case "reset":
      reset();
      break;
    case "cancel":
      $("dialog").close();
      break;
    case "add":
      add();
      break;
    case "prefs":
      prefs();
      break;
    case "theme":
      send("settings", { settings: { ...settings, dark: !settings.dark } });
      break;
    case "browser":
      browser();
      break;
    case "refresh":
    case "connect":
      send("browser", { enabled: cmd === "refresh" || !connected });
      break;
    case "firefox":
    case "chromium":
      send("extension", { firefox: cmd === "firefox" });
      break;
    case "browse":
      send("browse", { folder: $("folder").value });
      break;
    case "bulk":
      send(jobs.some(active) ? "pause" : "resume");
      break;
    case "pause":
    case "resume":
    case "reveal":
      send(cmd, { id });
      break;
    case "detail":
      detail(id);
      break;
    case "remove":
      confirmRemove(id);
      break;
    case "clear":
      confirmRemove(null);
      break;
    case "again":
      add(j.url, j.kind, j.quality);
      break;
    case "copy": {
      const text = document.createElement("textarea");
      text.value = j.url;
      text.style.position = "fixed";
      text.style.opacity = "0";
      (modal ? $("form") : document.body).append(text);
      text.select();
      const copied = document.execCommand("copy");
      text.remove();
      if (copied) {
        b.textContent = "Copied";
        if (!modal) toast("Link copied");
      } else toast("Unable to access the clipboard");
      break;
    }
    case "sort":
      menu(
        b,
        orders.map((v, i) =>
          btn(
            "order",
            v,
            i === order ? "check" : "",
            i === order ? "selected" : "",
            'data-value="' + i + '"',
          ),
        ),
      );
      break;
    case "order":
      order = +b.dataset.value;
      render();
      break;
    case "more":
      menu(b, [
        btn("speed", "Transfer speed", "gauge", ""),
        btn("reveal", "Open downloads", "folder-open", ""),
        btn("resume", "Resume paused", "play", "", jobs.some((j) => j.status === "paused") ? "" : "disabled"),
        btn(
          "clear",
          "Clear completed",
          "trash",
          "",
          jobs.some((j) => j.status === "complete") ? "" : "disabled",
        ),
        trayAvailable ? btn("hide", "Hide to tray", "app-window", "") : "",
        btn("exit", "Exit", "x", ""),
      ]);
      break;
    case "rowMenu":
      menu(
        b,
        [
          btn("detail", "Details", "info", ""),
          btn("copy", "Copy link", "copy", ""),
          j.status === "queued" ? btn("resume", "Start next", "play", "") : "",
          ["complete", "failed"].includes(j.status) ? btn("again", "Download again", "rotate-cw", "") : "",
          btn(
            "remove",
            "Remove",
            "trash",
            "danger",
            j.status === "downloading" ? 'disabled title="Pause before removing"' : "",
          ),
        ],
        id,
      );
      break;
  }
});
$("form").onsubmit = (e) => {
  e.preventDefault();
  $("error").hidden = true;
  if (modal === "add") {
    const urls = links(),
      schedule = $("schedule").value;
    if (!urls.length) return toast("Paste at least one link.");
    const scheduled = schedule ? Math.floor(new Date(schedule).getTime() / 1000) : 0;
    if (schedule && !(scheduled > Date.now() / 1000)) return toast("Choose a future time.");
    send("add", {
      urls,
      kind: $("kind").value || null,
      quality: $("quality-field").hidden ? 0 : Number($("quality").value),
      folder: $("folder").value.trim(),
      name: urls.length === 1 ? $("name").value.trim() : "",
      expected: urls.length === 1 ? $("hash").value.trim() : "",
      scheduled,
    });
    $("form").querySelector("[type=submit]").disabled = true;
  } else if (modal === "prefs") {
    send("settings", {
      settings: {
        ...settings,
        ...Object.fromEntries(options.map((key) => [key, $(key + "Option").checked])),
        folder: $("folder").value.trim(),
        limit: +$("cap").value,
        parallel: +$("parallel").value,
        connections: +$("connections").value,
        dark: $("appearance").value === "Dark",
      },
    });
  } else {
    send(modal, { id: selected });
    $("dialog").close();
  }
};
$("dialog").onclose = () => {
  modal = "";
  selected = "";
};
$("dialog").addEventListener("click", (e) => {
  if (e.target === $("dialog")) $("dialog").close();
});
$("search").oninput = render;
$("rows").onscroll = () => ($("menu").hidden = true);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") $("menu").hidden = true;
  if (modal) return;
  if (e.key === "Enter" && e.target.matches(".item")) detail(e.target.dataset.id);
  if (e.ctrlKey && ["n", "f"].includes(e.key.toLowerCase())) {
    e.preventDefault();
    if (e.key === "n") add();
    else $("search").focus();
  }
});
document.addEventListener("paste", (e) => {
  if (!modal && e.target.tagName !== "INPUT") {
    e.preventDefault();
    add(e.clipboardData.getData("text/plain"));
  }
});
function dismissLink() {
  clearTimeout(clipTimer);
  clipLink = "";
  $("clipName").textContent = "";
  $("clipboardBanner").hidden = true;
}
function dragState(show, button = false) {
  $("drop").hidden = !show || button;
  $("addLink").classList.toggle("over", show && button);
}
document.addEventListener("dragover", (e) => {
  e.preventDefault();
  if (!modal) dragState(true, !!e.target.closest?.("#addLink"));
});
document.addEventListener("dragleave", (e) => {
  if (!e.relatedTarget) dragState(false);
});
document.addEventListener("drop", (e) => {
  e.preventDefault();
  dragState(false);
  const raw = e.dataTransfer.getData("text/uri-list") || e.dataTransfer.getData("text/plain");
  const text = raw
    .split(/\r?\n/)
    .map((v) => v.trim())
    .filter((v) => /^(https?|ftp):\/\//i.test(v))
    .join("\n");
  if (!modal && text) add(text);
  else if (!modal) toast("Drop an HTTP, HTTPS or FTP link.");
});
window.receive = (data) => {
  switch (data.type) {
    case "openAdd":
      if (modal === "add" && data.text) {
        $("urls").value = [$("urls").value, data.text].filter(Boolean).join("\n");
        $("urls").oninput();
      } else if (!modal) add(data.text || "");
      else if (data.text) toast("Finish this dialog before dropping a link.");
      break;
    case "update":
      updateMessage = data.message;
      if (modal === "prefs") $("updateStatus").textContent = updateMessage;
      else if (updateMessage.includes("verified") && !modal) toast(updateMessage);
      break;
    case "testNotification":
      if ($("notificationStatus"))
        $("notificationStatus").textContent = data.ok
          ? "Sent to Windows. Check notification settings if it doesn’t appear."
          : "Windows could not show a notification.";
      break;
    case "clipboard":
      if (settings.clipboard) {
        dismissLink();
        clipLink = data.url;
        $("clipName").textContent = "Link copied from " + new URL(clipLink).hostname;
        $("clipboardBanner").hidden = false;
        clipTimer = setTimeout(dismissLink, 25000);
      }
      break;
    case "state":
      installed = !!data.installed;
      trayAvailable = !!data.trayAvailable;
      ({ jobs, settings, connected, browserPath } = data);
      document.documentElement.dataset.theme = settings.dark ? "dark" : "light";
      if (!settings.clipboard && clipLink) dismissLink();
      if (settings.clipboard && data.clipboardReady === false)
        data.warning ||= "Clipboard monitoring is unavailable.";
      $("warning").hidden = !data.warning;
      $("warning").textContent = data.warning || "";
      render();
      if (data.welcome) browser();
      break;
    case "qualities":
      if (modal === "add" && $("probe") && data.url === links()[0]) {
        $("probe").disabled = false;
        $("probe").textContent = "Refresh";
        if (data.error) {
          toast(data.error);
          break;
        }
        const picker = $("quality");
        const previous = picker.value;
        picker.replaceChildren(new Option("Best available · " + data.levels[0].value + "p", "0"));
        for (const { width, height, value, fps } of data.levels) {
          picker.add(
            new Option(value + "p · " + width + " × " + height + (fps ? " · " + fps + " fps" : ""), value),
          );
        }
        picker.value = data.levels.some((x) => x.value === Number(previous)) ? previous : "0";
      }
      break;
    case "added":
      $("dialog").close();
      reset();
      toast(data.count === 1 ? "Download added" : data.count + " downloads added");
      break;
    case "folder":
      if ($("folder") && modal) $("folder").value = data.path;
      break;
    case "saved":
      if (modal === "prefs") {
        $("dialog").close();
        toast("Settings saved");
      }
      break;
    case "error": {
      const button = $("form").querySelector("[type=submit]");
      if (button) button.disabled = false;
      toast(data.message);
      break;
    }
  }
};
send("ready");
