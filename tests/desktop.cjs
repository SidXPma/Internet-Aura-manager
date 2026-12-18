const { chromium } = require("playwright-core"),
  cp = require("child_process"),
  fs = require("fs"),
  path = require("path"),
  http = require("http"),
  assert = require("assert/strict"),
  crypto = require("crypto");
fs.mkdirSync(".lab", { recursive: true });
const root = fs.mkdtempSync(path.resolve(".lab/qa-")),
  data = Buffer.alloc(5 * 1024 * 1024 + 67);
for (let i = 0; i < data.length; i++) data[i] = (i * 17 + (i % 323)) % 256;
const hash = crypto.createHash("sha256").update(data).digest("hex"),
  reqs = [],
  delay = (ms) => new Promise((r) => setTimeout(r, ms));
let version = 1,
  fail = true;
let activeRanges = 0,
  firstRejected = 0,
  retryStarted = 0;
// Small stored ZIP fixtures generated once with zipfile. The second has a traversal entry.
const zipFixtures = {
  "archive-ok.zip": Buffer.from(
    "UEsDBBQAAAAAAChUkV3hPR3rDAAAAAwAAAAJAAAAbm90ZXMudHh0dGVzdCBwYXlsb2FkUEsBAhQAFAAAAAAAKFSRXeE9HesMAAAADAAAAAkAAAAAAAAAAAAAAIABAAAAAG5vdGVzLnR4dFBLBQYAAAAAAQABADcAAAAzAAAAAAA=",
    "base64",
  ),
  "archive-bad.zip": Buffer.from(
    "UEsDBBQAAAAAAChUkV3hPR3rDAAAAAwAAAAOAAAALi4vZXNjYXBlZC50eHR0ZXN0IHBheWxvYWRQSwECFAAUAAAAAAAoVJFd4T0d6wwAAAAMAAAADgAAAAAAAAAAAAAAgAEAAAAALi4vZXNjYXBlZC50eHRQSwUGAAAAAAEAAQA8AAAAOAAAAAAA",
    "base64",
  ),
};
const server = http.createServer((req, res) => {
  const url = req.url.slice(1),
    range = req.headers.range;
  let start = 0,
    end = data.length - 1;
  const buf = url === "change.zip" && version === 2 ? Buffer.alloc(data.length, 12) : data;
  reqs.push([url, range, version]);
  if (url === "limited.zip") {
    if (range === "bytes=0-0") {
      if (firstRejected && !retryStarted) retryStarted = Date.now();
    } else if (activeRanges >= 2) {
      firstRejected ||= Date.now();
      res.writeHead(429, { "Retry-After": "2" });
      res.end();
      return;
    } else {
      activeRanges++;
      res.once("close", () => activeRanges--);
    }
  }
  if (zipFixtures[url]) {
    res.writeHead(200, { "Content-Length": zipFixtures[url].length });
    return res.end(zipFixtures[url]);
  }
  if (url === "expired.bin") {
    res.writeHead(410);
    return res.end();
  }
  if (url.startsWith("bad")) {
    res.writeHead(404);
    return res.end();
  }
  if (url.startsWith("redirect")) {
    res.writeHead(302, { Location: "/test.zip" });
    return res.end();
  }
  if (url.startsWith("zero")) {
    res.writeHead(200, { "Content-Length": 0 });
    return res.end();
  }
  if (url.startsWith("retry") && fail) {
    fail = false;
    res.writeHead(503);
    return res.end();
  }
  const headers = {
    "Content-Type": "application/octet-stream",
    ETag: '"v' + (url === "change.zip" ? version : 1) + '"',
  };
  if (url.startsWith("advertised-")) {
    const digest = url === "advertised-ok.bin" ? Buffer.from(hash, "hex") : Buffer.alloc(32);
    headers["Repr-Digest"] = "sha-256=:" + digest.toString("base64") + ":";
  }
  if (url === "disposition") headers["Content-Disposition"] = "attachment; filename*=UTF-8''file%20name.bin";
  let status = 200;
  if (range && !url.startsWith("single") && !url.startsWith("unknown")) {
    let m = /bytes=(\d+)-(\d+)/.exec(range);
    start = +m[1];
    end = +m[2];
    status = 206;
    headers["Content-Range"] =
      "bytes " + (url === "wrong.zip" && end ? start + 1 : start) + "-" + end + "/" + buf.length;
  }
  if (!url.startsWith("unknown")) headers["Content-Length"] = end - start + 1;
  res.writeHead(status, headers);
  function pump() {
    if (res.destroyed) return;
    let off = Math.min(end + 1, start + 16384);
    res.write(buf.subarray(start, off));
    start = off;
    if (start > end) return res.end();
    setTimeout(pump, url === "change.zip" || url === "pause.zip" ? 22 : 2);
  }
  pump();
});
let child, browser, page;
const pageErrors = [];
async function start() {
  const port = 15000 + Math.floor(Math.random() * 3000);
  child = cp.spawn(path.resolve(process.env.AURA_EXE || "target/release/aura.exe"), [], {
    windowsHide: true,
    env: {
      ...process.env,
      AURA_DATA_DIR: root,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port,
    },
  });
  child.on("exit", (c) => console.log("Exit", c));
  for (let i = 0; i < 80 && !browser; i++) {
    try {
      if ((await fetch("http://127.0.0.1:" + port + "/json/list")).ok)
        browser = await chromium.connectOverCDP("http://127.0.0.1:" + port);
    } catch {}
    await delay(120);
  }
  if (!browser) throw Error("No WebView");
  page =
    browser.contexts()[0].pages()[0] || (await browser.contexts()[0].waitForEvent("page", { timeout: 5000 }));
  page.on("pageerror", (e) => {
    pageErrors.push(e.message);
    console.log("ERROR", e);
  });
  page.on("console", (e) => console.log("LOG", e.text()));
  page.setDefaultTimeout(8000);
  await delay(600);
  console.log("Testing WebView2 with data in", root);
  await page.waitForFunction(() => document.querySelector("#destination")?.innerText);
}
async function stop() {
  if (page)
    await page.evaluate(() => window.ipc.postMessage(JSON.stringify({ action: "close" }))).catch(() => {});
  if (browser) await browser.close().catch(() => {});
  if (child && child.exitCode == null)
    await Promise.race([new Promise((r) => child.once("exit", r)), delay(2000)]);
  if (child && child.exitCode == null) child.kill();
  page = null;
  browser = null;
  child = null;
}
const click = (sel) => page.locator(sel).first().click(),
  shot = (f) => page.screenshot({ path: ".lab/" + f + ".png" });
const state = () => page.evaluate(() => jobs),
  waitFor = async (f) => {
    for (let i = 0; i < 160; i++) {
      let s = await state();
      if (f(s)) return s;
      await delay(150);
    }
    throw Error("Timeout waiting for " + f);
  };
async function run() {
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const url = "http://127.0.0.1:" + server.address().port + "/";
  await start();
  await shot("empty");
  await click("[data-cmd=prefs]");
  await page.fill("#folder", root);
  await page.fill("#parallel", "2");
  await click("[type=submit]");
  await page.waitForFunction((dir) => settings.folder === dir, root);
  const add = async (files) => {
    await click("header [data-cmd=add]");
    await page.fill("#urls", files.map((f) => url + f).join("\n"));
    await click("[type=submit]");
    await page.waitForFunction(() => !document.querySelector("dialog").open);
  };
  await add([
    "pause.zip",
    "change.zip",
    "single.mp4",
    "wrong.zip",
    "retry.bin",
    "bad.txt",
    "zero.mp3",
    "unknown.pdf",
    "disposition",
    "redirect",
    "single.mp4?mirror",
    "single.mp4",
  ]);
  await waitFor((s) => s[0]?.done > 100000 && s[1]?.done > 100000);
  await click("#bulk");
  await waitFor((s) => s.every((j) => j.status === "paused"));
  await shot("paused");
  const before = await state();
  await stop();
  version = 2;
  await start();
  await click("[data-cmd=theme]");
  await page.waitForFunction(() => settings.dark);
  await click("#bulk");
  await waitFor((s) => s[0]?.done > before[0].done && s[1]?.done > 300000);
  await shot("dark");
  await click(".item strong");
  await shot("detail");
  await click(".close");
  const final = await waitFor((s) => s.every((j) => ["failed", "complete"].includes(j.status)));
  console.log(
    "results",
    final.map((j) => [j.status, j.name, j.error]),
  );
  await shot("complete");
  for (const j of final) {
    if (j.name === "bad.txt") {
      assert.equal(j.status, "failed");
      continue;
    }
    assert.equal(j.status, "complete");
    assert.ok(
      fs
        .readFileSync(path.join(root, j.name))
        .equals(
          j.name === "change.zip"
            ? Buffer.alloc(data.length, 12)
            : j.name === "zero.mp3"
              ? Buffer.alloc(0)
              : data,
        ),
      j.name,
    );
  }
  assert.equal(final[10].name, "single (1).mp4");
  assert.equal(final[8].name, "file name.bin");
  assert.equal(final.length, 11);
  const resumed = reqs.filter(([file, range, v]) => file === "pause.zip" && v === 2 && range !== "bytes=0-0");
  assert.ok(resumed.length > 1);
  assert.ok(resumed.every(([, range]) => !range.startsWith("bytes=0-")));
  assert.ok(
    reqs.some(([file, range, v]) => file === "change.zip" && v === 2 && /^bytes=0-[1-9]/.test(range)),
  );
  // A failed hash must never produce a final file. Exercise the accepted case, too.
  const signed = async (file, expected, scheduled = 0) => {
    await page.evaluate(
      ({ link, dir, expected, scheduled }) => send("add", { urls: [link], folder: dir, expected, scheduled }),
      { link: url + file, dir: root, expected, scheduled },
    );
  };
  await signed("wrong-hash.bin", "0".repeat(64));
  await waitFor((s) => s.at(-1).error.includes("SHA-256"));
  assert.ok(!fs.existsSync(path.join(root, "wrong-hash.bin")));
  const scheduled = Math.floor(Date.now() / 1000) + 3;
  await signed("verified.bin", hash, scheduled);
  await waitFor((s) => s.at(-1).scheduled === scheduled);
  assert.ok(!reqs.some(([v]) => v === "verified.bin"));
  await waitFor((s) => s.at(-1).status === "complete");
  assert.ok(fs.readFileSync(path.join(root, "verified.bin")).equals(data));
  await page.evaluate(() => send("settings", { settings: { ...settings, limit: 128 } }));
  await page.waitForFunction(() => settings.limit === 128);
  await add(["speed.zip"]);
  await waitFor((s) => s.at(-1).name === "speed.zip" && s.at(-1).done > 0);
  const startTime = Date.now(),
    n = (await state()).at(-1).done;
  await delay(1400);
  const rate = ((await state()).at(-1).done - n) / ((Date.now() - startTime) / 1000);
  console.log("Capped bytes/s", Math.round(rate));
  assert.ok(rate > 0 && rate <= 180 * 1024);
  await page.evaluate(() => send("settings", { settings: { ...settings, limit: 0 } }));
  await waitFor((s) => s.at(-1).status === "complete");
  assert.ok(fs.readFileSync(path.join(root, "speed.zip")).equals(data));
  await add(["limited.zip"]);
  const adaptive = (
    await waitFor((s) => s.at(-1).name === "limited.zip" && ["failed", "complete"].includes(s.at(-1).status))
  ).at(-1);
  assert.equal(adaptive.status, "complete");
  assert.ok(firstRejected && retryStarted - firstRejected >= 1950);
  assert.match(adaptive.summary, /2 connections/);
  assert.ok(fs.readFileSync(path.join(root, "limited.zip")).equals(data));
  console.log("Server throttling", adaptive.summary, "first retry after", retryStarted - firstRejected, "ms");

  const enqueue = (file, options = {}) =>
    page.evaluate(({ url, folder, options }) => send("add", { urls: [url], folder, ...options }), {
      url: url + file,
      folder: root,
      options,
    });
  const last = async (predicate) => (await waitFor((jobs) => predicate(jobs.at(-1)))).at(-1);
  await page.evaluate((link) => window.receive({ type: "openAdd", text: link }), url + "verified.bin");
  const beforeDuplicate = (await state()).length;
  await page.click("#transferSettings summary");
  await page.fill("#hash", hash);
  await click("[type=submit]");
  await page.waitForFunction(() => $("error").textContent.includes("already in the queue"));
  assert.equal((await state()).length, beforeDuplicate);
  await page.locator("#allowDuplicate").evaluate((el) => {
    el.closest("details").open = true;
  });
  await page.check("#allowDuplicate");
  await click("[type=submit]");
  await last((j) => j.name === "verified (1).bin" && j.status === "complete");

  const ruleFolder = path.join(root, "site-output");
  fs.mkdirSync(ruleFolder);
  await click("#more");
  await click("[data-cmd=rules]");
  await click("[data-cmd=ruleAdd]");
  await page.fill("#siteRules [name=host]", "127.0.0.1");
  await page.fill("#siteRules [name=folder]", ruleFolder);
  await page.selectOption("#siteRules [name=priority]", "high");
  await page.check("#siteRules [name=extract]");
  await click("[type=submit]");
  await page.waitForFunction(() => settings.rules?.length === 1);
  await enqueue("archive-ok.zip");
  const archive = await last((j) => j.name === "archive-ok.zip" && !!j.extracted);
  assert.equal(archive.folder, ruleFolder);
  assert.equal(archive.transfer.priority, "high");
  assert.equal(
    fs.readFileSync(path.join(ruleFolder, archive.extracted, "notes.txt"), "utf8"),
    "test payload",
  );
  await enqueue("archive-bad.zip");
  await last((j) => j.name === "archive-bad.zip" && j.summary.includes("Extraction skipped"));
  assert.ok(fs.existsSync(path.join(ruleFolder, "archive-bad.zip")));
  assert.ok(!fs.existsSync(path.join(ruleFolder, "escaped.txt")));

  await enqueue("expired.bin", { smart: { refresh_url: url + "fresh.bin" } });
  await last((j) => j.name === "expired.bin" && j.status === "complete");
  assert.ok(fs.readFileSync(path.join(ruleFolder, "expired.bin")).equals(data));
  await enqueue("bad-old.bin");
  const failed = await last((j) => j.name === "bad-old.bin" && j.status === "failed");
  await page.evaluate((id) => detail(id), failed.id);
  await click("#detail-actions [data-cmd=repair]");
  await page.fill("#repairUrl", url + "new-link.bin");
  await click("[type=submit]");
  await last((j) => j.id === failed.id && j.status === "complete");
  assert.ok(fs.readFileSync(path.join(ruleFolder, "bad-old.bin")).equals(data));

  await page.evaluate(() =>
    send("settings", { settings: { ...settings, parallel: 2, adaptive: false, connections: 4, rules: [] } }),
  );
  await page.waitForFunction(() => settings.rules.length === 0);
  await enqueue("pause-idle-fixture.bin", { transfer: { bandwidth: 256 } });
  await last((j) => j.status === "downloading" && j.parts.length > 1 && j.estimate > 0);
  const slow = (await state()).at(-1);
  await page.evaluate((id) => detail(id), slow.id);
  await page.waitForSelector("#segmentIndex");
  await page.selectOption("#segmentIndex", { index: 1 });
  assert.match(await page.innerText("#segmentReadout"), / \/ /);
  await click(".close");
  await enqueue("idle-only.bin", { smart: { start_when: "idle" } });
  await last((j) => j.name === "idle-only.bin" && j.status === "queued");
  assert.ok(!reqs.some(([file]) => file === "idle-only.bin"));
  await page.evaluate((id) => send("pause", { id }), slow.id);
  await last((j) => j.name === "idle-only.bin" && j.status === "complete");

  await page.keyboard.press("Control+k");
  await page.fill("#paletteQuery", "statistics");
  await page.press("#paletteQuery", "Enter");
  await page.waitForSelector(".daily-stats");
  await click(".close");
  await click("aside [data-cmd=prefs]");
  await click('[data-tab="4"]');
  await page.selectOption("#material", "mica");
  await click("[type=submit]");
  await page.waitForFunction(() => ["mica", "glass"].includes(document.documentElement.dataset.material));
  console.log("Mica preference applied:", await page.locator("html").getAttribute("data-material"));
  await click("aside [data-cmd=prefs]");
  await click('[data-tab="4"]');
  await page.selectOption("#material", "oled");
  await page.fill("#accent", "#168a7d");
  await page.selectOption("#language", "es");
  await page.getByText("Keyboard shortcuts", { exact: true }).click();
  await page.selectOption("#shortcut2", "Ctrl+Shift+K");
  await page.check("#compactOption");
  await page.check("#dashboardOption");
  await page.uncheck("#show_completedOption");
  await click("[type=submit]");
  await page.waitForFunction(
    () => document.documentElement.lang === "es" && document.documentElement.dataset.material === "oled",
  );
  assert.equal(await page.locator("#heading").innerText(), "Todas las descargas");
  assert.equal(await page.locator("html").getAttribute("data-density"), "compact");
  assert.equal(
    await page
      .locator("#rows .item")
      .first()
      .evaluate((el) => getComputedStyle(el).height),
    "49px",
  );
  assert.equal(await page.evaluate(() => settings.interface.accent), "#168a7d");
  await page.waitForSelector("#dashboard .stat-cards");
  assert.equal(await page.locator("#dashboard .stat-cards > div").count(), 2);
  await shot("smart-dashboard");
  await page.keyboard.press("Control+Shift+k");
  await page.waitForSelector("#paletteQuery");
  assert.equal(await page.locator("#dialogTitle").innerText(), "Paleta de comandos");
  await shot("smart-palette");
  await click(".close");
  await page.fill("#search", "host:127.0.0.1 type:archives archive-ok");
  assert.equal(await page.locator("#rows .item").count(), 1);
  console.log(
    "PASS duplicate override, site rules, safe ZIP extraction, link refresh, repair, conditional queue, segments, palette, appearance and search",
  );
  await enqueue("advertised-ok.bin");
  const verified = await last((j) => j.name === "advertised-ok.bin" && j.status === "complete");
  assert.equal(verified.verified_sha256, hash);
  assert.equal(verified.sourceWarning, "This source uses an unencrypted connection.");
  assert.ok(fs.readFileSync(path.join(root, verified.name)).equals(data));
  await enqueue("advertised-wrong.bin");
  const rejected = await last((j) => j.name === "advertised-wrong.bin" && j.status === "failed");
  assert.match(rejected.error, /SHA-256 mismatch/);
  assert.equal(fs.existsSync(path.join(root, rejected.name)), false);

  await page.evaluate(() => send("settings", { settings: { ...settings, local_api: true } }));
  const apiFile = path.join(root, "api.json");
  for (let i = 0; i < 80 && !fs.existsSync(apiFile); i++) await delay(75);
  const { endpoint, token } = JSON.parse(fs.readFileSync(apiFile, "utf8"));
  assert.match(endpoint, /^http:\/\/127\.0\.0\.1:\d+\/v1$/);
  const apiHeaders = { Authorization: "Bearer " + token, "Content-Type": "application/json" };
  assert.equal((await fetch(endpoint + "/jobs")).status, 401);
  assert.equal((await fetch(endpoint + "/jobs", { headers: { ...apiHeaders, Origin: "https://example.org" } })).status, 401);
  const jobResponse = await fetch(endpoint + "/jobs", { headers: apiHeaders });
  assert.equal(jobResponse.status, 200);
  assert.ok((await jobResponse.json()).jobs.some((job) => job.id === verified.id));
  const apiRequest = (body) => fetch(endpoint + "/queue", { method: "POST", headers: apiHeaders, body: JSON.stringify(body) });
  assert.equal((await apiRequest({ action: "add", urls: ["file:///C:/a.txt"] })).status, 400);
  assert.deepEqual(await (await apiRequest({ action: "add", urls: [url + "api-added.bin"] })).json(), { added: 1 });
  await last((job) => job?.name === "api-added.bin" && job.status === "complete");

  await page.evaluate(() => send("settings", { settings: { ...settings, local_api: false, privacy_mode: true } }));
  await page.waitForFunction(() => settings.privacy_mode && jobs.every((job) => job.status !== "complete"));
  assert.equal(fs.existsSync(apiFile), false);
  assert.ok(fs.existsSync(path.join(root, "api-added.bin")));
  assert.ok(JSON.parse(fs.readFileSync(path.join(root, "queue.json"), "utf8")).jobs.every((job) => job.status !== "complete"));
  console.log("PASS automatic checksum acceptance and rejection, local API authorization, and private history cleanup");
  assert.deepEqual(pageErrors, []);
  console.log("PASSED", reqs.length, hash);
}
run()
  .catch(async (e) => {
    console.error(e);
    if (page) {
      await shot("failure").catch(() => {});
      console.log(
        await state()
          .then((s) => s.map((j) => [j.name, j.status, j.error]))
          .catch(() => null),
      );
    }
    process.exitCode = 1;
  })
  .finally(async () => {
    await stop();
    server.closeAllConnections();
    server.close();
  });
