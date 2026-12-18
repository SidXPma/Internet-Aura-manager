use crate::model::{Job, Kind, Priority, Settings, Status, check_dir, parse_url, safe_name};
use anyhow::{Context, Result, ensure};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartWhen {
    #[default]
    Ready,
    Unmetered,
    Idle,
    Night,
}

pub fn nighttime() -> bool {
    let mut time = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time) };
    time.wHour >= 23 || time.wHour < 6
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub start_when: StartWhen,
    pub extract_zip: bool,
    pub refresh_url: String,
}

impl Options {
    pub fn validate(&self, kind: Kind, url: &Url) -> Result<()> {
        if !self.refresh_url.is_empty() {
            ensure!(
                self.refresh_url.len() <= 8192
                    && kind == Kind::File
                    && matches!(url.scheme(), "http" | "https")
                    && matches!(parse_url(&self.refresh_url)?.scheme(), "http" | "https"),
                "Refresh links require a direct HTTP or HTTPS download."
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub host: String,
    pub folder: Option<PathBuf>,
    pub priority: Priority,
    pub bandwidth: u32,
    pub start_when: StartWhen,
    pub extract_zip: bool,
}

impl Rule {
    pub fn validate(&self) -> Result<()> {
        let host = self.host.as_str();
        let url = Url::parse(&format!("https://{host}/")).context("Enter a website hostname.")?;
        ensure!(
            !host.is_empty()
                && host.len() <= 253
                && url.host_str().is_some_and(|h| h == host)
                && url.path() == "/"
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none(),
            "Enter a plain lowercase hostname, such as example.com."
        );
        ensure!(self.bandwidth <= 1_000_000, "Invalid website speed limit.");
        if let Some(folder) = &self.folder {
            ensure!(
                folder.is_absolute(),
                "Website rule folders must be absolute paths."
            );
        }
        Ok(())
    }
}

pub fn apply_rule(settings: &Settings, job: &mut Job, use_rule_folder: bool) -> Result<()> {
    let url = parse_url(&job.url)?;
    let host = url.host_str().unwrap_or_default();
    let Some(rule) = settings
        .rules
        .iter()
        .filter(|r| {
            host == r.host
                || host
                    .strip_suffix(&r.host)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
        .max_by_key(|r| r.host.len())
    else {
        return Ok(());
    };

    if use_rule_folder
        && job.folder == settings.folder
        && let Some(folder) = &rule.folder
    {
        check_dir(folder)?;
        job.folder.clone_from(folder);
    }
    if job.transfer.priority == Priority::Normal {
        job.transfer.priority = rule.priority;
    }
    if job.transfer.bandwidth == 0 {
        job.transfer.bandwidth = rule.bandwidth;
    }
    if job.smart.start_when == StartWhen::Ready {
        job.smart.start_when = rule.start_when;
    }
    job.smart.extract_zip |= rule.extract_zip;
    Ok(())
}

pub fn duplicate(old: &Job, new: &Job) -> bool {
    old.url == new.url
        && old.kind == new.kind
        && old.quality == new.quality
        && old.media == new.media
        && old.folder == new.folder
        && (!new.custom_name || old.name.eq_ignore_ascii_case(&new.name))
        && old.expected == new.expected
        && (old.status != Status::Complete || old.folder.join(&old.name).is_file())
}

/// Reuse the normal file name validation on every path component. Skip no
/// entries: a suspicious path invalidates the extraction as a whole.
fn zip_path(raw: &str) -> Result<PathBuf> {
    let path = raw.trim_end_matches('/');
    ensure!(!path.contains('\\') && !path.is_empty(), "Unsafe ZIP path.");
    let path = Path::new(path);
    ensure!(
        path.components()
            .all(|part| matches!(part, Component::Normal(name)
            if name.to_str().is_some_and(|s| safe_name(s) == s))),
        "Unsafe ZIP path."
    );
    Ok(path.to_owned())
}

pub async fn extract_zip(source: &Path) -> Result<String> {
    const MAX_FILES: usize = 4096;
    const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
    let folder = source.parent().context("No extraction directory")?;
    let mut archive = zip::ZipArchive::new(File::open(source)?)?;
    ensure!(archive.len() <= MAX_FILES, "ZIP has too many entries.");
    let bytes = (0..archive.len()).try_fold(0u64, |total, i| {
        let size = archive.by_index_raw(i)?.size();
        anyhow::Ok(total.saturating_add(size))
    })?;
    ensure!(
        bytes <= MAX_BYTES,
        "ZIP exceeds the 4 GiB extraction limit."
    );
    crate::performance::check_space(folder, bytes)?;
    let staging = tempfile::Builder::new()
        .prefix(".aura-extract-")
        .tempdir_in(folder)?;
    let mut buffer = vec![0; 64 * 1024];
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        ensure!(
            !entry.encrypted()
                && entry
                    .unix_mode()
                    .is_none_or(|mode| matches!(mode & 0o170000, 0 | 0o100000 | 0o040000)),
            "ZIP contains encrypted or special entries."
        );
        let relative = zip_path(&entry.name()?)?;
        ensure!(entry.enclosed_name().is_some(), "Unsafe ZIP path.");
        let target = staging.path().join(relative);
        if entry.is_dir() {
            fs::create_dir_all(target)?;
        } else {
            fs::create_dir_all(target.parent().unwrap())?;
            let mut file = File::create_new(&target)?;
            let mut remaining = entry.size();
            loop {
                let n = entry.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                remaining = remaining
                    .checked_sub(n as u64)
                    .context("ZIP size mismatch.")?;
                file.write_all(&buffer[..n])?;
                tokio::task::yield_now().await;
            }
            ensure!(remaining == 0, "Truncated ZIP entry.");
            crate::transfer::mark_internet(&target);
        }
        tokio::task::yield_now().await;
    }
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    // The staging directory is published with a no-replacement move. It is
    // removed on error or cancellation while the verified archive stays put.
    use std::os::windows::ffi::OsStrExt;
    let from: Vec<_> = staging
        .path()
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    for n in 0..1000 {
        let name = safe_name(&if n == 0 {
            format!("{stem} - extracted")
        } else {
            format!(
                "{} - extracted ({n})",
                stem.chars().take(86).collect::<String>()
            )
        });
        let to: Vec<_> = folder
            .join(&name)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: both strings are valid NUL-terminated Windows paths.
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) }
            != 0
        {
            return Ok(name);
        }
        let error = std::io::Error::last_os_error();
        if !folder.join(&name).exists() {
            return Err(error).context("Could not publish the extracted files.");
        }
    }
    anyhow::bail!("Too many existing extraction folders.")
}
