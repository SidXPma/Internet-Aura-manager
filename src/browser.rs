use crate::model::{Kind, Settings, parse_url};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use uuid::Uuid;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const HOST: &str = "com.internet_aura.manager";
const CHROME: &str = "chrome-extension://fopegpfmpfdmpaioehdkpnlocfffimlj/";
const STORE_IDS: [Option<&str>; 2] = [
    option_env!("AURA_CHROME_STORE_ID"),
    option_env!("AURA_EDGE_STORE_ID"),
];

fn chromium_origins() -> impl Iterator<Item = String> {
    std::iter::once(CHROME.to_owned()).chain(
        STORE_IDS
            .into_iter()
            .flatten()
            .filter(|id| !id.is_empty())
            .map(|id| format!("chrome-extension://{id}/")),
    )
}

const FIREFOX: &str = "manager@internetaura.local";
const KEYS: &[&str] = &[
    r"Software\Google\Chrome",
    r"Software\Microsoft\Edge",
    r"Software\Chromium",
    r"Software\BraveSoftware\Brave-Browser",
    r"Software\Vivaldi",
    r"Software\Opera Software",
    r"Software\Mozilla",
];

pub fn root() -> Result<PathBuf> {
    let root = if let Some(path) = env::var_os("AURA_DATA_DIR") {
        PathBuf::from(path)
    } else if portable() {
        env::current_exe()?
            .parent()
            .context("Could not locate the application folder.")?
            .join("AuraData")
    } else {
        dirs::data_local_dir()
            .context("Local AppData unavailable")?
            .join("Internet Aura Manager")
    };
    fs::create_dir_all(root.join("inbox"))?;
    Ok(root)
}

pub fn portable() -> bool {
    env::args().any(|arg| arg == "--portable")
}

pub fn folder(root: &Path, firefox: bool) -> PathBuf {
    root.join("Browser")
        .join(if firefox { "Firefox" } else { "Chromium" })
}

fn key(base: &str) -> String {
    format!(r"{base}\NativeMessagingHosts\{HOST}")
}

pub fn enabled(root: &Path) -> bool {
    if portable() {
        return false;
    }
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    let file = root.join("Browser/chromium-host.json");
    let reg = RegKey::predef(HKEY_CURRENT_USER);
    reg.open_subkey(key(KEYS[0]))
        .and_then(|k| k.get_value::<String, _>(""))
        .is_ok_and(|v| Path::new(&v) == file)
        && fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| v["path"] == exe.to_string_lossy().as_ref())
}

pub fn export(root: &Path) -> Result<()> {
    for firefox in [false, true] {
        let dir = folder(root, firefox);
        fs::create_dir_all(&dir)?;
        for (name, bytes) in [
            (
                "common.js",
                include_bytes!("../extension/common.js").as_slice(),
            ),
            ("scan.js", include_bytes!("../extension/scan.js").as_slice()),
            (
                "video.js",
                include_bytes!("../extension/video.js").as_slice(),
            ),
            (
                "icon.png",
                include_bytes!("../extension/icon.png").as_slice(),
            ),
            (
                "background.js",
                include_bytes!("../extension/background.js").as_slice(),
            ),
            (
                "popup.html",
                include_bytes!("../extension/popup.html").as_slice(),
            ),
            (
                "popup.js",
                include_bytes!("../extension/popup.js").as_slice(),
            ),
            (
                "popup.css",
                include_bytes!("../extension/popup.css").as_slice(),
            ),
        ] {
            fs::write(dir.join(name), bytes)?;
        }
        let mut manifest: Value = serde_json::from_str(include_str!("../extension/manifest.json"))?;
        if firefox {
            manifest.as_object_mut().unwrap().remove("key");
            manifest["background"] = json!({"scripts":["common.js","background.js"]});
            manifest["browser_specific_settings"] = json!({"gecko":{"id":FIREFOX,"strict_min_version":"140.0","data_collection_permissions":{"required":["none"]}}});
        }
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
    }
    Ok(())
}

pub fn stage(root: &Path) -> Result<()> {
    register(root, true, &[])
}

pub fn install_chrome(root: &Path) -> Result<()> {
    ensure!(
        !portable(),
        "Open the installed copy to register the browser bridge."
    );
    register(root, true, &KEYS[..1])
}

pub fn configure(root: &Path, on: bool) -> Result<()> {
    ensure!(
        !portable(),
        "Portable mode leaves browser registration with the installed copy."
    );
    register(root, on, KEYS)
}

fn register(root: &Path, on: bool, keys: &[&str]) -> Result<()> {
    let reg = RegKey::predef(HKEY_CURRENT_USER);
    let exe = env::current_exe()?;
    if on {
        export(root)?;
        write_host_manifests(root, &exe)?;
    }
    for firefox in [false, true] {
        let host_file = root.join(if firefox {
            "Browser/firefox-host.json"
        } else {
            "Browser/chromium-host.json"
        });
        for base in keys.iter().filter(|v| v.ends_with("Mozilla") == firefox) {
            let name = key(base);
            if on {
                reg.create_subkey(name)?
                    .0
                    .set_value("", &host_file.as_os_str())?;
            } else if reg
                .open_subkey(&name)
                .and_then(|k| k.get_value::<String, _>(""))
                .is_ok_and(|path| Path::new(&path) == host_file)
            {
                reg.delete_subkey(name)?;
            }
        }
    }
    Ok(())
}

fn write_host_manifests(root: &Path, exe: &Path) -> Result<()> {
    let base = json!({"name":HOST,"type":"stdio","path":exe,"description":"Internet Aura Manager"});
    for firefox in [false, true] {
        let mut host = base.clone();
        let platform = if firefox {
            host["allowed_extensions"] = json!([FIREFOX]);
            "firefox"
        } else {
            host["allowed_origins"] =
                json!(chromium_origins().collect::<std::collections::BTreeSet<_>>());
            "chromium"
        };
        fs::write(
            root.join(format!("Browser/{platform}-host.json")),
            serde_json::to_vec_pretty(&host)?,
        )?;
    }
    Ok(())
}

pub fn refresh(root: &Path) -> Result<()> {
    export(root)?;
    // Only refresh existing registrations for this same executable.
    let exe = env::current_exe()?;
    let owns_one = ["chromium", "firefox"].iter().any(|platform| {
        fs::read(root.join(format!("Browser/{platform}-host.json")))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|v| v["path"] == exe.to_string_lossy().as_ref())
    });
    if owns_one {
        write_host_manifests(root, &exe)?;
    }
    Ok(())
}

pub fn from_browser(args: &[String]) -> bool {
    args.first()
        .is_some_and(|a| chromium_origins().any(|origin| origin == *a))
        || args.get(1).is_some_and(|a| a == FIREFOX)
}

struct Destination {
    id: String,
    label: String,
    path: PathBuf,
}

fn destinations(settings: &Settings) -> Vec<Destination> {
    let mut items = Vec::new();
    let choices = [
        ("downloads", "Windows Downloads", dirs::download_dir()),
        ("desktop", "Windows Desktop", dirs::desktop_dir()),
        ("documents", "Windows Documents", dirs::document_dir()),
    ];
    for (id, label, folder) in choices {
        if let Some(path) = folder.filter(|p| p.is_dir()) {
            items.push(Destination {
                id: id.into(),
                label: label.into(),
                path,
            });
        }
    }
    for rule in &settings.rules {
        if let Some(path) = rule.folder.as_ref().filter(|p| p.is_dir()) {
            let id = format!(
                "rule:{:x}",
                Sha256::digest(path.as_os_str().as_encoded_bytes())
            );
            if !items.iter().any(|item| item.path == *path) {
                items.push(Destination {
                    id,
                    label: format!("Folder for {}", rule.host),
                    path: path.clone(),
                });
            }
        }
    }
    items
}
pub fn resolve_destination(settings: &Settings, id: &str) -> Result<Option<PathBuf>> {
    if id.is_empty() {
        return Ok(None);
    }
    destinations(settings)
        .into_iter()
        .find(|item| item.id == id)
        .map(|item| Some(item.path))
        .context("The selected destination is unavailable. Choose Aura default or another folder.")
}
fn list_destinations() -> Result<Value> {
    #[derive(Deserialize)]
    struct SavedSettings {
        #[serde(default)]
        settings: Settings,
    }
    let settings = match fs::File::open(root()?.join("queue.json")) {
        Ok(file) => serde_json::from_reader::<_, SavedSettings>(file)?.settings,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(error) => return Err(error.into()),
    };
    let list: Vec<_> = destinations(&settings)
        .into_iter()
        .map(|item| json!({"id":item.id,"label":item.label}))
        .collect();
    Ok(json!({"ok":true,"destinations":list}))
}

pub fn serve() -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut len = [0_u8; 4];
    input.read_exact(&mut len)?;
    let size = u32::from_ne_bytes(len) as usize;
    ensure!((1..=1_048_576).contains(&size), "Invalid native message");
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    let message: Value = serde_json::from_slice(&bytes)?;
    let result = if message["action"] == "version" {
        Ok(json!({"ok":true,"version":env!("CARGO_PKG_VERSION")}))
    } else if message["action"] == "destinations" {
        list_destinations()
    } else if message["action"] == "qualities" {
        crate::youtube::lookup(message["url"].as_str().unwrap_or_default())
            .map(|info| json!({"ok":true,"levels":info.levels,"audio":info.audio,"subtitles":info.subtitles,"live":info.live}))
    } else {
        deliver(&message).map(|()| json!({"ok":true}))
    };
    let answer = match result {
        Ok(reply) => reply,
        Err(e) => json!({"ok":false,"error":e.to_string()}),
    };
    let reply = serde_json::to_vec(&answer)?;
    let mut out = std::io::stdout().lock();
    out.write_all(&(reply.len() as u32).to_ne_bytes())?;
    out.write_all(&reply)?;
    out.flush()?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct Incoming {
    pub urls: Vec<String>,
    #[serde(default)]
    pub quality: u16,
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub destination: String,
}

fn deliver(message: &Value) -> Result<()> {
    if message["action"] == "ping" {
        return Ok(());
    }
    ensure!(message["action"] == "add", "Unexpected browser action");
    let batch: Incoming = serde_json::from_value(message.clone())?;
    let urls = &batch.urls;
    ensure!(
        (1..=500).contains(&urls.len()),
        "Choose 1–500 direct download links"
    );
    for url in urls {
        ensure!(
            matches!(parse_url(url)?.scheme(), "http" | "https"),
            "Paste FTP, FTPS and SFTP links directly into the desktop app."
        );
    }
    submit(&batch)
}

pub fn submit(batch: &Incoming) -> Result<()> {
    let root = root()?;
    let path = enqueue(&root, batch)?;
    let mut cmd = Command::new(env::current_exe()?);
    cmd.arg("--handoff")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if portable() {
        cmd.arg("--portable");
    }
    // The browser manages its short-lived native host. The desktop window
    // should outlive that process even on a cold start.
    let launch = cmd
        .creation_flags(0x01000000)
        .spawn()
        .or_else(|_| cmd.creation_flags(0).spawn());
    if let Err(e) = launch {
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    let reply = path.with_extension("reply");
    for _ in 0..300 {
        thread::sleep(Duration::from_millis(50));
        if let Ok(result) = fs::read_to_string(&reply) {
            let _ = fs::remove_file(&reply);
            ensure!(result == "ok", "{result}");
            return Ok(());
        }
    }
    let _ = fs::remove_file(path);
    bail!("No response from Internet Aura Manager")
}

fn enqueue(root: &Path, batch: &Incoming) -> Result<PathBuf> {
    let dir = root.join("inbox");
    let target = dir.join(format!("{}.json", Uuid::new_v4()));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, batch)?;
    tmp.persist_noclobber(&target)?;
    Ok(target)
}

pub fn acknowledge(path: &Path, answer: &str) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(answer.as_bytes())?;
    tmp.persist(path.with_extension("reply"))?;
    fs::remove_file(path)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn destinations_accept_tokens_for_existing_folders_only() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.rules.push(crate::smart::Rule {
            host: "example.org".into(),
            folder: Some(temp.path().to_owned()),
            priority: Default::default(),
            bandwidth: 0,
            start_when: Default::default(),
            extract_zip: false,
        });
        let list = destinations(&settings);
        let item = list.iter().find(|item| item.path == temp.path()).unwrap();
        assert_eq!(
            resolve_destination(&settings, &item.id).unwrap().as_deref(),
            Some(temp.path())
        );
        assert_eq!(resolve_destination(&settings, "").unwrap(), None);
        assert!(resolve_destination(&settings, &temp.path().to_string_lossy()).is_err());
    }
}
