"use strict";
const { api, add, request } = Aura;
const $ = (id) => document.getElementById(id);
const chosen = new Set();
let links = [];
let filterMedia = false;
let scanTicket = 0;
const activeTab = async () => (await api.tabs.query({ active: true, currentWindow: true }))[0];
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
function status(text, ok = false) {
  $("status").hidden = !text;
  $("status").textContent = text;
  $("status").className = ok ? "good" : "bad";
}

function selection() {
  let count = 0;
  const rows = [...$("results").querySelectorAll("input")];
  for (const check of rows) {
    check.checked = chosen.has(check.value);
    if (check.checked) count++;
  }
  $("total").textContent = chosen.size + " selected · " + rows.length + " shown";
  $("select").checked = rows.length > 0 && count === rows.length;
  $("select").indeterminate = count > 0 && count < rows.length;
}
function showLinks() {
  const term = $("search").value.trim().toLowerCase();
  const rows = links
    .filter((link) => link.toLowerCase().includes(term))
    .map((link) => {
      const row = document.createElement("label");
      const check = document.createElement("input");
      check.type = "checkbox";
      check.value = link;
      check.onchange = () => {
        if (check.checked) chosen.add(link);
        else chosen.delete(link);
        selection();
      };
      const desc = document.createElement("span");
      const url = new URL(link);
      desc.textContent = youtubeVideo(link)
        ? "YouTube video · " + url.searchParams.get("v")
        : (url.pathname.split("/").pop() || url.hostname) + " · " + url.hostname;
      desc.title = url.origin + url.pathname;
      row.append(check);
      if (filterMedia) {
        const badge = document.createElement("b");
        const ext = url.pathname.match(/\.([a-z0-9]{2,5})$/i)?.[1].toUpperCase();
        badge.textContent = youtubeVideo(link) ? "MP4" : ext === "M3U8" ? "HLS" : ext || "Media";
        row.append(badge);
      }
      row.append(desc);
      return row;
    });
  $("results").replaceChildren(...rows);
  selection();
}
$("select").onchange = () => {
  for (const check of $("results").querySelectorAll("input")) {
    if ($("select").checked) chosen.add(check.value);
    else chosen.delete(check.value);
  }
  selection();
};
$("clearSelection").onclick = () => {
  chosen.clear();
  selection();
};
function selectPanel(id) {
  scanTicket++;
  for (const b of document.querySelectorAll(".tools button")) b.classList.toggle("selected", b.id === id);
  $("archive").hidden = id !== "offline";
  $("picker").hidden = true;
  $("search").value = "";
  chosen.clear();
  links = [];
  status("");
}

async function scan(mode) {
  selectPanel(mode === "links" ? "scan" : mode);
  const ticket = scanTicket;
  filterMedia = mode === "media";
  try {
    const tab = await activeTab();
    if (!Aura.url(tab?.url)) throw Error("Open an HTTP or HTTPS page first.");
    if (ticket !== scanTicket) return;
    const video = !Aura.storeBuild && mode === "media" && youtubeVideo(tab.url);
    if (video) links = [video];
    else {
      const target = { tabId: tab.id };
      await api.scripting.executeScript({ target, files: ["scan.js"] });
      const [page] = await api.scripting.executeScript({
        target,
        func: (kind) => globalThis.auraScan(kind),
        args: [mode],
      });
      if (ticket !== scanTicket) return;
      links = Array.isArray(page?.result) ? page.result.filter(Aura.downloadable) : [];
    }
    if (ticket !== scanTicket) return;
    if (mode === "images") for (const link of links) chosen.add(link);
    $("picker").hidden = false;
    showLinks();
    if (!links.length)
      status(
        mode === "media" ? "No direct media found. Try playing it first." : "No matching links on this page.",
      );
    else if (mode === "images") status("Images selected. Review them before sending.", true);
  } catch (e) {
    if (ticket === scanTicket) status(e.message || "This tab does not allow page scanning.");
  }
}
$("scan").onclick = () => scan("links");
$("media").onclick = () => scan("media");
$("images").onclick = () => scan("images");
$("floating").onclick = async () => {
  try {
    const tab = await activeTab();
    if (!Aura.url(tab?.url)) throw Error("Open an HTTP or HTTPS page first.");
    const reply = await api.tabs.sendMessage(tab.id, { action: "openMediaPanel" }, { frameId: 0 });
    if (!reply?.ok) throw Error("The media panel is unavailable in this tab.");
    window.close();
  } catch {
    status("Reload the page and check this extension’s site access. Then open the on-page panel again.");
  }
};
$("offline").onclick = () => selectPanel("offline");
$("save").onclick = async () => {
  $("save").disabled = true;
  try {
    const [tab] = await api.tabs.query({ active: true, currentWindow: true });
    if (!/^https?:\/\//.test(tab?.url || "")) throw Error("Open an HTTP or HTTPS page first.");
    await add([tab.url], { kind: $("site").checked ? "site" : "page", destination: $("destination").value });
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
    const reply = await request({ action: "qualities", url });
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
    await add([url], {
      kind: "video",
      quality: Number($("quality").value),
      destination: $("destination").value,
    });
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
    await add(urls, { destination: $("destination").value });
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

function step(text, ok) {
  const item = document.createElement("li");
  item.textContent = text;
  item.className = ok ? "good" : "bad";
  $("diagnosticSteps").append(item);
}
async function diagnose() {
  $("testBridge").disabled = true;
  $("diagnosticSteps").replaceChildren();
  try {
    const [tab, platform] = await Promise.all([activeTab(), api.runtime.getPlatformInfo()]);
    const regular = !!Aura.url(tab?.url);
    step(
      platform.os === "win" ? "Windows desktop detected." : "The Aura desktop bridge requires Windows.",
      platform.os === "win",
    );
    step(regular ? "Current tab is a web page." : "Open an HTTP or HTTPS page to use scanning.", regular);
    try {
      const reply = await request({ action: "version" });
      $("bridge").textContent = "Connected";
      $("bridge").className = "good";
      step(
        "Desktop bridge responded. Aura " +
          reply.version +
          " · extension " +
          api.runtime.getManifest().version,
        true,
      );
    } catch {
      $("bridge").textContent = "Not connected";
      $("bridge").className = "bad";
      step("Open Aura → Browser extension, enable or refresh the bridge, then retry.", false);
    }
    if (regular) {
      try {
        const reply = await api.tabs.sendMessage(tab.id, { action: "checkMediaPanel" }, { frameId: 0 });
        if (!reply?.ok) throw Error();
        step("On-page media controls are ready.", true);
      } catch {
        step("Reload this tab and grant the extension access to this site for the floating panel.", false);
      }
    }
  } finally {
    $("testBridge").disabled = false;
  }
}
$("testBridge").onclick = () => diagnose().catch((e) => status(e.message));

(async () => {
  const [values, tab] = await Promise.all([
    api.storage.local.get(["automatic", "lastError", "showVideo", "destination"]),
    activeTab(),
  ]);
  $("showVideo").checked = values.showVideo !== false;
  $("auto").checked = !!values.automatic;
  $("youtube").hidden = Aura.storeBuild || !Aura.url(tab?.url);
  const key = Aura.siteKey(tab?.url);
  if (key) {
    $("siteOptions").hidden = false;
    $("siteHost").textContent = Aura.url(tab.url).hostname;
    const controls = { siteAuto: "automatic", siteVideo: "showVideo" };
    let site = { ...(await api.storage.local.get(key))[key] };
    for (const [id, field] of Object.entries(controls)) {
      $(id).value = site[field] === undefined ? "" : site[field] ? "on" : "off";
      $(id).onchange = async () => {
        if ($(id).value) site[field] = $(id).value === "on";
        else delete site[field];
        await api.storage.local.set({ [key]: site });
      };
    }
  }
  if (values.lastError) {
    status(values.lastError);
    await api.storage.local.remove("lastError");
    await api.action.setBadgeText({ text: "" });
  }
  try {
    await request({ action: "ping" });
    $("bridge").textContent = "Connected";
    $("bridge").className = "good";
  } catch {
    $("bridge").textContent = "Not connected";
    $("bridge").className = "bad";
    status("Open Connection help to check the desktop bridge.");
    return;
  }
  try {
    const { destinations } = await request({ action: "destinations" });
    for (const item of destinations) $("destination").add(new Option(item.label, item.id));
    if ([...$("destination").options].some((option) => option.value === values.destination))
      $("destination").value = values.destination;
    $("destination").onchange = () => api.storage.local.set({ destination: $("destination").value });
  } catch {
    // Versions before Browser Integration use Aura's configured destination.
    $("destination").disabled = true;
  }
})().catch((e) => status(e.message));
