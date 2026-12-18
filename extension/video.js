(() => {
  "use strict";
  const { api } = Aura;
  // Runs in an isolated extension world. No page messages, requests or cookies.
  const youtube = /^(?:(?:www|m|music)\.)?youtube\.com$|^(?:www\.)?youtube-nocookie\.com$/i.test(
    location.hostname,
  );
  const ui = document.createElement("div");
  ui.setAttribute("data-aura-video", "");
  ui.style.cssText =
    "all:initial!important;position:fixed!important;z-index:2147483647!important;width:max-content!important;max-width:calc(100vw - 18px)!important;pointer-events:auto!important;";
  const root = ui.attachShadow({ mode: "open" });
  function element(type, parent, text) {
    const node = document.createElement(type);
    if (text) node.textContent = text;
    parent.append(node);
    return node;
  }
  const styles = element("style", root);
  styles.textContent = [
    ":host{color-scheme:light dark} *{box-sizing:border-box} [hidden]{display:none!important}",
    "section{font:13px/1.4 'Segoe UI',sans-serif;color:#fff;width:max-content;max-width:100%;text-align:left;direction:ltr;letter-spacing:normal}",
    "button{display:flex;align-items:center;justify-content:center;gap:8px;font:600 13px/1.3 'Segoe UI',sans-serif;cursor:pointer;border:0;color:inherit;background:transparent;padding:9px 12px;border-radius:8px}",
    "button:hover{background:#9183fa33}button:focus-visible{outline:2px solid #b7afff;outline-offset:-2px}button:disabled{cursor:wait;opacity:.65}",
    "header{display:flex;align-items:center;border:1px solid #ffffff35;border-radius:11px;background:#191925f5;box-shadow:0 3px 16px #08072340;padding:2px}",
    "header button:first-child{flex:1;background:#6554e7}header button:first-child:hover{background:#7563f5}header button:last-child{font-size:18px;font-weight:400;line-height:16px;padding:8px;color:#c9c7df}",
    "aside{margin-top:6px;background:light-dark(#fff,#20212f);color:light-dark(#191c32,#f6f7ff);box-shadow:0 6px 25px #0a0b203d;border:1px solid #8789b940;border-radius:12px;padding:6px}",
    "aside{width:248px;max-width:calc(100vw - 22px);max-height:min(375px,65vh);overflow:auto;scrollbar-width:thin}aside button{width:100%;justify-content:space-between}b{display:block;font-size:11px;font-weight:600;opacity:.75;margin:6px 10px 4px}span{font-size:11px;opacity:.72;font-weight:500}",
    "output{display:block;width:100%;max-width:100%;padding:9px 10px;overflow-wrap:anywhere}",
  ].join("");
  const section = element("section", root);
  const bar = element("header", section);
  const trigger = element("button", bar, "Download this video");
  const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  icon.setAttribute("width", "16");
  icon.setAttribute("height", "16");
  icon.setAttribute("viewBox", "0 0 20 20");
  icon.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(icon.namespaceURI, "path");
  path.setAttribute("d", "M10 2v10m-4-4 4 4 4-4M3 13v3a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-3");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("fill", "none");
  path.setAttribute("stroke-width", "1.9");
  path.setAttribute("stroke-linecap", "round");
  path.setAttribute("stroke-linejoin", "round");
  icon.append(path);
  trigger.prepend(icon);
  trigger.title = "Internet Aura Manager by Sidhant";
  const close = element("button", bar, "×");
  close.setAttribute("aria-label", "Hide for this video");
  const menu = element("aside", section);
  const choices = element("div", menu);
  const status = element("output", menu);
  status.setAttribute("role", "status");
  let enabled = false,
    current = "",
    dismissed = "",
    currentVideo = null,
    pending = false,
    frame = 0,
    reset;
  function expand(open) {
    menu.hidden = !open;
    trigger.setAttribute("aria-expanded", String(open));
  }
  function resetMenu() {
    clearTimeout(reset);
    expand(false);
    choices.hidden = false;
    status.hidden = true;
    trigger.disabled = pending = false;
  }
  function source(video) {
    if (video.mediaKeys || video.querySelector("video")?.mediaKeys) return "";
    if (youtube) {
      if (Aura.storeBuild) return "";
      const parts = location.pathname.split("/");
      const id =
        parts[1] === "watch"
          ? new URL(location.href).searchParams.get("v")
          : ["embed", "shorts", "live", "v"].includes(parts[1])
            ? parts[2]
            : "";
      return /^[A-Za-z0-9_-]{11}$/.test(id || "") ? "https://www.youtube.com/watch?v=" + id : "";
    }

    for (const raw of [video.currentSrc, video.src, video.querySelector("source[src]")?.src]) {
      try {
        const url = new URL(raw);
        if (Aura.downloadable(url.href) && !/(^|\.)googlevideo\.com$/i.test(url.hostname)) return url.href;
      } catch {}
    }
    return !Aura.storeBuild && video.currentSrc?.startsWith("blob:") && /^https?:$/.test(location.protocol)
      ? location.href
      : "";
  }
  const pageVideo = () => youtube || current === location.href;
  async function download(event, quality, selected = current, page = pageVideo()) {
    if (!event.isTrusted || pending || !current || !currentVideo) return;
    if (current !== source(currentVideo)) return update();
    const url = current;
    pending = trigger.disabled = true;
    choices.hidden = true;
    status.hidden = false;
    status.textContent = "Sending to Aura…";
    try {
      const reply = await api.runtime.sendMessage({ action: "downloadVideo", url: selected, quality, page });
      if (current !== url) return;
      if (!reply?.ok) throw Error(reply?.error || "Open the extension to check the connection.");
      status.textContent = "Added to Internet Aura Manager";
      reset = setTimeout(resetMenu, 2700);
    } catch (error) {
      if (current !== url) return;
      status.textContent = error.message || "Open the extension to check the connection.";
    } finally {
      if (current === url) pending = trigger.disabled = false;
    }
  }
  function option(label, tag, quality, selected = current, page = pageVideo()) {
    const button = element("button", choices, label);
    element("span", button, tag);
    button.onclick = (event) => download(event, quality, selected, page);
    return button;
  }
  trigger.onclick = (event) => {
    if (!event.isTrusted || pending) return;
    if (!menu.hidden) return resetMenu();
    choices.replaceChildren();
    element(
      "b",
      choices,
      pageVideo() ? (youtube ? "YouTube" : "Video") + " · MP4 with audio" : "Internet Aura Manager",
    );
    if (pageVideo()) {
      const url = current;
      const best = option("Best available", "MP4", 0);
      const note = element("b", choices, "Checking resolutions…");
      api.runtime
        .sendMessage({ action: "qualities", url, quality: 0 })
        .then((reply) => {
          if (current !== url || !note.isConnected || menu.hidden) return;
          if (!reply?.ok) throw Error(reply?.error || "Could not find resolutions");
          note.remove();
          const levels = reply.levels;
          best.querySelector("span").textContent = levels[0] ? levels[0].value + "p" : "";
          for (const { width, height, value, fps, hdr, bytes } of levels) {
            const label = value + "p" + (value >= 4320 ? " · 8K" : value >= 2160 ? " · 4K" : "");
            option(
              label,
              [
                width + " × " + height,
                fps && fps + " fps",
                hdr,
                bytes && "~" + (bytes / 1048576).toFixed(1) + " MiB",
              ]
                .filter(Boolean)
                .join(" · "),
              value,
            );
          }
          schedule();
        })
        .catch((e) => {
          if (note.isConnected) note.textContent = e.message;
        });
    } else {
      const ext = new URL(current).pathname.match(/\.(mp4|webm|m4v|ogv|mov|m3u8)$/i)?.[1]?.toUpperCase();
      option("Download", ext === "M3U8" ? "HLS" : ext || "Original", 0);
      const seen = new Set([current]);
      for (const source of currentVideo.querySelectorAll("source[src]")) {
        const url = source.src;
        if (!/^https?:\/\//i.test(url) || seen.has(url) || seen.size > 12) continue;
        seen.add(url);
        option(
          source.label ||
            source.getAttribute("label") ||
            source.getAttribute("size") ||
            "Source " + seen.size,
          source.type?.split("/")[1] || "Original",
          0,
          url,
          false,
        );
      }
    }
    expand(true);
    schedule();
  };
  close.onclick = (event) => {
    if (!event.isTrusted) return;
    dismissed = current;
    ui.remove();
    resetMenu();
  };
  root.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      resetMenu();
      trigger.focus();
    }
    event.stopPropagation();
  });
  for (const type of ["click", "pointerdown", "mousedown", "dblclick"])
    root.addEventListener(type, (e) => e.stopPropagation());
  document.addEventListener(
    "pointerdown",
    (event) => {
      if (!menu.hidden && !pending && !event.composedPath().includes(ui)) resetMenu();
    },
    true,
  );
  function update() {
    frame = 0;
    if (!api.runtime?.id || !enabled || document.hidden) {
      ui.remove();
      return;
    }
    let best = 0,
      rect,
      video,
      url = "";
    const fullscreen = document.fullscreenElement;
    // YouTube can show a paused poster before creating or sizing the video.
    // Prefer the visible player frame so starting playback keeps the menu open.
    const candidates = youtube ? "#movie_player,#shorts-player,.html5-video-player,video" : "video";
    for (const candidate of document.querySelectorAll(candidates)) {
      if (fullscreen && !fullscreen.contains(candidate)) continue;
      const r = candidate.getBoundingClientRect();
      const w = Math.min(innerWidth, r.right) - Math.max(0, r.left);
      const h = Math.min(innerHeight, r.bottom) - Math.max(0, r.top);
      if (w < 220 || h < 118 || w * h <= best) continue;
      const src = source(candidate);
      if (!src) continue;
      if (candidate.closest("[hidden],[aria-hidden=true]")) continue;
      const style = getComputedStyle(candidate);
      if (style.visibility !== "visible" || style.opacity === "0") continue;
      if (youtube && candidate.closest(".ad-showing,.ad-interrupting")) continue;
      rect = r;
      best = w * h;
      video = candidate;
      url = src;
    }
    if (url !== current || video !== currentVideo) {
      resetMenu();
      current = url;
      currentVideo = video;
      if (url && url !== dismissed) dismissed = "";
    }
    if (!rect || url === dismissed) {
      ui.remove();
      return;
    }
    const parent = fullscreen || document.documentElement;
    if (ui.parentNode !== parent) parent.append(ui);
    const left = Math.max(6, Math.min(rect.right, innerWidth) - ui.offsetWidth - 12);
    const top = Math.min(Math.max(rect.top, 0) + 12, Math.max(6, innerHeight - ui.offsetHeight - 8));
    ui.style.setProperty("left", Math.round(left) + "px", "important");
    ui.style.setProperty("top", Math.round(top) + "px", "important");
  }
  function schedule() {
    if (!frame && enabled && !document.hidden) frame = requestAnimationFrame(update);
  }
  let timer;
  function configure(value) {
    enabled = value !== false;
    clearInterval(timer);
    if (enabled) {
      dismissed = "";
      schedule();
      // Some sites replace a blob URL without dispatching a navigation event.
      timer = setInterval(() => {
        if (!api.runtime?.id) {
          clearInterval(timer);
          ui.remove();
        } else schedule();
      }, 1100);
    } else {
      ui.remove();
      resetMenu();
    }
  }
  for (const type of [
    "playing",
    "loadedmetadata",
    "emptied",
    "fullscreenchange",
    "visibilitychange",
    "yt-navigate-finish",
  ])
    document.addEventListener(type, schedule, true);
  window.addEventListener("scroll", schedule, { passive: true, capture: true });
  window.addEventListener("resize", schedule, { passive: true });

  let siteKey = Aura.siteKey(location.href);
  async function refreshPreferences() {
    try {
      const prefs = await api.runtime.sendMessage({ action: "sitePreferences" });
      if (prefs?.ok) {
        siteKey = prefs.siteKey || siteKey;
        configure(prefs.showVideo);
        return;
      }
    } catch {}
    configure((await Aura.settings(location.href)).showVideo);
  }
  refreshPreferences().catch(() => {});
  api.storage.onChanged.addListener((changes, area) => {
    if (area === "local" && (changes.showVideo || changes[siteKey])) refreshPreferences().catch(() => {});
  });

  let floating = null;
  function openMediaPanel() {
    if (floating?.isConnected) {
      floating.shadowRoot.querySelector("button").focus();
      return;
    }
    const host = document.createElement("div");
    host.setAttribute("data-aura-media-panel", "");
    host.style.cssText =
      "all:initial!important;position:fixed!important;right:14px!important;bottom:14px!important;z-index:2147483647!important;";
    const shadow = host.attachShadow({ mode: "open" });
    element("style", shadow).textContent =
      ":host{color-scheme:light dark}*{box-sizing:border-box}" +
      "section{font:13px/1.45 'Segoe UI',sans-serif;width:min(360px,calc(100vw - 28px));background:light-dark(#fff,#191a28);color:light-dark(#191c32,#f2f1ff);padding:14px;border:1px solid #928eb66b;border-radius:14px;box-shadow:0 4px 30px #16132f60}" +
      "header,footer{display:flex;align-items:center;gap:6px}strong{flex:1;font-size:15px}button{font:inherit;font-weight:600;padding:6px 9px;cursor:pointer;background:light-dark(#efedf9,#2c2a41);color:inherit;border:0;border-radius:6px}" +
      "button:focus-visible{outline:2px solid #7566f0}button:disabled{opacity:.5;cursor:default}footer button:last-child{background:#5946d8;color:white;margin-left:auto}" +
      ".results{overflow:auto;max-height:min(235px,40vh);margin:9px 0}label{display:flex;gap:7px;align-items:center;padding:4px}label span{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}" +
      "output{display:block;margin:7px 0;font-size:12px;overflow-wrap:anywhere;color:light-dark(#4b4765,#c5bfe6)}";
    const panel = element("section", shadow);
    panel.setAttribute("role", "dialog");
    panel.setAttribute("aria-label", "Aura media on this page");
    const header = element("header", panel);
    element("strong", header, "Media on this page");
    const refresh = element("button", header, "Refresh");
    const dismiss = element("button", header, "Close");
    const list = element("div", panel);
    list.className = "results";
    const result = element("output", panel);
    result.setAttribute("role", "status");
    const footer = element("footer", panel);
    const all = element("button", footer, "Select all");
    const send = element("button", footer, "Send selected");
    let choices = [];
    let pending = false;
    const count = () => {
      const picked = choices.filter((entry) => entry.checked).length;
      send.disabled = pending || picked === 0;
      result.textContent = picked + " selected · " + choices.length + " found";
      all.textContent = choices.length && picked === choices.length ? "Clear selection" : "Select all";
      all.disabled = choices.length === 0;
    };
    function scan() {
      choices = [];
      list.replaceChildren();
      const urls = globalThis.auraScan("media").filter(Aura.downloadable);
      for (const link of urls) {
        const row = element("label", list);
        const box = element("input", row);
        box.type = "checkbox";
        box.value = link;
        box.onchange = count;
        choices.push(box);
        const url = new URL(link);
        const name = url.pathname.split("/").pop() || url.hostname;
        element("span", row, name + " · " + url.hostname).title = url.origin + url.pathname;
      }
      count();
      if (!choices.length) result.textContent = "No direct media found. Try playing the media first.";
    }
    refresh.onclick = (event) => {
      if (event.isTrusted && !pending) scan();
    };
    dismiss.onclick = () => host.remove();
    shadow.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        host.remove();
      }
    });
    all.onclick = (event) => {
      if (!event.isTrusted) return;
      const checked = !choices.every((entry) => entry.checked);
      for (const entry of choices) entry.checked = checked;
      count();
    };
    send.onclick = async (event) => {
      if (!event.isTrusted || pending) return;
      const selected = choices.filter((entry) => entry.checked);
      if (!selected.length) return;
      pending = true;
      refresh.disabled = true;
      count();
      result.textContent = "Sending to Aura…";
      try {
        const reply = await api.runtime.sendMessage({
          action: "downloadBatch",
          urls: selected.map((entry) => entry.value),
        });
        if (!reply?.ok) throw Error(reply?.error || "The desktop bridge did not respond.");
        for (const entry of selected) entry.checked = false;
        count();
        result.textContent = selected.length + " sent to Aura.";
      } catch (error) {
        result.textContent = error.message;
      } finally {
        pending = false;
        refresh.disabled = false;
        send.disabled = !choices.some((entry) => entry.checked);
      }
    };
    floating = host;
    document.documentElement.append(host);
    scan();
    refresh.focus();
  }

  api.runtime.onMessage.addListener((message, sender, respond) => {
    if (sender.id !== api.runtime.id || window !== window.top) return;
    if (message?.action === "checkMediaPanel") respond({ ok: true });
    if (message?.action === "openMediaPanel") {
      openMediaPanel();
      respond({ ok: true });
    }
  });
})();
