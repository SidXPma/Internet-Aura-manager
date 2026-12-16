"use strict";
const api = globalThis.browser || chrome;
const HOST = "com.internet_aura.manager";
function valid(link) {
  try {
    const u = new URL(link);
    return /^https?:$/.test(u.protocol) && !u.username && !u.password;
  } catch {
    return false;
  }
}
async function sendLinks(urls, quality = 0, kind = null) {
  if (!urls.length || !urls.every(valid)) throw Error("Use direct HTTP or HTTPS links.");
  const reply = await api.runtime.sendNativeMessage(HOST, { action: "add", urls, quality, kind });
  if (!reply?.ok) throw Error(reply?.error || "Manager did not accept the download.");
}
api.runtime.onMessage.addListener((message, sender, respond) => {
  if (
    !["downloadVideo", "qualities"].includes(message?.action) ||
    sender.id !== api.runtime.id ||
    !sender.tab ||
    !valid(sender.url)
  )
    return;
  const { url, quality } = message;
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
  const request =
    message.action === "qualities"
      ? api.runtime.sendNativeMessage(HOST, { action: "qualities", url })
      : sendLinks([url], quality, message.page === true ? "video" : null).then(() => ({ ok: true }));
  request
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
    await sendLinks([info.menuItemId === "aura-link" ? info.linkUrl : info.srcUrl]);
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
    !valid(item.finalUrl || item.url)
  )
    return;
  const { automatic } = await api.storage.local.get("automatic");
  if (!automatic) return;
  try {
    await api.downloads.pause(item.id);
  } catch {
    return;
  }
  try {
    const [current] = await api.downloads.search({ id: item.id });
    if (!current?.paused || current.state !== "in_progress") return;
    await sendLinks([current.finalUrl || current.url]);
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
  try {
    const reply = await api.runtime.sendNativeMessage(HOST, { action: "version" });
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
