use crate::model::Settings;
use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::{Url, header::HeaderMap};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const BACKUP_MAGIC: &[u8] = b"AURA-SETTINGS-1\0";

pub fn validate_host(host: &str) -> Result<()> {
    ensure!(
        host.len() <= 253
            && host.contains('.')
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }),
        "Use a hostname without a scheme, path or wildcard in the source watchlist."
    );
    Ok(())
}

pub fn source_warning(url: &str, settings: &Settings) -> Option<&'static str> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?.trim_end_matches('.');
    if settings.watched_hosts.iter().any(|value| {
        let value = value.to_ascii_lowercase();
        host == value
            || host
                .strip_suffix(&value)
                .is_some_and(|prefix| prefix.ends_with('.'))
    }) {
        Some("This source matches your hostname watchlist.")
    } else if matches!(url.scheme(), "http" | "ftp") {
        Some("This source uses an unencrypted connection.")
    } else {
        None
    }
}

pub fn response_digest(headers: &HeaderMap, full_response: bool) -> Result<Option<String>> {
    for name in ["repr-digest", "content-digest"] {
        if name == "content-digest" && !full_response {
            break;
        }
        let mut found = None;
        for value in headers.get_all(name) {
            for field in value.to_str()?.split(',') {
                let Some((algorithm, encoded)) = field.trim().split_once('=') else {
                    continue;
                };
                if algorithm != "sha-256" {
                    continue;
                }
                let encoded = encoded
                    .split(';')
                    .next()
                    .and_then(|value| value.strip_prefix(':')?.strip_suffix(':'))
                    .context("Malformed SHA-256 response digest")?;
                let bytes = BASE64_STANDARD.decode(encoded)?;
                ensure!(bytes.len() == 32, "Malformed SHA-256 response digest");
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                ensure!(
                    found.as_ref().is_none_or(|prior| *prior == hex),
                    "Conflicting SHA-256 response digests"
                );
                found = Some(hex);
            }
        }
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

fn defender() -> Option<PathBuf> {
    let platform = env::var_os("ProgramData")
        .map(PathBuf::from)?
        .join("Microsoft/Windows Defender/Platform");
    fs::read_dir(platform)
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let path = entry.path().join("MpCmdRun.exe");
            Some((path.metadata().ok()?.modified().ok()?, path))
        })
        .max()
        .map(|(_, path)| path)
        .or_else(|| {
            let path =
                PathBuf::from(env::var_os("ProgramFiles")?).join("Windows Defender/MpCmdRun.exe");
            path.is_file().then_some(path)
        })
}

pub async fn scan(path: &Path, size: u64) -> Result<()> {
    let exe = defender().context("Microsoft Defender Antivirus is unavailable.")?;
    let child = tokio::process::Command::new(exe)
        .args(["-Scan", "-ScanType", "3", "-File"])
        .arg(path)
        .creation_flags(0x08000000)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("Could not start Microsoft Defender Antivirus.")?;
    let status = tokio::time::timeout(Duration::from_secs(600), child.wait_with_output())
        .await
        .context("Microsoft Defender scan timed out.")??
        .status;
    ensure!(
        status.success()
            && path
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_file() && meta.len() == size),
        "Microsoft Defender did not clear this file ({status}). Review Windows Security."
    );
    Ok(())
}

fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len())?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI copies the input and allocates its result with LocalAlloc.
    unsafe {
        let success = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if success == 0 {
            return Err(std::io::Error::last_os_error())
                .context("Windows could not open the encrypted settings for this account.");
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

pub fn backup(path: &Path, settings: &Settings) -> Result<()> {
    let data = protect(&serde_json::to_vec(settings)?, true)?;
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("Choose a backup folder.")?)?;
    file.write_all(BACKUP_MAGIC)?;
    file.write_all(&data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub fn restore(path: &Path) -> Result<Settings> {
    const LIMIT: u64 = 1024 * 1024;
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= LIMIT,
        "The settings backup is too large."
    );
    let encrypted = data
        .strip_prefix(BACKUP_MAGIC)
        .context("Not an Aura settings backup.")?;
    let settings: Settings = serde_json::from_slice(&protect(encrypted, false)?)?;
    settings.validate()?;
    Ok(settings)
}

pub fn clean_inbox(root: &Path) {
    if let Ok(entries) = fs::read_dir(root.join("inbox")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "reply")
                && path
                    .file_stem()
                    .and_then(|id| id.to_str())
                    .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
                && path.symlink_metadata().is_ok_and(|meta| {
                    meta.is_file()
                        && meta
                            .modified()
                            .ok()
                            .and_then(|time| time.elapsed().ok())
                            .is_some_and(|elapsed| elapsed >= Duration::from_secs(86400))
                })
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn verifies_whole_representation_and_ignores_partial_content_digest() {
        let mut headers = HeaderMap::new();
        let encoded = BASE64_STANDARD.encode([1_u8; 32]);
        let value = HeaderValue::from_str(&format!("sha-256=:{encoded}:")).unwrap();
        headers.insert("content-digest", value.clone());
        assert_eq!(response_digest(&headers, false).unwrap(), None);
        assert_eq!(
            response_digest(&headers, true).unwrap(),
            Some("01".repeat(32))
        );
        headers.insert("repr-digest", value);
        assert_eq!(
            response_digest(&headers, false).unwrap(),
            Some("01".repeat(32))
        );
        headers.append("repr-digest", HeaderValue::from_static("sha-256=:bad:"));
        assert!(response_digest(&headers, false).is_err());
    }

    #[test]
    fn backup_round_trips_and_rejects_tampered_data() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.aurabackup");
        let settings = Settings {
            folder: folder.path().into(),
            privacy_mode: true,
            ..Settings::default()
        };
        backup(&path, &settings).unwrap();
        let restored = restore(&path).unwrap();
        assert_eq!(restored.folder, settings.folder);
        assert!(restored.privacy_mode);
        let mut data = fs::read(&path).unwrap();
        assert!(!data.windows(12).any(|part| part == b"privacy_mode"));
        let middle = data.len() / 2;
        data[middle] ^= 1;
        fs::write(&path, data).unwrap();
        assert!(restore(&path).is_err());
    }

    #[test]
    fn source_watchlist_matches_domains_and_subdomains_only() {
        let settings = Settings {
            watched_hosts: vec!["example.com".into()],
            ..Settings::default()
        };
        assert!(source_warning("https://cdn.example.com./file", &settings).is_some());
        assert!(source_warning("https://otherexample.com/file", &settings).is_none());
        assert!(source_warning("http://otherexample.com/file", &settings).is_some());
        assert!(validate_host("https://example.com/").is_err());
    }
}
