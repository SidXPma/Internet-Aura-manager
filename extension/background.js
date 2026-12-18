"use strict";
if (typeof importScripts === "function") importScripts("common.js");
const { api, url: valid, settings, add, request } = Aura;
api.runtime.onMessage.addListener((message, sender, respond) => {
  if (
    !["downloadVideo", "downloadBatch", "qualities", "sitePreferences"].includes(message?.action) ||
    sender.id !== api.runtime.id ||
    !sender.tab ||
    !valid(sender.url)
  )
    return;
  const site = sender.tab.url || sender.url;
  if (message.action === "sitePreferences") {
    settings(site)
      .then((p) => respond({ ok: true, showVideo: p.showVideo, siteKey: Aura.siteKey(site) }))
      .catch(() => respond({ ok: false }));
    return true;
  }
  if (message.action === "downloadBatch") {
    const urls = message.urls;
    if (!Array.isArray(urls) || !urls.length || urls.length > 500 || !urls.every(valid)) {
      respond({ ok: false, error: "Choose up to 500 direct HTTP or HTTPS links." });
      return;
    }
    settings(site)
      .then(({ destination }) => add(urls, { destination }))
      .then(respond)
      .catch((error) => respond({ ok: false, error: error.message }));
    return true;
  }
  const { url, quality } = message;
  if (Aura.storeBuild && (message.page === true || message.action === "qualities")) {
    respond({ ok: false, error: "Use the store extension for direct files and images." });
    return;
  }
  if (
    typeof url !== "string" ||
    url.length > 8192 ||
    !valid(url) ||
    !Number.isInteger(quality) ||
    quality < 0 ||
    quality > 32768
  ) {
    respond({ ok: false, error: "Unsupported video link or quality." });
    return;
  }
  const pending =
    message.action === "qualities"
      ? request({ action: "qualities", url })
      : settings(site).then(({ destination }) =>
          add([url], { quality, kind: message.page === true ? "video" : null, destination }),
        );
  pending
    .then((reply) => respond(reply))
    .catch((e) =>
      respond({
        ok: false,
        error: /native|host/i.test(e.message) ? "Open Aura and enable the browser bridge." : e.message,
      }),
    );
  return true;
});
api.runtime.onInstalled.addListener(() => {
  api.contextMenus.removeAll(() => {
    api.contextMenus.create({
      id: "aura-link",
      title: "Download with Internet Aura Manager",
      contexts: ["link"],
      targetUrlPatterns: ["http://*/*", "https://*/*"],
    });
    api.contextMenus.create({
      id: "aura-media",
      title: "Save media with Internet Aura Manager",
      contexts: ["image", "audio", "video"],
      targetUrlPatterns: ["http://*/*", "https://*/*"],
    });
  });
});
async function badge(message) {
  await api.storage.local.set({ lastError: message });
  await api.action.setBadgeBackgroundColor({ color: "#c23b53" });
  await api.action.setBadgeText({ text: message ? "!" : "" });
}
api.contextMenus.onClicked.addListener(async (info) => {
  try {
    const url = info.menuItemId === "aura-link" ? info.linkUrl : info.srcUrl;
    const { destination } = await settings(info.pageUrl || url);
    await add([url], { destination });
    await badge("");
  } catch (e) {
    await badge("Could not send the link. " + e.message);
  }
});
api.downloads.onCreated.addListener(async (item) => {
  if (
    item.incognito ||
    item.byExtensionId ||
    item.state !== "in_progress" ||
    item.paused ||
    (item.danger && item.danger !== "safe") ||
    !Aura.downloadable(item.finalUrl || item.url)
  )
    return;
  const { automatic, destination } = await settings(
    valid(item.referrer) ? item.referrer : item.finalUrl || item.url,
  );
  if (!automatic) return;
  try {
    await api.downloads.pause(item.id);
  } catch {
    return;
  }
  try {
    const [current] = await api.downloads.search({ id: item.id });
    if (!current?.paused || current.state !== "in_progress") return;
    await add([current.finalUrl || current.url], { destination });
  } catch (e) {
    await api.downloads.resume(item.id).catch(() => {});
    await badge("Handoff failed. Check the browser download. " + e.message);
    return;
  }
  try {
    await api.downloads.cancel(item.id);
    await badge("");
  } catch {
    await badge("Sent to the manager. Check for a duplicate browser download.");
  }
});

// The installed app refreshes the unpacked files on disk. Reload at most once
// per host version, including when a user loaded a separate copy of the ZIP.
const UPDATE_ALARM = "aura-extension-update";
async function refreshExtension() {
  if (Aura.storeBuild) return;
  try {
    if (api.management?.getSelf && (await api.management.getSelf()).installType !== "development") return;
    const reply = await request({ action: "version" });
    if (!reply?.ok || !/^\d+\.\d+\.\d+$/.test(reply.version)) return;
    const current = api.runtime.getManifest().version.split(".").map(Number);
    const next = reply.version.split(".").map(Number);
    const i = next.findIndex((v, k) => v !== current[k]);
    if (i < 0 || next[i] < current[i]) return;
    const { reloadAttempt } = await api.storage.local.get("reloadAttempt");
    if (reloadAttempt === reply.version) return;
    await api.storage.local.set({ reloadAttempt: reply.version });
    api.runtime.reload();
  } catch {
    // Bridge disabled, disconnected or unavailable. Try again on the next alarm.
  }
}
if (api.alarms) {
  const schedule = () => api.alarms.create(UPDATE_ALARM, { periodInMinutes: 360 });
  api.runtime.onInstalled.addListener(schedule);
  api.runtime.onStartup.addListener(() => {
    schedule();
    return refreshExtension();
  });
  api.alarms.onAlarm.addListener(({ name }) => name === UPDATE_ALARM && refreshExtension());
}
