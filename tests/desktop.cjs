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
  page.on("pageerror", (e) => console.log("ERROR", e));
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
