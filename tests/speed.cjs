// Run with the same NODE_PATH and AURA_EXE as tests/desktop.cjs.
// Exercise the actual Windows release against a local server with known limits.
const { chromium } = require("playwright-core");
const { spawn } = require("node:child_process");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const crypto = require("node:crypto");
const { setTimeout: wait } = require("node:timers/promises");

const MiB = 1024 ** 2;
const payload = crypto.randomBytes(16 * MiB);
const digest = (bytes) => crypto.createHash("sha256").update(bytes).digest("hex");
const expected = digest(payload);
const exe = path.resolve(process.env.AURA_EXE || "dist/Internet Aura Manager.exe");
fs.mkdirSync(".lab", { recursive: true });
const root = fs.mkdtempSync(path.resolve(".lab/speed-"));
const results = [];
let trial, app, browser, page;

// Accumulate a byte budget from elapsed time. The shared case divides the same
// total budget across all active ranges, independent of their number.
const server = http.createServer((req, res) => {
  const run = trial;
  run.start ??= performance.now();
  const match = /^bytes=(\d+)-(\d+)$/.exec(req.headers.range || "");
  const partial = match && run.mode !== "no-ranges";
  let pos = partial ? Number(match[1]) : 0;
  const end = partial ? Number(match[2]) + 1 : payload.length;
  const headers = { "Content-Length": end - pos, ETag: '"bench-v1"' };
  if (partial) headers["Content-Range"] = "bytes " + pos + "-" + (end - 1) + "/" + payload.length;
  res.writeHead(partial ? 206 : 200, headers);
  if (end === 1) return res.end(payload.subarray(0, 1));
  run.active++;
  run.peak = Math.max(run.peak, run.active);
  let prev = performance.now(),
    credit = 0;
  const pump = setInterval(() => {
    const now = performance.now();
    const rate = run.mode === "shared" ? (8 * MiB) / run.active : 4 * MiB;
    credit += ((now - prev) * rate) / 1000;
    prev = now;
    if (res.writableNeedDrain || res.destroyed) return;
    const next = Math.min(pos + Math.floor(credit), end);
    if (next === pos) return;
    res.write(payload.subarray(pos, next));
    credit -= next - pos;
    pos = next;
    if (pos === end) {
      clearInterval(pump);
      res.end();
    }
  }, 8);
  res.once("close", () => {
    clearInterval(pump);
    run.active--;
  });
});

async function start() {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  app = spawn(exe, [], {
    windowsHide: true,
    env: {
      ...process.env,
      AURA_DATA_DIR: root,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=0",
    },
  });
  const activePort = path.join(root, "WebView", "EBWebView", "DevToolsActivePort");
  for (let i = 0; i < 150 && !fs.existsSync(activePort); i++) await wait(100);
  const port = Number(fs.readFileSync(activePort, "utf8").split("\n")[0]);
  browser = await chromium.connectOverCDP("http://127.0.0.1:" + port);
  const context = browser.contexts()[0];
  page = context.pages()[0] || (await context.waitForEvent("page"));
  page.setDefaultTimeout(12000);
  await page.waitForFunction(() => document.querySelector("#destination")?.innerText);
}

async function download(mode, connections) {
  await page.evaluate(
    ({ connections, folder }) => {
      send("settings", { settings: { ...settings, folder, connections, limit: 0, parallel: 1 } });
    },
    { connections, folder: root },
  );
  await page.waitForFunction((n) => settings.connections === n && settings.parallel === 1, connections);
  const name = "test-" + results.length + ".bin";
  const file = path.join(root, name);
  const url = "http://127.0.0.1:" + server.address().port + "/" + name;
  trial = { mode, active: 0, peak: 0 };
  const deadline = performance.now() + 30000;
  await page.evaluate(({ url, folder }) => send("add", { urls: [url], folder }), { url, folder: root });
  while (!fs.existsSync(file)) {
    if (performance.now() > deadline) throw Error("Timed out waiting for " + name);
    await wait(5);
  }
  const seconds = (performance.now() - trial.start) / 1000;
  assert.equal(digest(fs.readFileSync(file)), expected);
  await page.waitForFunction((name) => jobs.some((j) => j.name === name && j.status === "complete"), name);
  fs.unlinkSync(file);
  const record = { mode, connections, peak: trial.peak, seconds, MiBps: 16 / seconds };
  console.log(
    mode,
    connections,
    "peak",
    record.peak,
    seconds.toFixed(3),
    "s",
    record.MiBps.toFixed(2),
    "MiB/s",
  );
  results.push(record);
}

async function main() {
  await start();
  for (const order of [
    [1, 8, 16],
    [8, 16, 1],
    [16, 1, 8],
  ]) {
    for (const mode of ["per-connection", "shared"]) {
      for (const n of order) await download(mode, n);
    }
  }
  await download("no-ranges", 8);
  assert.equal(results.at(-1).peak, 1);
  const medians = {};
  for (const mode of ["per-connection", "shared"]) {
    medians[mode] = [1, 8, 16].map((n) => {
      const times = results
        .filter((r) => r.mode === mode && r.connections === n)
        .map((r) => r.seconds)
        .sort((a, b) => a - b);
      return times[1];
    });
  }
  const report = { exeSha256: digest(fs.readFileSync(exe)), payloadSha256: expected, medians, results };
  fs.writeFileSync(path.join(root, "results.json"), JSON.stringify(report, null, 2));
  console.log("Verified", results.length, "files. Median seconds for 1, 8, 16 connections", medians, root);
}

main()
  .catch((err) => {
    console.error(err);
    process.exitCode = 1;
  })
  .finally(async () => {
    if (page) await page.evaluate(() => send("close")).catch(() => {});
    if (browser) await browser.close().catch(() => {});
    if (app && app.exitCode === null) {
      for (let i = 0; i < 30 && app.exitCode === null; i++) await wait(100);
      if (app.exitCode === null) app.kill();
    }
    server.closeAllConnections();
    server.close();
  });
