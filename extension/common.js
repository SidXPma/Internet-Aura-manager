"use strict";

const Aura = (() => {
  const api = globalThis.browser || chrome;
  const host = "com.internet_aura.manager";
  const storeBuild = false;

  function url(raw) {
    if (typeof raw !== "string" || raw.length > 8192) return null;
    try {
      const value = new URL(raw);
      return /^https?:$/.test(value.protocol) && !value.username && !value.password ? value : null;
    } catch {
      return null;
    }
  }

  function downloadable(raw) {
    const value = url(raw);
    if (!value) return false;
    return (
      !storeBuild ||
      (!/(^|\.)(youtube\.com|youtube-nocookie\.com|youtu\.be|googlevideo\.com)$/i.test(value.hostname) &&
        !/\.(m3u8|mpd)$/i.test(value.pathname))
    );
  }

  function siteKey(raw) {
    const site = url(raw)?.hostname;
    return site ? "site:" + site : null;
  }

  async function settings(raw) {
    const key = siteKey(raw);
    const values = await api.storage.local.get([
      "automatic",
      "destination",
      "showVideo",
      ...(key ? [key] : []),
    ]);
    const site = values[key] || {};
    return {
      automatic: site.automatic ?? values.automatic ?? false,
      showVideo: site.showVideo ?? values.showVideo ?? true,
      destination: values.destination || "",
      site,
    };
  }

  async function request(message) {
    const reply = await api.runtime.sendNativeMessage(host, message);
    if (!reply?.ok) throw Error(reply?.error || "Aura could not accept the request.");
    return reply;
  }

  async function add(urls, { kind = null, quality = 0, destination = "" } = {}) {
    if (storeBuild && ["video", "youtube", "hls"].includes(kind))
      throw Error("This store package sends direct files and images.");
    if (!urls.length || urls.length > 500 || !urls.every(downloadable))
      throw Error("Choose up to 500 direct HTTP or HTTPS links.");
    return request({ action: "add", urls, quality, kind, ...(destination ? { destination } : {}) });
  }

  return { api, url, siteKey, settings, request, add, downloadable, storeBuild };
})();
