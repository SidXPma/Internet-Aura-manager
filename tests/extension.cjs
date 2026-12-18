const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const crypto = require("node:crypto");
const source = ["common.js", "background.js"]
  .map((name) => fs.readFileSync("extension/" + name, "utf8"))
  .join("\n");
const manifest = require("../extension/manifest.json");
test("unpacked extension ID matches the native host", () => {
  const id = crypto
    .createHash("sha256")
    .update(Buffer.from(manifest.key, "base64"))
    .digest("hex")
    .slice(0, 32)
    .replace(/./g, (n) => String.fromCharCode(97 + parseInt(n, 16)));
  assert.ok(fs.readFileSync("src/browser.rs", "utf8").includes("chrome-extension://" + id + "/"));
});
async function handoff({
  automatic = true,
  reply = { ok: true },
  item = {},
  offline = false,
  site = {},
  destination = "",
} = {}) {
  const calls = [];
  let handler;
  const ignore = { addListener: () => {} };
  const download = {
    url: "https://example.org/a.zip",
    state: "in_progress",
    id: 12,
    danger: "safe",
    ...item,
  };
  const api = {
    runtime: {
      onInstalled: ignore,
      onMessage: ignore,
      sendNativeMessage: async (host, data) => {
        assert.equal(host, "com.internet_aura.manager");
        assert.deepEqual([...data.urls], [download.url]);
        assert.equal(data.destination || "", destination);
        calls.push("send");
        if (offline) throw Error("No native host");
        return reply;
      },
    },
    storage: { local: { get: async () => ({ automatic, destination, ...site }), set: async () => {} } },
    action: { setBadgeText: async () => {}, setBadgeBackgroundColor: async () => {} },
    contextMenus: { onClicked: ignore },
    downloads: {
      onCreated: { addListener: (f) => (handler = f) },
      pause: async () => calls.push("pause"),
      resume: async () => calls.push("resume"),
      cancel: async () => calls.push("cancel"),
      search: async () => [{ ...download, paused: true }],
    },
  };
  vm.runInNewContext(source, { chrome: api, URL });
  await handler(download);
  return calls;
}
test("only cancel after acknowledgement", async () => {
  assert.deepEqual(await handoff(), ["pause", "send", "cancel"]);
});
test("resume browser download when the host is missing or rejects the job", async () => {
  assert.deepEqual(await handoff({ offline: true }), ["pause", "send", "resume"]);
  assert.deepEqual(await handoff({ reply: { ok: false } }), ["pause", "send", "resume"]);
});
test("leave opted-out, non-direct, private and flagged downloads alone", async () => {
  assert.deepEqual(await handoff({ automatic: false }), []);
  for (const item of [
    { incognito: true },
    { danger: "uncommon" },
    { url: "blob:https://example.org/0" },
    { state: "complete" },
    { paused: true },
    { byExtensionId: "abc" },
  ]) {
    assert.deepEqual(await handoff({ item }), []);
  }
});

test("site rules override the global browser handoff setting", async () => {
  const item = { referrer: "https://source.example/page" };
  assert.deepEqual(await handoff({ item, site: { "site:source.example": { automatic: false } } }), []);
  assert.deepEqual(
    await handoff({
      item,
      automatic: false,
      site: { "site:source.example": { automatic: true } },
      destination: "downloads",
    }),
    ["pause", "send", "cancel"],
  );
});

test("only a tab in this extension can send a video or look up formats", async () => {
  let listener;
  const sent = [];
  const ignore = { addListener() {} };
  const chrome = {
    runtime: {
      id: "aura",
      onInstalled: ignore,
      onMessage: {
        addListener(fn) {
          listener = fn;
        },
      },
      async sendNativeMessage(host, payload) {
        assert.equal(host, "com.internet_aura.manager");
        sent.push(payload);
        return { ok: true, levels: [{ value: 2160 }] };
      },
    },
    contextMenus: { onClicked: ignore },
    downloads: { onCreated: ignore },
    storage: {
      local: { get: async () => ({ destination: "desktop", "site:example.org": { showVideo: false } }) },
    },
  };
  vm.runInNewContext(source, { chrome, URL });
  const sender = { id: "aura", url: "https://example.org/", tab: { id: 7 } };
  const message = { action: "downloadVideo", url: "https://youtu.be/aqz-KE-bpKQ", quality: 2160, page: true };
  assert.equal(
    listener(message, { ...sender, id: "other" }, () => assert.fail()),
    undefined,
  );
  assert.equal(
    listener(message, { ...sender, tab: null }, () => assert.fail()),
    undefined,
  );
  for (const invalid of [
    { url: "javascript:void(0)" },
    { url: "file:///path" },
    { quality: -1 },
    { quality: "best" },
    { quality: 65536 },
  ]) {
    const reply = await new Promise((resolve) => listener({ ...message, ...invalid }, sender, resolve));
    assert.equal(reply.ok, false);
  }
  assert.equal(sent.length, 0);
  const lookup = await new Promise((resolve) =>
    listener({ ...message, action: "qualities" }, sender, resolve),
  );
  assert.equal(lookup.levels[0].value, 2160);
  const queued = await new Promise((resolve) => listener(message, sender, resolve));
  assert.equal(queued.ok, true);
  assert.equal(sent[0].action, "qualities");
  assert.equal(sent[1].kind, "video");
  assert.equal(sent[1].quality, 2160);
  assert.equal(sent[1].destination, "desktop");
  const site = await new Promise((resolve) => listener({ action: "sitePreferences" }, sender, resolve));
  assert.equal(site.showVideo, false);
  const batch = await new Promise((resolve) =>
    listener({ action: "downloadBatch", urls: ["https://example.org/sample.webp"] }, sender, resolve),
  );
  assert.equal(batch.ok, true);
  assert.equal(sent[2].destination, "desktop");
  const rejected = await new Promise((resolve) =>
    listener({ action: "downloadBatch", urls: ["file:///C:/test.txt"] }, sender, resolve),
  );
  assert.equal(rejected.ok, false);
  assert.equal(sent.length, 3);
});
test("manifest scripts and popup scripts parse and ship in the executable", () => {
  const rust = fs.readFileSync("src/browser.rs", "utf8");
  const assets = [
    ...manifest.content_scripts.flatMap((x) => x.js),
    manifest.background.service_worker,
    "popup.js",
  ];
  for (const name of assets) {
    new vm.Script(fs.readFileSync("extension/" + name, "utf8"));
    assert.ok(rust.includes("../extension/" + name));
  }
  assert.equal(manifest.author, "Sidhant");
});
test("refresh unpacked files only once for a newer native host", async () => {
  let alarm,
    version = manifest.version,
    count = 0;
  const state = {},
    ignore = { addListener() {} };
  const chrome = {
    alarms: {
      onAlarm: {
        addListener(fn) {
          alarm = fn;
        },
      },
    },
    runtime: {
      onStartup: ignore,
      onInstalled: ignore,
      onMessage: ignore,
      getManifest: () => manifest,
      reload() {
        count++;
      },
      async sendNativeMessage(host, request) {
        assert.equal(request.action, "version");
        return { ok: true, version };
      },
    },
    downloads: { onCreated: ignore },
    contextMenus: { onClicked: ignore },
    storage: { local: { get: async () => state, set: async (obj) => Object.assign(state, obj) } },
  };
  vm.runInNewContext(source, { chrome, URL });
  const check = () => alarm({ name: "aura-extension-update" });
  await check();
  for (version of ["0.1.0", "9.1.0-beta", "0.0.99"]) await check();
  assert.equal(count, 0);
  version = "9.1.0";
  await check();
  await check();
  assert.equal(count, 1);
  version = "9.10.1";
  await check();
  assert.equal(count, 2);
  chrome.management = { getSelf: async () => ({ installType: "normal" }) };
  version = "10.0.0";
  await check();
  assert.equal(count, 2);
});
test("image scanner selects loaded and lazy HTTP images without private URLs", () => {
  const document = {
    baseURI: "https://example.org/page",
    images: [
      { currentSrc: "https://example.org/retina.webp#x" },
      { getAttribute: () => "/lazy.jpg" },
      { currentSrc: "https://user:secret@example.org/excluded.png" },
      { currentSrc: "data:image/png;base64,AA" },
      { currentSrc: "https://example.org/retina.webp" },
    ],
    querySelectorAll: (sel) =>
      sel === "a[href]"
        ? [{ href: "https://example.org/linked.png" }, { href: "https://example.org/page.html" }]
        : [],
  };
  const performance = {
    getEntriesByType: () => [
      { name: "https://example.org/rendered?id=4", initiatorType: "img" },
      { name: "https://example.org/favicon.ico", initiatorType: "other" },
    ],
  };
  const context = vm.createContext({ URL, document, performance });
  vm.runInContext(fs.readFileSync("extension/scan.js", "utf8"), context);
  assert.deepEqual(
    [...vm.runInContext('auraScan("images")', context)],
    [
      "https://example.org/retina.webp",
      "https://example.org/lazy.jpg",
      "https://example.org/rendered?id=4",
      "https://example.org/linked.png",
    ],
  );
});
test("Chromium store bundle accepts direct files and excludes streaming handoff", async () => {
  const source = fs
    .readFileSync("extension/common.js", "utf8")
    .replace("const storeBuild = false;", "const storeBuild = true;");
  const messages = [];
  const chrome = {
    runtime: {
      sendNativeMessage: async (host, request) => {
        messages.push(request);
        return { ok: true };
      },
    },
  };
  const context = vm.createContext({ chrome, URL });
  vm.runInContext(source, context);
  const check = (input) => vm.runInContext(input, context);
  await assert.rejects(check('Aura.add(["https://youtu.be/aqz-KE-bpKQ"])'));
  await assert.rejects(check('Aura.add(["https://example.org/video.m3u8"])'));
  await assert.rejects(check('Aura.add(["https://example.org/watch"],{kind:"video"})'));
  await check('Aura.add(["https://example.org/sample.png"])');
  assert.equal(messages.length, 1);
});
