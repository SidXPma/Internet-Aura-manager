const assert = require("node:assert/strict");
const cp = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { chromium } = require("playwright-core");
const install = require("./setup.cjs");

const { root, exe, env } = install();
const defaultFolder = path.join(root, "default"),
  destination = path.join(root, "chosen");
fs.mkdirSync(defaultFolder);
fs.mkdirSync(destination);
fs.writeFileSync(
  path.join(root, "queue.json"),
  JSON.stringify({
    settings: {
      folder: defaultFolder,
      rules: [
        {
          host: "example.org",
          folder: destination,
          priority: "normal",
          bandwidth: 0,
          start_when: "ready",
          extract_zip: false,
        },
      ],
    },
    jobs: [],
  }),
);
const extension = path.join(root, "extension-test");
fs.cpSync(path.join(root, "Browser", "Chromium"), extension, { recursive: true });
const origin = "chrome-extension://fopegpfmpfdmpaioehdkpnlocfffimlj";
const secret = "/test-bridge-" + randomUUID();
const pixel = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jCHsAAAAASUVORK5CYII=",
  "base64",
);
const sample = Buffer.from("media test payload");
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let chrome, app;

function hostReply(message) {
  return new Promise((resolve, reject) => {
    const body = Buffer.from(message);
    const length = Buffer.alloc(4);
    length.writeUInt32LE(body.length);
    const job = cp.spawn(exe, [origin + "/"], { env, windowsHide: true });
    const buffers = [];
    const timer = setTimeout(() => job.kill(), 19000);
    job.stdin.on("error", reject);
    job.stdout.on("data", (bytes) => buffers.push(bytes));
    job.on("error", reject);
    job.on("close", (code) => {
      clearTimeout(timer);
      const bytes = Buffer.concat(buffers);
      if (code !== 0 || bytes.length < 4 || bytes.readUInt32LE(0) !== bytes.length - 4)
        return reject(Error("Native host did not respond"));
      resolve(bytes.subarray(4));
    });
    job.stdin.end(Buffer.concat([length, body]));
  });
}
const server = http.createServer(async (req, res) => {
  if (req.url === secret && req.method === "POST") {
    try {
      const buffers = [];
      let size = 0;
      for await (const bytes of req) {
        size += bytes.length;
        if (size > 65536) throw Error("Oversized fixture request");
        buffers.push(bytes);
      }
      const response = await hostReply(Buffer.concat(buffers));
      res.writeHead(200, { "Content-Type": "application/json" });
      return res.end(response);
    } catch (error) {
      res.writeHead(500);
      return res.end(JSON.stringify({ ok: false, error: error.message }));
    }
  }
  if (req.url === "/") {
    res.writeHead(200, { "Content-Type": "text/html" });
    return res.end('<img src="/a.png"><img data-src="/b.png"><a href="/clip.mp4">Sample media</a>');
  }
  if (["/a.png", "/b.png"].includes(req.url)) {
    res.writeHead(200, { "Content-Type": "image/png" });
    return res.end(pixel);
  }
  if (req.url === "/clip.mp4") {
    res.writeHead(200, { "Content-Type": "video/mp4" });
    return res.end(sample);
  }
  res.writeHead(404);
  res.end();
});
async function until(check, description) {
  for (let i = 0; i < 120; i++) {
    if (await check()) return;
    await wait(120);
  }
  assert.fail("Timed out waiting for " + description);
}

async function run() {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const base = "http://127.0.0.1:" + server.address().port;
  // Route native messages to the real executable over its framed stdio.
  // This fixture leaves the installed Chrome native host registration alone.
  const script =
    "const testApi=globalThis.browser||chrome;\n" +
    "testApi.runtime.sendNativeMessage=async (_host,payload)=>" +
    "(await fetch(" +
    JSON.stringify(base + secret) +
    ',{method:"POST",body:JSON.stringify(payload)})).json();\n' +
    "if (globalThis.document){const query=testApi.tabs.query.bind(testApi.tabs);" +
    'testApi.tabs.query=async(filter)=>filter.active ? (await query({url:"' +
    base +
    '/*"})) : query(filter);}\n';
  fs.writeFileSync(path.join(extension, "test-native.js"), script);
  const manifestPath = path.join(extension, "manifest.json");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  manifest.host_permissions = ["http://127.0.0.1/*"];
  fs.writeFileSync(manifestPath, JSON.stringify(manifest));
  const background = path.join(extension, "background.js");
  fs.writeFileSync(background, 'importScripts("test-native.js");\n' + fs.readFileSync(background, "utf8"));
  const popupPath = path.join(extension, "popup.html");
  fs.writeFileSync(
    popupPath,
    fs
      .readFileSync(popupPath, "utf8")
      .replace('<script src="common.js">', '<script src="test-native.js"></script><script src="common.js">'),
  );

  app = cp.spawn(exe, [], { env, windowsHide: true });
  chrome = await chromium.launchPersistentContext(path.join(root, "chrome"), {
    headless: true,
    executablePath:
      process.env.AURA_BROWSER_EXE ||
      path.join(process.env.ProgramFiles, "Google/Chrome/Application/chrome.exe"),
    ignoreDefaultArgs: ["--disable-extensions"],
    args: ["--enable-unsafe-extension-debugging"],
  });
  const cdp = await chrome.browser().newBrowserCDPSession();
  const { id } = await cdp.send("Extensions.loadUnpacked", { path: extension });
  assert.equal(origin, "chrome-extension://" + id);
  const site = chrome.pages()[0] || (await chrome.newPage());
  await site.goto(base + "/");
  const popup = await chrome.newPage();
  popup.setDefaultTimeout(12000);
  const errors = [];
  popup.on("pageerror", (error) => errors.push(error.message));
  await popup.goto(origin + "/popup.html");
  await popup.waitForSelector("#bridge.good");
  await popup.waitForSelector('#destination option[value^="rule:"]', { state: "attached" });
  const selected = await popup.locator('#destination option[value^="rule:"]').getAttribute("value");
  await popup.selectOption("#destination", selected);
  await popup.locator("#siteOptions summary").click();
  await popup.selectOption("#siteVideo", "off");
  await popup.selectOption("#siteAuto", "off");
  await popup.waitForFunction(async () => {
    const result = await chrome.storage.local.get(["destination", "site:127.0.0.1"]);
    return (
      result.destination &&
      result["site:127.0.0.1"]?.showVideo === false &&
      result["site:127.0.0.1"]?.automatic === false
    );
  });
  await popup.click("#images");
  try {
    await popup.waitForFunction(() => document.getElementById("total").textContent.includes("2 selected"));
  } catch (error) {
    console.error(await popup.locator("body").innerText(), errors);
    console.error(
      await site.evaluate(() => ({
        url: location.href,
        images: [...document.images].map((i) => [i.currentSrc, i.getAttribute("data-src")]),
        resources: performance.getEntriesByType("resource").map((x) => [x.name, x.initiatorType]),
      })),
    );
    throw error;
  }
  await popup.fill("#search", "a.png");
  await popup.click("#clearSelection");
  await popup.check("#select");
  assert.match(await popup.innerText("#total"), /1 selected/);
  await popup.click("#queue");
  await until(() => fs.existsSync(path.join(destination, "a.png")), "selected image in chosen destination");
  assert.ok(fs.readFileSync(path.join(destination, "a.png")).equals(pixel));
  assert.ok(!fs.existsSync(path.join(defaultFolder, "a.png")));
  assert.ok(!fs.existsSync(path.join(destination, "b.png")));

  await popup.locator("#diagnostics summary").click();
  await popup.click("#testBridge");
  await popup.waitForFunction(() => document.getElementById("diagnosticSteps").children.length === 4);
  assert.match(await popup.innerText("#diagnosticSteps"), /On-page media controls are ready/);
  await popup.click("#floating");
  const panel = site.locator("[data-aura-media-panel]");
  await panel.getByText("Media on this page").waitFor();
  await panel.getByText("clip.mp4", { exact: false }).click();
  await panel.getByRole("button", { name: "Send selected" }).click();
  await until(
    () => fs.existsSync(path.join(destination, "clip.mp4")),
    "floating panel media in chosen destination",
  );
  assert.ok(fs.readFileSync(path.join(destination, "clip.mp4")).equals(sample));
  await panel.getByRole("button", { name: "Close" }).click();
  await panel.waitFor({ state: "detached" });
  assert.deepEqual(errors, []);
  console.log(
    "PASS Chromium image batch, site settings, destination, bridge diagnostics and on-page media panel",
  );
}
run()
  .catch((error) => {
    console.error(error);
    process.exitCode = 1;
  })
  .finally(async () => {
    if (chrome) await chrome.close().catch(() => {});
    if (app?.exitCode === null) app.kill();
    server.closeAllConnections();
    server.close();
  });
