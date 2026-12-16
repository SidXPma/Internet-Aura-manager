const { chromium } = require("playwright-core");
const cp = require("node:child_process");
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");
const install = require("./setup.cjs");
const { root, exe, env } = install();
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const payload = Buffer.alloc(36 * 1024 * 1024 + 173);
for (let i = 0; i < payload.length; i++) payload[i] = (i * 29 + (i >> 14)) % 251;
let peak = 0,
  streams = 0,
  outages = 0;
const server = http.createServer((req, res) => {
  if (req.url === "/recover.zip") {
    if (++outages <= 4) {
      res.writeHead(503);
      return res.end();
    }
    return res.end("restored");
  }
  const match = /bytes=(\d+)-(\d+)/.exec(req.headers.range || "");
  if (!match) {
    res.writeHead(400);
    return res.end();
  }
  let start = Number(match[1]);
  const end = Number(match[2]);
  res.writeHead(206, {
    ETag: '"range-v1"',
    "Content-Length": end - start + 1,
    "Content-Range": "bytes " + start + "-" + end + "/" + payload.length,
  });
  streams++;
  peak = Math.max(streams, peak);
  res.on("close", () => streams--);
  function pump() {
    if (res.destroyed) return;
    const next = Math.min(end + 1, start + 16384);
    res.write(payload.subarray(start, next));
    start = next;
    if (start > end) return res.end();
    setTimeout(pump, 21);
  }
  pump();
});
let page, child, browser;
const errors = [];
async function start() {
  const port = 28000 + Math.floor(Math.random() * 2000);
  child = cp.spawn(exe, [], {
    windowsHide: true,
    env: { ...env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port },
  });
  for (let i = 0; i < 80 && !browser; i++) {
    try {
      if ((await fetch("http://127.0.0.1:" + port + "/json/list")).ok)
        browser = await chromium.connectOverCDP("http://127.0.0.1:" + port);
    } catch {}
    await delay(140);
  }
  assert.ok(browser, "Connection to isolated WebView2");
  const ctx = browser.contexts()[0];
  page = ctx.pages()[0] || (await ctx.waitForEvent("page", { timeout: 5000 }));
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await page.waitForFunction(() => window.receive && settings.folder);
  assert.equal(await page.evaluate(() => installed && trayAvailable), true);
}
async function close() {
  if (page) await page.evaluate(() => desktop("exit")).catch(() => {});
  if (browser) await browser.close().catch(() => {});
  for (let i = 0; child && child.exitCode == null && i < 50; i++) await delay(100);
  if (child && child.exitCode == null) {
    child.kill();
    throw Error("App failed to exit");
  }
  if (child) assert.equal(child.exitCode, 0);
  browser = child = page = null;
}
async function drop(target, link) {
  await target.evaluate((url) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.setData("text/uri-list", "# Example\r\n" + url);
    const button = document.querySelector("#addLink, #add");
    for (const type of ["dragover", "drop"])
      button.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer }));
  }, link);
}
async function run() {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const base = "http://127.0.0.1:" + server.address().port + "/";
  await start();
  const click = (selector) => page.locator(selector).first().click();
  await click("aside [data-cmd=prefs]");
  await page.fill("#folder", root);
  await click('[data-tab="1"]');
  assert.equal(await page.isChecked("#clipboardOption"), false);
  assert.equal(await page.isChecked("#backgroundOption"), true);
  if (process.env.AURA_TEST_NOTIFICATION) {
    await click("[data-cmd=testNotification]");
    await page.waitForFunction(() => $("notificationStatus").textContent.includes("Sent to Windows"));
    console.log("Windows accepted a native notification");
  }
  await click('[data-tab="2"]');
  if (process.env.AURA_TEST_UPDATES) {
    await click("[data-cmd=checkUpdates]");
    await page.waitForFunction(() => /up to date|Could not|verified/.test(updateMessage), null, {
      timeout: 100000,
    });
    const result = await page.innerText("#updateStatus");
    console.log(result);
    assert.match(result, /up to date/);
  }
  await click("[type=submit]");
  await page.waitForFunction((dir) => settings.folder === dir, root);
  await page.evaluate(() => {
    // Exercise only the banner. Do not enable the native listener on the test desktop.
    settings.clipboard = true;
    window.receive({ type: "clipboard", url: "https://example.com/file?private=42" });
    settings.clipboard = false;
  });
  assert.equal(await page.innerText("#clipName"), "Link copied from example.com");
  await click("[data-cmd=acceptLink]");
  assert.equal(await page.inputValue("#urls"), "https://example.com/file?private=42");
  await click(".close");
  const ctx = browser.contexts()[0];
  const next = ctx.waitForEvent("page", { timeout: 12000 });
  await click("#widget");
  const mini = await next;
  mini.setDefaultTimeout(10000);
  mini.on("pageerror", (e) => errors.push(e.message));
  await mini.waitForSelector("#toggle");
  await drop(mini, base + "recover.zip");
  await page.waitForSelector("#urls");
  assert.equal(await page.inputValue("#urls"), base + "recover.zip");
  await click("[type=submit]");
  await page.waitForFunction(() => jobs.length === 1 && !modal);
  await drop(page, base + "adaptive.bin");
  assert.equal(await page.inputValue("#urls"), base + "adaptive.bin");
  await click("[type=submit]");
  await page.waitForFunction(() => jobs[1]?.speed > 0 && histories.get(jobs[1].id)?.some((v) => v > 0));
  await click("[data-cmd=speed]");
  await page.waitForSelector("#monitor svg");
  await page.screenshot({ path: ".lab/monitor-test.png" });
  await click(".close");
  await page.evaluate(() => detail(jobs[1].id));
  await page.waitForSelector("#detail-meta .chart");
  await click(".close");
  await mini.waitForFunction(() => !document.getElementById("toggle").disabled);
  await mini.screenshot({ path: ".lab/widget-test.png" });
  await mini.click("#toggle");
  await page.waitForFunction(() => jobs.every((j) => j.status === "paused"));
  await mini.waitForFunction(() => document.getElementById("toggle").title === "Resume all");
  // Pause cancels the immediate retry loop. Fail all four fresh attempts after resume.
  outages = 0;
  await mini.click("#toggle");
  await page.waitForFunction(() => jobs[1].status === "downloading");
  const before = await page.evaluate(() => jobs[1].done);
  await page.evaluate(() => desktop("hide"));
  await delay(1900);
  await mini.click("#restore");
  await page.waitForFunction((n) => jobs[1].done > n, before);
  console.log("Tray, widget, pause/resume, background work, clipboard review, drops and graphs passed");
  await mini.click("#hide");
  await page.waitForFunction(() => !settings.widget);
  await page.waitForFunction(() => jobs[0].recoveries > 0 && jobs[0].status === "queued", null, {
    timeout: 18000,
  });
  console.log("Recovery scheduled after", outages, "outages. Peak simultaneous ranges", peak);
  await page.waitForFunction(() => jobs.every((j) => j.status === "complete"), null, { timeout: 38000 });
  assert.ok(peak > 4 && peak <= 8, "expected 4 to 8 stream ramp");
  assert.ok(fs.readFileSync(path.join(root, "adaptive.bin")).equals(payload));
  assert.equal(fs.readFileSync(path.join(root, "recover.zip"), "utf8"), "restored");
  await close();
  await start();
  assert.equal(
    await page.evaluate(
      () => jobs.length === 2 && !settings.widget && settings.recovery && settings.adaptive,
    ),
    true,
  );
  assert.deepEqual(errors, []);
  console.log("PASS recovery, adaptive acceleration, byte equality and persisted restart");
}
run()
  .catch(async (e) => {
    console.error(e, errors);
    if (page)
      console.log(
        await page.evaluate(() => jobs.map((j) => [j.status, j.phase, j.error, j.done])).catch(() => []),
      );
    process.exitCode = 1;
  })
  .finally(async () => {
    server.closeAllConnections();
    server.close();
    await close();
  });
