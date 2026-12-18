// Live Windows smoke test. Downloads official tool assets into an isolated profile.
const assert = require("node:assert/strict");
const cp = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
function test() {
  fs.mkdirSync(".lab", { recursive: true });
  const root = fs.mkdtempSync(path.resolve(".lab/tool-setup-"));
  const env = { ...process.env, AURA_DATA_DIR: root };
  const installer = path.resolve(process.env.AURA_INSTALLER || "dist/Internet-Aura-Manager-Setup.exe");
  const result = cp.spawnSync(installer, ["--no-launch"], { env, windowsHide: true, timeout: 300_000 });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, String(result.stderr));
  assert.equal(String(result.stderr), "");
  const commands = [
    ["yt-dlp.exe", "--version"],
    ["ffmpeg.exe", "-version"],
    ["ffprobe.exe", "-version"],
    ["deno.exe", "--version"],
  ];
  const tools = path.join(root, "Tools");
  for (const [name, flag] of commands) {
    const exe = path.join(tools, name);
    assert.ok(fs.existsSync(exe), "Setup did not install " + name + " in " + root);
    const result = cp.spawnSync(exe, [flag], { windowsHide: true, timeout: 15000, encoding: "utf8" });
    if (result.error) throw result.error;
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /\d+\.\d+/);
    console.log(name + " " + result.stdout.split("\n")[0].trim());
  }
  console.log("Verified automatic video tool provisioning from Setup into " + root);
}

test();
