const assert = require("node:assert/strict");
const cp = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { version } = require("../extension/manifest.json");
function install() {
  fs.mkdirSync(".lab", { recursive: true });
  const root = fs.mkdtempSync(path.resolve(".lab/setup-"));
  const installer = path.resolve(process.env.AURA_INSTALLER || "dist/Internet-Aura-Manager-Setup.exe");
  const exe = path.join(root, "Programs", "Internet Aura Manager", "Internet Aura Manager.exe");
  const env = { ...process.env, AURA_DATA_DIR: root };
  function run(file, args, input) {
    const result = cp.spawnSync(file, args, { env, input, windowsHide: true, timeout: 15000 });
    if (result.error) throw result.error;
    assert.equal(result.status, 0, file + " " + args[0]);
    return result.stdout;
  }
  run(installer, ["--no-launch", "--skip-video-tools"]);
  assert.ok(fs.readFileSync(installer).equals(fs.readFileSync(exe)));
  for (const browser of ["Chromium", "Firefox"]) {
    const host = JSON.parse(
      fs.readFileSync(path.join(root, "Browser", browser.toLowerCase() + "-host.json"), "utf8"),
    );
    assert.equal(host.path, exe);
    const manifest = JSON.parse(
      fs.readFileSync(path.join(root, "Browser", browser, "manifest.json"), "utf8"),
    );
    assert.equal(manifest.version, version);
    assert.ok(manifest.permissions.includes("alarms"));
  }
  const command = Buffer.from(JSON.stringify({ action: "version" }));
  const len = Buffer.alloc(4);
  len.writeUInt32LE(command.length);
  const answer = run(
    exe,
    ["chrome-extension://fopegpfmpfdmpaioehdkpnlocfffimlj/"],
    Buffer.concat([len, command]),
  );
  assert.equal(answer.readUInt32LE(0), answer.length - 4);
  assert.deepEqual(JSON.parse(answer.subarray(4)), { ok: true, version });
  const marker = path.join(root, "keep.txt");
  fs.writeFileSync(marker, "existing user data");
  run(installer, ["--no-launch", "--skip-video-tools"]);
  run(exe, ["--finish-update"]);
  assert.equal(fs.readFileSync(marker, "utf8"), "existing user data");
  console.log(
    "Verified isolated setup, both host manifests, native version, reinstall and extension refresh",
    version,
  );
  return { root, exe, env, run };
}
module.exports = install;
if (require.main === module) {
  const { root, exe, run } = install();
  run(exe, ["--uninstall"]);
  assert.ok(!fs.existsSync(exe));
  assert.ok(fs.existsSync(path.join(root, "keep.txt")));
  console.log("Uninstalled and preserved user data");
}
