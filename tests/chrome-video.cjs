// Windows integration test. Requires the installed Chrome bridge and video tools.
// All browser data, queue entries and test downloads go to a new temporary folder.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const cp = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const { setTimeout: delay } = require("node:timers/promises");
const root = fs.mkdtempSync(path.resolve(".lab/chrome-video-"));
const app = "Internet Aura Manager";
const data = path.join(process.env.LOCALAPPDATA, app);
const installed = path.join(process.env.LOCALAPPDATA, "Programs", app, app + ".exe");
const extension = path.join(data, "Browser", "Chromium");
const tools = path.join(data, "Tools");
const profileTools = path.join(root, "Tools");
fs.mkdirSync(profileTools);
for (const name of ["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe"]) {
  const from = path.join(tools, name);
  if (fs.existsSync(from)) fs.copyFileSync(from, path.join(profileTools, name));
}
const fixture = path.join(root, "aura-test.mp4");
const server = http.createServer((req, res) => {
  if (req.url === "/story") {
    res.writeHead(200, { "Content-Type": "text/html" });
    return res.end(
      '<html><head><title>Fixture</title></head><body><video controls><source src="/slow.mp4" type="video/mp4"></video></body></html>',
    );
  }
  if (req.url === "/slow.mp4") {
    const buffer = fs.readFileSync(fixture);
    res.writeHead(200, { "Content-Length": buffer.length, "Content-Type": "video/mp4" });
    if (req.method === "HEAD") return res.end();
    let offset = 0;
    function next() {
      if (res.destroyed) return;
      res.write(buffer.subarray(offset, offset + 4096));
      offset += 4096;
      if (offset >= buffer.length) return res.end();
      setTimeout(next, 65);
    }
    return next();
  }
  if (req.url === "/aura-test.mp4") {
    res.writeHead(200, { "Content-Length": fs.statSync(fixture).size, "Content-Type": "video/mp4" });
    fs.createReadStream(fixture).pipe(res);
    return;
  }
  res.writeHead(200, { "Content-Type": "text/html" });
  res.end('<video width="700" height="390" controls src="/aura-test.mp4"></video>');
});
let child, browser, page;
async function start() {
  const port = 15000 + Math.floor(Math.random() * 3000);
  child = cp.spawn(path.resolve(installed), [], {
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

let chrome, site;
async function run() {
  cp.execFileSync(
    path.join(tools, "ffmpeg.exe"),
    [
      "-loglevel",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=size=640x360:duration=2",
      "-f",
      "lavfi",
      "-i",
      "sine=duration=2",
      "-c:v",
      "libx264",
      "-c:a",
      "aac",
      fixture,
    ],
    { windowsHide: true },
  );
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  await start();
  await page.click("[data-cmd=prefs]");
  await page.fill("#folder", root);
  await page.click("[type=submit]");
  await page.waitForFunction((dir) => settings.folder === dir, root);
  chrome = await chromium.launchPersistentContext(path.join(root, "chrome"), {
    headless: true,
    executablePath: path.join(process.env.ProgramFiles, "Google/Chrome/Application/chrome.exe"),
    ignoreDefaultArgs: ["--disable-extensions"],
    args: ["--enable-unsafe-extension-debugging"],
    env: { ...process.env, AURA_DATA_DIR: root },
  });
  chrome.setDefaultTimeout(12000);
  site = chrome.pages()[0] || (await chrome.newPage());
  const session = await chrome.browser().newBrowserCDPSession();
  const { id } = await session.send("Extensions.loadUnpacked", { path: extension });
  assert.equal(id, "fopegpfmpfdmpaioehdkpnlocfffimlj");
  console.log("Chrome", chrome.browser().version(), "loaded", id);
  const popup = await chrome.newPage();
  await popup.goto("chrome-extension://" + id + "/popup.html");
  await popup.waitForSelector("#bridge.good");
  console.log("Connected");
  await site.bringToFront();
  await site.goto("http://127.0.0.1:" + server.address().port);
  const overlay = site.locator("[data-aura-video]");
  const toggle = overlay.getByRole("button", { name: "Download this video" });
  await toggle.waitFor();
  await popup.locator("#showVideo").evaluate((el) => el.click());
  await overlay.waitFor({ state: "detached" });
  await popup.locator("#showVideo").evaluate((el) => el.click());
  await toggle.click();
  await overlay.getByRole("button", { name: "Download MP4" }).click();
  await overlay.getByText("Added to Internet Aura Manager").waitFor();
  await page.waitForFunction(() =>
    jobs.some((j) => j.name === "aura-test (1).mp4" && j.status === "complete"),
  );
  assert(fs.readFileSync(fixture).equals(fs.readFileSync(path.join(root, "aura-test (1).mp4"))));
  console.log("PASS video toggle, direct MP4, queue acknowledgement, duplicate filename and byte comparison");
  const story = "http://127.0.0.1:" + server.address().port + "/story";
  await page.evaluate(({ story, root }) => send("add", { urls: [story], folder: root, kind: "video" }), {
    story,
    root,
  });
  await page.waitForFunction(
    () => jobs.some((j) => j.kind === "video" && j.done > 0 && j.status === "downloading"),
    null,
    { timeout: 30000 },
  );
  const storyId = await page.evaluate(() => jobs.find((j) => j.kind === "video").id);
  await page.evaluate((id) => send("pause", { id }), storyId);
  await page.waitForFunction(() => jobs.some((j) => j.kind === "video" && j.status === "paused"));
  assert(!fs.readdirSync(root).some((name) => name.startsWith(".aura-video-")));
  await page.evaluate((id) => send("resume", { id }), storyId);
  await page.waitForFunction(() => jobs.some((j) => j.kind === "video" && j.status === "complete"), null, {
    timeout: 40000,
  });
  console.log("PASS non-YouTube page, pause cleanup and video restart");
  await site.bringToFront();
  await site.goto("https://www.youtube.com/watch?v=YE7VzlLtp-4", {
    waitUntil: "domcontentloaded",
    timeout: 40000,
  });
  await toggle.waitFor({ timeout: 30000 });
  const poster = await site.addStyleTag({ content: "video { visibility:hidden!important }" });
  await delay(1500);
  assert(await toggle.isVisible(), "Video button should remain available on the poster before playback");
  await poster.evaluate((node) => node.remove());
  console.log("PASS YouTube poster before playback");
  await toggle.click();
  await overlay.locator("button").filter({ hasText: /^360p/ }).waitFor({ timeout: 40000 });
  console.log("Available qualities", await overlay.locator("aside").innerText());
  assert.match(await overlay.locator("aside").innerText(), /1920 × 1080/);
  assert((await overlay.locator("aside button").count()) >= 6);
  await site.screenshot({ path: ".lab/youtube-overlay.png" });
  await overlay.screenshot({ path: ".lab/quality-menu.png" });
  await overlay.locator("button").filter({ hasText: /^360p/ }).click();
  await overlay.getByText("Added to Internet Aura Manager").waitFor({ timeout: 17000 });
  console.log("PASS real YouTube page, quality menu and native handoff");
  await page.waitForFunction(
    () => jobs.some((j) => j.kind === "youtube" && ["failed", "complete"].includes(j.status)),
    null,
    { timeout: 120000 },
  );
  const job = await page.evaluate(() => jobs.find((j) => j.kind === "youtube"));
  assert.equal(job.status, "complete", job.error);
  assert.equal(job.quality, 360);
  assert.equal(job.url, "https://www.youtube.com/watch?v=YE7VzlLtp-4");
  const video = path.join(root, job.name);
  const info = JSON.parse(
    cp.execFileSync(
      path.join(tools, "ffprobe.exe"),
      [
        "-v",
        "error",
        "-show_entries",
        "stream=codec_type,height,codec_name:format=duration",
        "-of",
        "json",
        video,
      ],
      { windowsHide: true },
    ),
  );
  assert(info.streams.some((s) => s.codec_type === "audio"));
  assert(info.streams.some((s) => s.codec_type === "video" && s.height === 360));
  assert(info.format.duration > 590);
  console.log("PASS YouTube", job.done, info);
  await page.screenshot({ path: ".lab/youtube-job.png" });
  const { targetInfos } = await session.send("Target.getTargets", { filter: [{ type: "tab" }] });
  const tab = targetInfos.find((t) => t.url === site.url());
  assert(tab);
  await session.send("Extensions.triggerAction", { id, targetId: tab.targetId });
  await delay(450);
  await popup.reload();
  await popup.waitForSelector("#bridge.good");
  console.log(
    "Current tab",
    await popup.evaluate(async () =>
      (await chrome.tabs.query({ active: true, currentWindow: true })).map((t) => t.url),
    ),
  );
  await popup.waitForSelector("#saveVideo");
  await popup.locator("#media").evaluate((el) => el.click());
  await popup.waitForSelector("#results label");
  assert.equal(await popup.locator("#results label").count(), 1);
  console.log("PASS toolbar YouTube shortcut and media detection");
  await popup.locator("#formats").evaluate((el) => el.click());
  await popup.waitForFunction(() => document.querySelectorAll("#quality option").length >= 6, null, {
    timeout: 35000,
  });
  console.log("PASS toolbar live resolutions");
  await popup.locator("body").screenshot({ path: ".lab/toolbar.png" });
  await page.click("header [data-cmd=add]");
  await page.fill("#urls", "https://youtu.be/aqz-KE-bpKQ");
  await page.click("#probe");
  await page.waitForSelector('#quality option[value="2160"]', { state: "attached", timeout: 35000 });
  await page.selectOption("#quality", "2160");
  console.log("PASS desktop 4K lookup", await page.locator("#quality").innerText());
  await page.screenshot({ path: ".lab/quality-app.png" });
}
run()
  .catch(async (err) => {
    if (site) await site.screenshot({ path: ".lab/chrome-test-failure.png", timeout: 5000 }).catch(() => {});
    console.error(err);
    process.exitCode = 1;
  })
  .finally(async () => {
    if (chrome) await chrome.close().catch(() => {});
    await stop();
    server.closeAllConnections();
    server.close();
  });
