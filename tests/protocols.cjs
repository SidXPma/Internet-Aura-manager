const { chromium } = require("playwright-core");
const { spawn, execFileSync } = require("node:child_process");
const assert = require("node:assert/strict");
const fs = require("node:fs"),
  path = require("node:path"),
  net = require("node:net"),
  http = require("node:http");
const { randomBytes } = require("node:crypto");
const { setTimeout: wait } = require("node:timers/promises");
fs.mkdirSync(".lab", { recursive: true });
const root = fs.mkdtempSync(path.resolve(".lab/protocols-"));
const media = path.join(root, "video");
fs.mkdirSync(media);
const ffmpeg = process.env.FFMPEG || "ffmpeg";
const probe = process.env.FFPROBE || "ffprobe";
const testFile = randomBytes(2048 * 1024 + 27);
const chunks = [];
let app, browser, page;
const listen = async (server) => {
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return server.address().port;
};

function makeMedia() {
  for (const type of ["mpegts", "fmp4"]) {
    execFileSync(
      ffmpeg,
      [
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x180:rate=20",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=44100",
        "-t",
        "8",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-preset",
        "ultrafast",
        "-g",
        "20",
        "-sc_threshold",
        "0",
        "-c:a",
        "aac",
        "-hls_time",
        "1",
        "-hls_list_size",
        "0",
        "-hls_segment_type",
        type,
        "-f",
        "hls",
        type + ".m3u8",
      ],
      { cwd: media, windowsHide: true },
    );
  }
}
function checkMedia(name) {
  const info = JSON.parse(
    execFileSync(probe, ["-v", "error", "-show_streams", "-show_format", "-of", "json", name], {
      cwd: root,
      windowsHide: true,
    }),
  );
  assert.ok(Math.abs(Number(info.format.duration) - 8) < 0.25);
  assert.ok(info.streams.some((s) => s.codec_type === "audio"));
  assert.ok(info.streams.some((s) => s.codec_type === "video"));
  execFileSync(ffmpeg, ["-v", "error", "-xerror", "-i", name, "-f", "null", "-"], {
    cwd: root,
    windowsHide: true,
  });
  console.log(
    "Decoded",
    name,
    info.format.duration,
    info.streams.map((s) => s.codec_name),
  );
}

const requests = [];
const web = http.createServer((req, res) => {
  const file = req.url.slice(1);
  requests.push(file);
  const serve = (data, type = "application/vnd.apple.mpegurl") => {
    res.writeHead(200, { "Content-Type": type, "Content-Length": Buffer.byteLength(data) });
    res.end(data);
  };
  if (file === "home")
    return serve(
      '<title>Aura fixture</title><h1>Offline</h1><img src="/image.png"><a href="/next">next</a><a href="https://example.org/">other</a><script src="/script.js"></script>',
      "text/html",
    );
  if (file === "next")
    return serve(
      '<h2>Part two</h2><a href="/home">home</a><a href="/last">more</a><img src="/image.png">',
      "text/html",
    );
  if (file === "last") return serve('<p>The end</p><a href="/too-deep">Should stay online</a>', "text/html");
  if (file === "image.png") return serve(fs.readFileSync("extension/icon.png"), "image/png");
  if (file === "master.m3u8")
    return serve(
      "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=128000,RESOLUTION=320x180\nmpegts.m3u8\n",
    );
  if (file === "encrypted.m3u8")
    return serve('#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI="key"\n#EXTINF:1,\nsecret.ts\n#EXT-X-ENDLIST\n');
  if (file === "live.m3u8") return serve("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nmissing.ts\n");
  if (/^(mpegts|fmp4)(\d+)?\.(ts|m4s|m3u8)$|^init\.mp4$/.test(file)) {
    const bytes = fs.readFileSync(path.join(media, file));
    if (file.endsWith(".ts"))
      return setTimeout(() => serve(bytes, "video/mp2t"), parseInt(file.slice(6)) >= 4 ? 1200 : 160);
    return serve(bytes, file.endsWith(".m3u8") ? undefined : "video/mp4");
  }
  res.writeHead(404);
  res.end();
});
const controls = new Set();
const dataServers = new Set();
const ftp = net.createServer((socket) => {
  controls.add(socket);
  socket.on("close", () => controls.delete(socket));
  let input = "",
    dataSocket,
    offset = 0,
    filename = "";
  const reply = (s) => socket.write(s + "\r\n");
  const command = async (line) => {
    let [cmd, ...rest] = line.split(" ");
    const arg = rest.join(" ");
    if (cmd === "USER") return reply("331 Anonymous login");
    if (cmd === "PASS") return reply("230 OK");
    if (cmd === "TYPE") return reply("200 Binary");
    if (cmd === "SIZE") {
      filename = arg;
      return reply("213 " + testFile.length);
    }
    if (cmd === "MDTM") return reply("213 20261215000000");
    if (cmd === "EPSV" && filename.includes("pasv")) return reply("502 No EPSV");
    if (cmd === "EPSV" || cmd === "PASV") {
      const server = net.createServer((s) => {
        dataSocket = s;
        s.on("error", () => {});
        server.close();
      });
      dataServers.add(server);
      server.on("close", () => dataServers.delete(server));
      const port = await listen(server);
      return cmd === "EPSV"
        ? reply("229 Extended (|||" + port + "|)")
        : reply("227 Passive (127,0,0,1," + (port >> 8) + "," + (port % 256) + ")");
    }
    if (cmd === "REST") {
      chunks.push([filename, "REST", +arg]);
      if (filename.includes("pasv")) return reply("502 Restart not supported");
      offset = +arg;
      return reply("350 Ready");
    }
    if (cmd === "RETR") {
      chunks.push([filename, "RETR", offset]);
      reply("150 Start");
      const broken = chunks.filter((v) => v[0] === filename && v[1] === "RETR").length === 1;
      dataSocket.end(testFile.subarray(offset, broken ? 65536 : testFile.length), () =>
        reply(broken ? "426 Dropped" : "226 Complete"),
      );
      return;
    }
    reply("502 Unknown command");
  };
  socket.on("data", (buf) => {
    input += buf.toString();
    while (input.includes("\r\n")) {
      const boundary = input.indexOf("\r\n");
      command(input.slice(0, boundary));
      input = input.slice(boundary + 2);
    }
  });
  socket.on("error", () => {});
  reply("220-Local fixture\r\n220 Ready");
});
async function start() {
  const exe = path.resolve(process.env.AURA_EXE || "target/release/aura.exe");
  app = spawn(exe, [], {
    windowsHide: true,
    env: {
      ...process.env,
      AURA_DATA_DIR: root,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=0",
    },
  });
  const portFile = path.join(root, "WebView", "EBWebView", "DevToolsActivePort");
  for (let i = 0; i < 120 && !fs.existsSync(portFile); i++) await wait(100);
  const port = Number(fs.readFileSync(portFile, "utf8").split("\n")[0]);
  browser = await chromium.connectOverCDP("http://127.0.0.1:" + port);
  const ctx = browser.contexts()[0];
  page = ctx.pages()[0] || (await ctx.waitForEvent("page"));
  page.setDefaultTimeout(12000);
  await page.waitForFunction(() => document.querySelector("#destination")?.innerText);
}
async function run() {
  console.log(root);
  makeMedia();
  const base = "http://127.0.0.1:" + (await listen(web)) + "/";
  const ftpBase = "ftp://127.0.0.1:" + (await listen(ftp)) + "/";
  await start();
  const submit = async (links, kind = "", name = "") => {
    await page.click("header [data-cmd=add]");
    await page.selectOption("#kind", kind);
    await page.fill("#urls", links.join("\n"));
    if (name) await page.fill("#name", name);
    await page.fill("#folder", root);
    if (kind === "site") await page.screenshot({ path: ".lab/offline-form.png", scale: "css" });
    await page.click("[type=submit]");
    await page.waitForFunction(() => !document.querySelector("dialog").open);
  };
  await submit([base + "master.m3u8"]);
  await page.waitForFunction(() => jobs[0]?.units >= 4);
  await page.evaluate(() => send("pause", { id: jobs[0].id }));
  await page.waitForFunction(() => jobs[0].status === "paused");
  await page.evaluate(() => send("resume", { id: jobs[0].id }));
  await page.waitForFunction(() => jobs[0].status === "complete");
  assert.equal(requests.filter((x) => x === "mpegts0.ts").length, 1);
  await submit([
    base + "fmp4.m3u8",
    base + "encrypted.m3u8",
    base + "live.m3u8",
    ftpBase + "download%20file.bin",
    ftpBase + "pasv.bin",
  ]);
  await submit([base + "home"], "site", "site.zip");
  await submit([base + "home"], "page", "page.zip");
  await page.waitForFunction(
    () => jobs.length === 8 && jobs.every((j) => ["failed", "complete"].includes(j.status)),
  );
  const all = await page.evaluate(() => jobs.map((j) => [j.name, j.status, j.summary, j.error]));
  console.log(all);
  assert.equal(all.filter((j) => j[1] === "complete").length, 6);
  assert.match(all[2][3], /encrypted/i);
  assert.match(all[3][3], /live/i);
  for (const name of ["key", "secret.ts", "missing.ts", "low.m3u8", "script.js", "too-deep"])
    assert.ok(!requests.includes(name));
  checkMedia("master.ts");
  checkMedia("fmp4.mp4");
  for (const name of ["download file.bin", "pasv.bin"])
    assert.ok(fs.readFileSync(path.join(root, name)).equals(testFile));
  assert.ok(chunks.some(([name, cmd, n]) => name.includes("download") && cmd === "RETR" && n === 65536));
  assert.ok(chunks.some(([name, cmd, n]) => name.includes("pasv") && cmd === "REST" && n === 65536));
  execFileSync(
    "python",
    [
      "-c",
      [
        "from zipfile import ZipFile",
        "s=ZipFile('site.zip');p=ZipFile('page.zip')",
        "assert s.testzip() is None and p.testzip() is None",
        "assert len(s.namelist())==4 and len(p.namelist())==2",
        "assert b'page-1.html' in s.read('index.html') and b'page-2.html' in s.read('page-1.html')",
        "assert b'images/1.png' in s.read('index.html') and b'<script' not in s.read('index.html')",
        "s.extractall('reading')",
      ].join("\n"),
    ],
    { cwd: root, windowsHide: true },
  );
  console.log("PASS FTP resume, FTP restart, HLS resume, playback, ZIP and offline pages");
}
run()
  .catch(async (err) => {
    console.error(err);
    if (page)
      console.log(await page.evaluate(() => jobs.map((j) => [j.name, j.phase, j.error])).catch(() => null));
    process.exitCode = 1;
  })
  .finally(async () => {
    if (page) await page.evaluate(() => send("close")).catch(() => {});
    if (browser) await browser.close().catch(() => {});
    if (app) for (let i = 0; i < 20 && app.exitCode === null; i++) await wait(100);
    if (app?.exitCode === null) app.kill();
    for (const s of controls) s.destroy();
    for (const s of dataServers) s.close();
    web.closeAllConnections();
    web.close();
    ftp.close();
  });
