const { chromium } = require("playwright-core");
const { spawn } = require("node:child_process");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const crypto = require("node:crypto");

const size = 4 * 1024 * 1024 + 161;
const slowSize = 96 * 1024 * 1024;
const payload = Buffer.alloc(size);
for (let i = 0; i < size; i++) payload[i] = (i * 17 + (i >> 15)) % 251;
const sha = crypto.createHash("sha256").update(payload).digest("hex");
const dest = path.resolve(".lab");
fs.mkdirSync(dest, { recursive: true });
const root = fs.mkdtempSync(path.join(dest, "performance-"));
const ident = ["primary", "mirror"];
const log = [];
const prioritySockets = new Set();
const small = payload.subarray(0, 256 * 1024);
let disconnected = false;
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const slowChunk = Buffer.alloc(16384, 111);

const servers = ident.map((label) =>
  http.createServer((req, res) => {
    const file = req.url.slice(1);
    const range = req.headers.range;
    if (file === "cap.bin" || file.startsWith("priority")) {
      if (file.startsWith("priority")) prioritySockets.add(req.socket);
      log.push({ label, file, range });
      res.writeHead(200, { "Content-Length": small.length });
      return res.end(small);
    }
    const length = file === "too-big.bin" ? 2 ** 50 : file.startsWith("slow") ? slowSize : size;
    const match = /^bytes=(\d+)-(\d+)$/.exec(range || "");
    if (!match) {
      res.writeHead(400);
      return res.end();
    }
    let start = Number(match[1]);
    const end = Number(match[2]);
    log.push({ label, file, start, end, tag: req.headers["if-range"] });
    res.writeHead(206, {
      "Content-Range": "bytes " + start + "-" + end + "/" + length,
      "Content-Length": end - start + 1,
      ETag: '"' + label + '"',
    });
    if (end === 0) {
      if (file === "choose.bin" && label === "primary")
        return setTimeout(() => res.end(payload.subarray(0, 1)), 180);
      return res.end(payload.subarray(0, 1));
    }
    const disconnect = file === "failover.bin" && label === "primary" && !disconnected;
    if (disconnect) disconnected = true;
    const first = start;
    function pump() {
      if (res.destroyed) return;
      if (disconnect && start >= first + 65536) return res.destroy();
      const stop = Math.min(end + 1, start + 16384);
      const bytes = file.startsWith("slow")
        ? slowChunk.subarray(0, stop - start)
        : file === "bad.bin" && label === "mirror"
          ? Buffer.alloc(stop - start, 3)
          : payload.subarray(start, stop);
      res.write(bytes);
      start = stop;
      if (start > end) return res.end();
      setTimeout(pump, file.startsWith("slow") ? 35 : 2);
    }
    pump();
  }),
);
let child, browser, page;
async function start() {
  const port = 33000 + Math.floor(Math.random() * 2000);
  child = spawn(path.resolve(process.env.AURA_EXE || "target/release/aura.exe"), [], {
    windowsHide: true,
    env: {
      ...process.env,
      AURA_DATA_DIR: root,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port,
    },
  });
  for (let n = 0; n < 80 && !browser; n++) {
    try {
      browser = await chromium.connectOverCDP("http://127.0.0.1:" + port, { timeout: 1000 });
    } catch {
      await pause(150);
    }
  }
  assert.ok(browser, "WebView2 did not start");
  const context = browser.contexts()[0];
  page = context.pages()[0] || (await context.waitForEvent("page"));
  await page.waitForFunction(() => window.receive && settings.folder);
}
async function run() {
  await Promise.all(
    servers.map((server) => new Promise((resolve) => server.listen(0, "127.0.0.1", resolve))),
  );
  const [primary, mirror] = servers.map((server) => "http://127.0.0.1:" + server.address().port + "/");
  await start();
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));
  const enqueue = async (file, options = {}) =>
    page.evaluate(({ url, folder, options }) => send("add", { urls: [url], folder, ...options }), {
      url: primary + file,
      folder: root,
      options,
    });
  const wait = async (file, status, timeout = 30000) => {
    const handle = await page.waitForFunction(
      ([file, status]) => jobs.find((j) => j.name === file && (j.status === status || j.status === "failed")),
      [file, status],
      { timeout },
    );
    const result = await handle.jsonValue();
    assert.equal(result.status, status, file + ": " + result.error);
    return result;
  };
  await page.evaluate(
    (folder) =>
      send("settings", { settings: { ...settings, folder, parallel: 1, connections: 4, adaptive: false } }),
    root,
  );
  await page.waitForFunction(() => settings.connections === 4 && settings.parallel === 1);

  // Engage the normal Add dialog for the first mirrored file.
  await page.evaluate((url) => add(url, "file"), primary + "failover.bin");
  await page.click("#transferSettings summary");
  await page.fill("#mirrors", mirror + "failover.bin");
  await page.fill("#hash", sha);
  await page.click("[type=submit]");
  await wait("failover.bin", "complete");
  assert.ok(disconnected);
  assert.ok(fs.readFileSync(path.join(root, "failover.bin")).equals(payload));
  for (const label of ident) {
    assert.ok(
      log.some(
        (e) => e.file === "failover.bin" && e.label === label && e.end > 0 && e.tag === '"' + label + '"',
      ),
    );
  }
  await page.evaluate(() => send("settings", { settings: { ...settings, connections: 1 } }));
  await page.waitForFunction(() => settings.connections === 1);
  await enqueue("choose.bin", { expected: sha, transfer: { mirrors: [mirror + "choose.bin"] } });
  await wait("choose.bin", "complete");
  assert.ok(log.filter((e) => e.file === "choose.bin" && e.end > 0).every((e) => e.label === "mirror"));
  await page.evaluate(() => send("settings", { settings: { ...settings, connections: 4 } }));
  await page.waitForFunction(() => settings.connections === 4);
  await enqueue("bad.bin", { expected: sha, transfer: { mirrors: [mirror + "bad.bin"] } });
  const bad = await wait("bad.bin", "failed");
  assert.match(bad.error, /SHA-256 mismatch/);
  assert.ok(!fs.existsSync(path.join(root, "bad.bin")));
  await enqueue("too-big.bin");
  const huge = await wait("too-big.bin", "failed");
  assert.match(huge.error, /insufficient disk space/);
  assert.ok(!fs.existsSync(path.join(root, ".aura-" + huge.id + ".part")));

  const scheduled = Math.floor(Date.now() / 1000) + 4;
  for (const priority of ["low", "normal", "high"]) {
    await enqueue("priority-" + priority + ".bin", { scheduled, transfer: { priority } });
  }
  await wait("priority-low.bin", "complete");
  assert.deepEqual(
    log.filter((e) => e.file.startsWith("priority")).map((e) => e.file),
    ["priority-high.bin", "priority-normal.bin", "priority-low.bin"],
  );

  assert.ok(prioritySockets.size <= 2, "Reuse the keep-alive connection across queued jobs");
  const started = Date.now();
  await enqueue("cap.bin", { transfer: { bandwidth: 128 } });
  const capped = await wait("cap.bin", "complete");
  assert.equal(capped.transfer.bandwidth, 128);
  assert.ok(Date.now() - started >= 1550, "A 256 KiB file must respect its 128 KiB/s cap");

  await page.evaluate(() => send("settings", { settings: { ...settings, parallel: 2, connections: 16 } }));
  await page.waitForFunction(() => settings.parallel === 2);
  await page.evaluate(({ a, b }) => send("add", { urls: [a, b], folder: settings.folder }), {
    a: primary + "slow-a.bin",
    b: primary + "slow-b.bin",
  });
  await page.waitForFunction(
    () => jobs.filter((j) => j.name.startsWith("slow") && j.active === 8).length === 2,
  );
  const first = await page.evaluate(() => jobs.find((j) => j.name === "slow-a.bin").id);
  await page.evaluate((id) => detail(id), first);
  await page.click("[data-cmd=jobPolicy]");
  await page.selectOption("#jobPriority", "high");
  await page.fill("#jobBandwidth", "1024");
  await page.click("[type=submit]");
  await page.waitForFunction(() => jobs.find((j) => j.name === "slow-a.bin").transfer.bandwidth === 1024);
  await page.evaluate((id) => send("pause", { id }), first);
  await wait("slow-a.bin", "paused");
  await page.waitForFunction(() => jobs.some((j) => j.name === "slow-b.bin" && j.active > 8));

  await page.click("aside [data-cmd=prefs]");
  await page.click('[data-tab="3"]');
  await page.check("#low_memoryOption");
  await page.click("[type=submit]");
  await page.waitForFunction(() => settings.low_memory);
  assert.deepEqual(pageErrors, []);
  console.log(
    "PASS mirror failover, hash rejection, disk preflight, priorities, bandwidth, adaptive queue allocation and performance settings",
  );
}
run()
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  })
  .finally(async () => {
    if (page) await page.evaluate(() => send("close")).catch(() => {});
    if (browser) await browser.close().catch(() => {});
    if (child?.exitCode === null) {
      for (let i = 0; i < 40 && child.exitCode === null; i++) await pause(100);
      if (child.exitCode === null) child.kill();
    }
    for (const server of servers) {
      server.closeAllConnections();
      server.close();
    }
  });
