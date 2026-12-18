const { chromium } = require("playwright-core");
const cp = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const assert = require("node:assert/strict");
const tools = path.join(process.env.LOCALAPPDATA, "Internet Aura Manager", "Tools");
fs.mkdirSync(".lab", { recursive: true });
const root = fs.mkdtempSync(path.resolve(".lab/media-"));
const source = path.join(root, "source");
fs.mkdirSync(source);
const profileTools = path.join(root, "Tools");
fs.mkdirSync(profileTools);
for (const name of ["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe"]) {
  const from = path.join(tools, name);
  if (fs.existsSync(from)) fs.copyFileSync(from, path.join(profileTools, name));
}
const exe = path.resolve(process.env.AURA_EXE || "target/release/aura.exe");
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function tool(name, args) {
  return cp.execFileSync(path.join(tools, name + ".exe"), args, { windowsHide: true, cwd: source });
}
tool("ffmpeg", [
  "-v",
  "error",
  "-f",
  "lavfi",
  "-i",
  "testsrc2=size=320x180:rate=60",
  "-f",
  "lavfi",
  "-i",
  "sine=frequency=440:sample_rate=44100",
  "-c:v",
  "libx264",
  "-g",
  "60",
  "-c:a",
  "aac",
  "-t",
  "7",
  "fixture.mp4",
]);
tool("ffmpeg", ["-v", "error", "-i", "fixture.mp4", "-frames:v", "1", "cover.jpg"]);
tool("ffmpeg", [
  "-v",
  "error",
  "-i",
  "fixture.mp4",
  "-c",
  "copy",
  "-hls_time",
  "2",
  "-hls_list_size",
  "0",
  "-hls_flags",
  "omit_endlist",
  "live.m3u8",
]);
fs.writeFileSync(
  path.join(source, "vod.m3u8"),
  fs.readFileSync(path.join(source, "live.m3u8"), "utf8") + "\n#EXT-X-ENDLIST\n",
);
fs.writeFileSync(
  path.join(source, "sub.m3u8"),
  "#EXTM3U\n#EXT-X-TARGETDURATION:7\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:7,\nsub.vtt\n#EXT-X-ENDLIST\n",
);
fs.writeFileSync(path.join(source, "sub.vtt"), "WEBVTT\n\n00:00:00.000 --> 00:00:04.000\nTest subtitle\n");
fs.writeFileSync(
  path.join(source, "sub-es.m3u8"),
  fs.readFileSync(path.join(source, "sub.m3u8"), "utf8").replace("sub.vtt", "sub-es.vtt"),
);
fs.writeFileSync(
  path.join(source, "sub-es.vtt"),
  "WEBVTT\n\n00:00:00.000 --> 00:00:04.000\nSubtítulo de prueba\n",
);
fs.writeFileSync(
  path.join(source, "master.m3u8"),
  '#EXTM3U\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="text",NAME="English",LANGUAGE="en",URI="sub.m3u8"\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="text",NAME="Spanish",LANGUAGE="es",URI="sub-es.m3u8"\n#EXT-X-STREAM-INF:BANDWIDTH=600000,RESOLUTION=320x180,FRAME-RATE=60.0,CODECS="avc1.64000c,mp4a.40.2",SUBTITLES="text"\nvod.m3u8\n',
);
fs.writeFileSync(
  path.join(source, "live-master.m3u8"),
  '#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=600000,RESOLUTION=320x180,FRAME-RATE=60.0,CODECS="avc1.64000c,mp4a.40.2"\nlive.m3u8\n',
);
fs.writeFileSync(
  path.join(source, "index.html"),
  '<title>Aura media fixture</title><video controls poster="/cover.jpg" src="/fixture.mp4"></video>',
);
tool("ffmpeg", [
  "-v",
  "error",
  "-i",
  "fixture.mp4",
  "-f",
  "lavfi",
  "-i",
  "sine=frequency=880:sample_rate=44100",
  "-map",
  "0:v",
  "-map",
  "0:a",
  "-map",
  "1:a",
  "-c:v",
  "copy",
  "-c:a",
  "aac",
  "-metadata:s:a:0",
  "language=en",
  "-metadata:s:a:1",
  "language=es",
  "-adaptation_sets",
  "id=0,streams=v id=1,streams=1 id=2,streams=2",
  "-t",
  "6",
  "-f",
  "dash",
  "adaptive.mpd",
]);
const types = {
  ".mp4": "video/mp4",
  ".html": "text/html",
  ".m3u8": "application/vnd.apple.mpegurl",
  ".ts": "video/mp2t",
  ".vtt": "text/vtt",
  ".jpg": "image/jpeg",
  ".mpd": "application/dash+xml",
  ".m4s": "video/iso.segment",
};
const server = http.createServer((req, res) => {
  const name = path.basename(req.url);
  const file = path.join(source, name);
  if (!Object.hasOwn(types, path.extname(name)) || !fs.existsSync(file)) {
    res.writeHead(404);
    return res.end();
  }
  const size = fs.statSync(file).size;
  let start = 0,
    end = size - 1,
    status = 200;
  const headers = { "Content-Type": types[path.extname(name)], "Accept-Ranges": "bytes" };
  const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range || "");
  if (range) {
    start = Number(range[1]);
    end = range[2] ? Math.min(end, Number(range[2])) : end;
    if (start > end) {
      res.writeHead(416, { "Content-Range": "bytes */" + size });
      return res.end();
    }
    status = 206;
    headers["Content-Range"] = "bytes " + start + "-" + end + "/" + size;
  }
  headers["Content-Length"] = end - start + 1;
  res.writeHead(status, headers);
  if (req.method === "HEAD") return res.end();
  fs.createReadStream(file, { start, end }).pipe(res);
});

let child, browser, page;
async function run() {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const base = "http://127.0.0.1:" + server.address().port + "/";
  const port = 29000 + Math.floor(Math.random() * 1000);
  child = cp.spawn(exe, [], {
    windowsHide: true,
    env: {
      ...process.env,
      AURA_DATA_DIR: root,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port,
    },
  });
  for (let i = 0; i < 80 && !browser; i++) {
    try {
      browser = await chromium.connectOverCDP("http://127.0.0.1:" + port, { timeout: 1000 });
    } catch {}
    if (!browser) await delay(150);
  }
  assert.ok(browser);
  page = browser.contexts()[0].pages()[0] || (await browser.contexts()[0].waitForEvent("page"));
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.waitForFunction(() => window.receive && settings.folder);
  await page.evaluate(
    ([folder, base]) => {
      send("settings", { settings: { ...settings, folder, recovery: false } });
      add(base + "master.m3u8", "video");
    },
    [root, base],
  );
  await page.click("#probe");
  await page.waitForFunction(() => $("quality").options.length > 1 || !$("error").hidden, null, {
    timeout: 50000,
  });
  assert.equal(await page.locator("#error").isVisible(), false, await page.locator("#error").textContent());
  assert.match(await page.locator("#quality option").last().textContent(), /180p/);
  await page.click(".close");

  async function download(name, media, link = "index.html") {
    await page.evaluate(
      ({ name, media, url, folder }) =>
        send("add", { kind: url.endsWith(".mpd") ? null : "video", name, media, urls: [url], folder }),
      { name, media, url: base + link, folder: root },
    );
    const job = await page.waitForFunction(
      (n) => jobs.find((j) => j.name === n && ["complete", "failed"].includes(j.status)),
      name,
      { timeout: 65000 },
    );
    const result = await job.jsonValue();
    assert.equal(result.status, "complete", name + ": " + result.error);
    return result;
  }
  const movie = await download("main.mp4", {});
  await page.evaluate((id) => detail(id), movie.id);
  await page.click("[data-cmd=preview]");
  await page.waitForFunction(() => document.querySelector("video")?.readyState >= 1);
  assert.ok(await page.locator("video").evaluate((el) => el.duration >= 6));
  const url = await page.locator("video").getAttribute("src");
  const sample = await fetch(url, { headers: { Range: "bytes=4-31" } });
  assert.equal(sample.status, 206);
  assert.equal((await sample.arrayBuffer()).byteLength, 28);
  assert.equal((await fetch(new URL("/invalid", url))).status, 404);
  await page.click(".close");

  for (const [format, codec] of [
    ["mp3", "mp3"],
    ["flac", "flac"],
    ["wav", "pcm_s16le"],
    ["aac", "aac"],
    ["mkv", "h264"],
    ["webm", "vp9"],
  ]) {
    const filename = "output." + (format === "aac" ? "m4a" : format);
    await download(filename, { format });
    const data = JSON.parse(
      tool("ffprobe", [
        "-v",
        "error",
        "-of",
        "json",
        "-show_entries",
        "stream=codec_name",
        path.join(root, filename),
      ]),
    );
    assert.ok(
      data.streams.some((s) => s.codec_name === codec),
      format + " " + JSON.stringify(data),
    );
  }
  await download("languages.mkv", { format: "mkv", audioLanguage: "en, es" }, "adaptive.mpd");
  const languages = JSON.parse(
    tool("ffprobe", [
      "-v",
      "error",
      "-select_streams",
      "a",
      "-of",
      "json",
      "-show_entries",
      "stream=codec_type",
      path.join(root, "languages.mkv"),
    ]),
  );
  assert.equal(languages.streams.length, 2);
  await download("clip.mp4", { start: 1, end: 4 });
  const clipped = Number(
    tool("ffprobe", [
      "-v",
      "error",
      "-of",
      "csv=p=0",
      "-show_entries",
      "format=duration",
      path.join(root, "clip.mp4"),
    ]),
  );
  assert.ok(clipped > 1 && clipped < 5, "clipped duration " + clipped);
  await download("metadata.zip", { metadata: true, thumbnail: true });
  const entries = cp
    .execFileSync("tar.exe", ["-tf", path.join(root, "metadata.zip")], { windowsHide: true })
    .toString();
  assert.match(entries, /media.mp4/);
  assert.match(entries, /metadata.json/);
  assert.match(entries, /media.jpg/);
  await download("captions.zip", { subtitles: ["en", "es"] }, "master.m3u8");
  assert.match(
    cp.execFileSync("tar.exe", ["-tf", path.join(root, "captions.zip")], { windowsHide: true }).toString(),
    /media.en.srt/,
  );
  await download("embedded.mkv", { format: "mkv", embed: true, subtitles: ["en", "es"] }, "master.m3u8");
  await download("recording.mp4", { liveSeconds: 5 }, "live-master.m3u8");
  const live = Number(
    tool("ffprobe", [
      "-v",
      "error",
      "-of",
      "csv=p=0",
      "-show_entries",
      "format=duration",
      path.join(root, "recording.mp4"),
    ]),
  );
  assert.ok(live > 3 && live < 6.1, "recorded duration " + live);
  if (process.env.AURA_TEST_YOUTUBE_COLLECTION) {
    await page.evaluate((url) => add(url, "video"), process.env.AURA_TEST_YOUTUBE_COLLECTION);
    await page.click("#loadCollection");
    await page.waitForFunction(() => $("collection").querySelector("input") || !$("error").hidden, null, {
      timeout: 50000,
    });
    assert.equal(await page.locator("#error").isVisible(), false, await page.locator("#error").textContent());
    await page.click("[data-cmd=useCollection]");
    assert.match(await page.inputValue("#urls"), /^https:\/\/www\.youtube\.com\/watch\?v=/);
    await page.click(".close");
  }
  assert.deepEqual(errors, []);
  console.log(
    "PASS quality, preview and seeking, audio and video conversion, multiple audio tracks, clips, metadata and thumbnail ZIP, subtitle ZIP and embedding, and live recording",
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
      await delay(1000);
      if (child.exitCode === null) child.kill();
    }
    server.closeAllConnections();
    server.close();
  });
