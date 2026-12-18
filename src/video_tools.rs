use anyhow::{Context, Result, ensure};
use reqwest::{Client, redirect::Policy};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncWriteExt;

const YT: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
const FFMPEG: &str =
    "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";
const FFMPEG_SHA256: &str = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
const DENO: &str =
    "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
const TOOLS: [&str; 4] = ["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe"];

pub fn directory(root: &Path) -> PathBuf {
    root.join("Tools")
}

pub fn core_present(folder: &Path) -> bool {
    present(folder, &TOOLS[..3])
}

fn present(folder: &Path, names: &[&str]) -> bool {
    names.iter().all(|name| {
        folder
            .join(name)
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    })
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .user_agent(concat!("InternetAuraManager/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(35))
        .timeout(Duration::from_secs(240))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() < 8
                && attempt.url().scheme() == "https"
                && matches!(
                    attempt.url().host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?)
}

async fn checksum(client: &Client, url: &str, name: Option<&str>) -> Result<String> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            body.len() + chunk.len() <= 64 * 1024,
            "Tool checksum file is too large."
        );
        body.extend_from_slice(&chunk);
    }
    let hash = std::str::from_utf8(&body)?
        .lines()
        .find_map(|line| {
            if name.is_none()
                && let Some((label, value)) = line.split_once(':')
                && label.trim() == "Hash"
            {
                return sha256(value.trim());
            }
            let mut fields = line.split_whitespace();
            let hash = fields.next()?;
            if let Some(name) = name
                && fields.next()?.trim_start_matches('*') != name
            {
                return None;
            }
            sha256(hash)
        })
        .context("The publisher did not provide a valid SHA-256 checksum.")?;
    Ok(hash)
}

fn sha256(value: &str) -> Option<String> {
    (value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

async fn download(client: &Client, url: &str, path: &Path, expected: &str) -> Result<()> {
    const MAX: u64 = 512 * 1024 * 1024;
    let mut response = client.get(url).send().await?.error_for_status()?;
    ensure!(
        response.status().is_success(),
        "Could not download the tool."
    );
    let mut file = tokio::fs::File::create(path).await?;
    let mut sha = Sha256::new();
    let mut size = 0;
    while let Some(chunk) = response.chunk().await? {
        size += chunk.len() as u64;
        ensure!(size <= MAX, "Video tool download exceeds the size limit.");
        sha.update(&chunk);
        file.write_all(&chunk).await?;
    }
    ensure!(
        format!("{:x}", sha.finalize()) == expected,
        "Video tool SHA-256 mismatch."
    );
    file.sync_all().await?;
    Ok(())
}

fn extract(archive: &Path, folder: &Path, names: &[&str]) -> Result<()> {
    const MAX: u64 = 256 * 1024 * 1024;
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    for name in names {
        let entry = zip
            .file_names()
            .filter_map(Result::ok)
            .filter(|path| path.rsplit('/').next() == Some(*name))
            .collect::<Vec<_>>();
        ensure!(entry.len() == 1, "Expected one {name} in the tool archive.");
        let member = entry[0].to_string();
        let mut entry = zip.by_name(&member)?;
        ensure!(
            entry.is_file() && !entry.is_symlink() && entry.size() <= MAX,
            "Invalid {name} in the tool archive."
        );
        let size = entry.size();
        let mut output = File::create_new(folder.join(name))?;
        ensure!(
            io::copy(&mut entry.by_ref().take(MAX + 1), &mut output)? == size,
            "Incomplete tool archive entry."
        );
        output.sync_all()?;
    }
    Ok(())
}

pub async fn install(root: &Path, refresh: bool) -> Result<PathBuf> {
    let folder = directory(root);
    if !refresh && present(&folder, &TOOLS) {
        return Ok(folder);
    }
    fs::create_dir_all(&folder)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("install.lock"))?;
    let wait = async {
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok::<_, io::Error>(()),
                Err(std::fs::TryLockError::WouldBlock) => {
                    tokio::time::sleep(Duration::from_millis(200)).await
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(600), wait)
        .await
        .context("Video tools are already being installed.")??;
    if !refresh && present(&folder, &TOOLS) {
        return Ok(folder);
    }
    let stage = tempfile::Builder::new()
        .prefix(".aura-tools-")
        .tempdir_in(&folder)?;
    let client = client()?;
    let yt = async {
        if refresh || !present(&folder, &TOOLS[..1]) {
            let hash = checksum(&client, &format!("{YT}/SHA2-256SUMS"), Some("yt-dlp.exe")).await?;
            download(
                &client,
                &format!("{YT}/yt-dlp.exe"),
                &stage.path().join("yt-dlp.exe"),
                &hash,
            )
            .await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    let archive = |url: &'static str,
                   pinned_hash: Option<&'static str>,
                   names: &'static [&'static str],
                   filename: &'static str| {
        let stage = stage.path().to_owned();
        let should_install = refresh || !present(&folder, names);
        let client = client.clone();
        async move {
            if should_install {
                let hash = match pinned_hash {
                    Some(hash) => hash.to_owned(),
                    None => checksum(&client, &format!("{url}.sha256sum"), None).await?,
                };
                let path = stage.join(filename);
                download(&client, url, &path, &hash).await?;
                extract(&path, &stage, names)?;
            }
            Ok::<_, anyhow::Error>(())
        }
    };
    tokio::try_join!(
        yt,
        archive(
            FFMPEG,
            Some(FFMPEG_SHA256),
            &["ffmpeg.exe", "ffprobe.exe"],
            "ffmpeg.zip"
        ),
        archive(DENO, None, &["deno.exe"], "deno.zip"),
    )
    .context(
        "Video tool setup could not finish. Check your connection and retry in Settings → Updates.",
    )?;
    for name in TOOLS {
        let verified = stage.path().join(name);
        if verified.is_file() {
            tempfile::TempPath::try_from_path(verified)?
                .persist(folder.join(name))
                .with_context(|| {
                    format!("Could not replace {name}. Pause active video downloads and retry.")
                })?;
        }
    }
    Ok(folder)
}
