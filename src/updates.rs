use crate::setup::{ASSET, VERSION};
use anyhow::{Context, Result, ensure};
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, time::Duration};

const RELEASE: &str = "https://api.github.com/repos/SidXPma/Internet-Aura-manager/releases/latest";
const REPO: &str = "https://github.com/SidXPma/Internet-Aura-manager/releases/download";
const SUMS: &str = "SHA256SUMS.txt";

fn version(s: &str) -> Option<[u32; 3]> {
    let mut fields = s.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let field = fields.next()?;
        *n = field.parse().ok()?;
        if field != n.to_string() {
            return None;
        }
    }
    fields.next().is_none().then_some(numbers)
}
fn newer(release: &Value) -> Result<Option<&str>> {
    ensure!(
        release["draft"] == false && release["prerelease"] == false,
        "Not a stable release"
    );
    let number = release["tag_name"]
        .as_str()
        .and_then(|n| n.strip_prefix('v'))
        .context("Missing version")?;
    let latest = version(number).context("Invalid release version")?;
    Ok((latest > version(VERSION).unwrap()).then_some(number))
}
fn asset<'a>(release: &'a Value, number: &str, name: &str) -> Result<(String, &'a str)> {
    let target = format!("{REPO}/v{number}/{name}");
    let file = release["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["name"] == name))
        .context("Missing official release file")?;
    ensure!(
        file["browser_download_url"] == target,
        "Unexpected release URL"
    );
    let digest = file["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .context("Release has no SHA-256")?;
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256"
    );
    Ok((target, digest))
}
fn verify_bytes(bytes: &[u8], expected: &str) -> Result<()> {
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == expected,
        "Update checksum mismatch"
    );
    Ok(())
}
async fn fetch(client: &Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    ensure!(
        response.status().is_success(),
        "Download redirected outside GitHub"
    );
    let mut data = Vec::new();
    while let Some(bytes) = response.chunk().await? {
        ensure!(
            bytes.len() <= limit - data.len(),
            "Update exceeds the size limit"
        );
        data.extend_from_slice(&bytes);
    }
    Ok(data)
}
pub struct Update {
    pub version: String,
    path: tempfile::TempPath,
    hash: String,
}
impl Update {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn verify(&self) -> Result<()> {
        ensure!(
            self.path.metadata()?.len() <= 64 * 1024 * 1024,
            "Invalid update size"
        );
        self.verify_file(&self.path)
    }
    pub fn verify_file(&self, path: &Path) -> Result<()> {
        verify_bytes(&fs::read(path)?, &self.hash)
    }
}
fn stage(root: &Path, number: &str, bytes: &[u8], hash: &str, sums: &str) -> Result<Update> {
    ensure!(
        sums.lines().any(|l| l == format!("{hash}  {ASSET}")),
        "Update is missing from SHA256SUMS.txt"
    );
    ensure!(bytes.starts_with(b"MZ"), "Invalid Windows update");
    verify_bytes(bytes, hash)?;
    let mut f = tempfile::Builder::new()
        .prefix("pending-")
        .suffix(".update")
        .tempfile_in(root)?;
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    Ok(Update {
        version: number.to_string(),
        path: f.into_temp_path(),
        hash: hash.to_string(),
    })
}
pub async fn check(root: &Path) -> Result<Option<Update>> {
    let client = Client::builder()
        .https_only(true)
        .user_agent(concat!("InternetAuraManager/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(90))
        .connect_timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 5
                && attempt.url().scheme() == "https"
                && matches!(
                    attempt.url().host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                            | "api.github.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?;
    let release: Value = serde_json::from_slice(&fetch(&client, RELEASE, 1024 * 1024).await?)?;
    let Some(number) = newer(&release)? else {
        return Ok(None);
    };
    let (url, digest) = asset(&release, number, ASSET)?;
    let (sums_url, sums_digest) = asset(&release, number, SUMS)?;
    let checksums = fetch(&client, &sums_url, 16 * 1024).await?;
    verify_bytes(&checksums, sums_digest)?;
    let bytes = fetch(&client, &url, 64 * 1024 * 1024).await?;
    stage(
        root,
        number,
        &bytes,
        digest,
        std::str::from_utf8(&checksums)?,
    )
    .map(Some)
}

#[derive(Default)]
pub struct Manager {
    pub pending: Option<Update>,
    // true for a manual request, false for a scheduled one
    checking: Option<bool>,
}
impl Manager {
    pub fn disable(&mut self) {
        self.pending = None;
    }
    pub fn start(
        &mut self,
        root: &Path,
        manual: bool,
        runtime: &tokio::runtime::Runtime,
        proxy: tao::event_loop::EventLoopProxy<crate::queue::Event>,
    ) -> Option<String> {
        if let Some(pending) = &self.pending {
            return Some(format!("Version {} will install on Exit.", pending.version));
        }
        if self.checking.is_some() {
            return manual.then(|| "Already checking for updates…".into());
        }
        let stamp = root.join("last-update-check");
        if !manual
            && fs::metadata(&stamp)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d < Duration::from_secs(86400))
        {
            return None;
        }
        self.checking = Some(manual);
        let root = root.to_path_buf();
        runtime.spawn(async move {
            let result = check(&root).await.map_err(|e| e.to_string());
            if matches!(result, Ok(None)) {
                let _ = fs::write(stamp, []);
            }
            let _ = proxy.send_event(crate::queue::Event::Update(result));
        });
        manual.then(|| "Checking GitHub for updates…".into())
    }
    pub fn finish(
        &mut self,
        result: Result<Option<Update>, String>,
        enabled: bool,
    ) -> Option<String> {
        let manual = self.checking.take()?;
        if !manual && !enabled {
            return None;
        }
        match result {
            Ok(Some(update)) => {
                let message = format!(
                    "Version {} is verified. Choose Exit to install it.",
                    update.version
                );
                self.pending = Some(update);
                Some(message)
            }
            Ok(None) => Some(format!("You're up to date (v{VERSION}).")),
            Err(e) => manual.then(|| format!("Could not check for updates. {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn updates_require_an_official_newer_release() {
        let mut meta = json!({"tag_name":"v9.1.0","prerelease":false,"draft":false,"assets":[{
            "name":ASSET,"browser_download_url":"https://example.org/setup.exe","digest":format!("sha256:{}","0".repeat(64))}]});
        assert_eq!(newer(&meta).unwrap(), Some("9.1.0"));
        assert!(asset(&meta, "9.1.0", ASSET).is_err());
        meta["assets"][0]["browser_download_url"] = json!(format!("{REPO}/v9.1.0/{ASSET}"));
        assert!(asset(&meta, "9.1.0", ASSET).is_ok());
        meta["tag_name"] = json!("v0.1.0");
        assert_eq!(newer(&meta).unwrap(), None);
        meta["tag_name"] = json!("v9.1.0-beta.1");
        assert!(newer(&meta).is_err());
        meta["prerelease"] = json!(true);
        assert!(newer(&meta).is_err());
    }
    #[test]
    fn update_checks_download_and_staged_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let payload = b"MZ fixture";
        let hash = format!("{:x}", Sha256::digest(payload));
        let sums = format!("{hash}  {ASSET}\r\n");
        assert!(stage(temp.path(), "9.1.0", payload, &hash, "").is_err());
        assert!(stage(temp.path(), "9.1.0", b"MZ modified", &hash, &sums).is_err());
        let update = stage(temp.path(), "9.1.0", payload, &hash, &sums).unwrap();
        update.verify().unwrap();
        fs::write(update.path(), b"MZ changed").unwrap();
        assert!(update.verify().is_err());
    }
}
