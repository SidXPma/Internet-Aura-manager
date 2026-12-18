use anyhow::{Context, Result, ensure};
use percent_encoding::percent_decode_str;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub type Shared = Arc<Mutex<Job>>;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub folder: PathBuf,
    pub parallel: usize,
    pub connections: usize,
    pub limit: u32, // KiB/s shared by the entire queue, zero means unlimited
    pub dark: bool,
    pub adaptive: bool,
    pub recovery: bool,
    pub background: bool,
    pub widget: bool,
    pub clipboard: bool,
    pub notifications: bool,
    pub updates: bool,
    pub network_aware: bool,
    pub respect_metered: bool,
    pub low_memory: bool,
    pub battery_saver: bool,
    pub privacy_mode: bool,
    pub defender_scan: bool,
    pub watched_hosts: Vec<String>,
    pub local_api: bool,
    pub rules: Vec<crate::smart::Rule>,
    pub interface: crate::appearance::Options,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folder: dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default(),
            parallel: 3,
            connections: 8,
            limit: 0,
            dark: false,
            adaptive: true,
            recovery: true,
            background: true,
            widget: false,
            clipboard: false,
            notifications: true,
            updates: true,
            network_aware: true,
            respect_metered: true,
            low_memory: false,
            battery_saver: true,
            privacy_mode: false,
            defender_scan: false,
            watched_hosts: vec![],
            local_api: false,
            rules: vec![],
            interface: Default::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=8).contains(&self.parallel)
                && (1..=16).contains(&self.connections)
                && self.limit <= 1_000_000,
            "Invalid transfer limits"
        );
        ensure!(self.rules.len() <= 50, "Add up to 50 website rules.");
        let mut hosts = std::collections::HashSet::new();
        for rule in &self.rules {
            rule.validate()?;
            ensure!(hosts.insert(&rule.host), "Use one rule per hostname.");
        }
        self.interface.validate()?;
        ensure!(
            self.watched_hosts.len() <= 100,
            "Watch up to 100 hostnames."
        );
        for host in &self.watched_hosts {
            crate::security::validate_host(host)?;
        }
        check_dir(&self.folder)
    }
}

pub fn check_dir(dir: &Path) -> Result<()> {
    ensure!(
        dir.is_absolute() && dir.is_dir(),
        "Choose an existing download folder"
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Queued,
    Downloading,
    Paused,
    Failed,
    Complete,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub next: u64,
    pub end: u64, // exclusive
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    File,
    Youtube,
    Video,
    Hls,
    Page,
    Site,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferOptions {
    pub priority: Priority,
    pub bandwidth: u32,
    pub mirrors: Vec<String>,
}
impl TransferOptions {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.bandwidth <= 1_000_000,
            "The download speed limit must be between 0 and 1,000,000 KiB/s."
        );
        ensure!(self.mirrors.len() <= 7, "Enter up to seven mirror URLs.");
        for mirror in &self.mirrors {
            ensure!(
                mirror.len() <= 8192 && matches!(parse_url(mirror)?.scheme(), "http" | "https"),
                "Mirror URLs must use HTTP or HTTPS."
            );
        }
        Ok(())
    }
    fn check_mirrors(&self, kind: Kind, url: &Url, expected: &str) -> Result<()> {
        if self.mirrors.is_empty() {
            return Ok(());
        }
        ensure!(
            kind == Kind::File
                && matches!(url.scheme(), "http" | "https")
                && expected.len() == 64
                && expected.bytes().all(|b| b.is_ascii_hexdigit()),
            "Mirrors require a direct HTTP/HTTPS file and its published SHA-256 checksum."
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub quality: u16,
    #[serde(default)]
    pub media: crate::media::Options,
    #[serde(default)]
    pub transfer: TransferOptions,
    #[serde(default)]
    pub smart: crate::smart::Options,
    #[serde(default)]
    pub units: usize,
    #[serde(default)]
    pub summary: String,
    pub id: String,
    pub url: String,
    pub folder: PathBuf,
    pub name: String,
    pub custom_name: bool,
    pub expected: String,
    #[serde(skip)]
    pub advertised_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_sha256: Option<String>,
    pub created: u64,
    pub scheduled: u64,
    pub finished: u64,
    #[serde(default)]
    pub recoveries: u32,
    pub status: Status,
    pub error: String,
    pub total: Option<u64>,
    pub validator: Option<String>,
    pub parts: Vec<Segment>,
    pub done: u64,
    #[serde(skip)]
    pub speed: u64,
    #[serde(skip)]
    pub phase: String,
    #[serde(skip)]
    pub active: usize,
    #[serde(skip)]
    pub estimate: u64,
    #[serde(default)]
    pub extracted: Option<String>,
}

#[derive(Deserialize)]
pub struct Add {
    #[serde(default)]
    pub quality: u16,
    #[serde(default)]
    pub media: crate::media::Options,
    #[serde(default)]
    pub transfer: TransferOptions,
    #[serde(default)]
    pub smart: crate::smart::Options,
    #[serde(default)]
    pub kind: Option<Kind>,
    pub urls: Vec<String>,
    pub folder: PathBuf,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default)]
    pub scheduled: u64,
    #[serde(default)]
    pub allow_duplicate: bool,
}

pub fn parse_url(input: &str) -> Result<Url> {
    ensure!(input.trim().len() <= 8192, "The download URL is too long.");
    let url = Url::parse(input.trim()).context("Enter an HTTP, HTTPS, FTP, FTPS or SFTP link")?;
    ensure!(
        matches!(url.scheme(), "http" | "https" | "ftp" | "ftps" | "sftp")
            && url.has_host()
            && (url.username().is_empty() || url.scheme() == "sftp")
            && url.password().is_none(),
        "Use HTTP, HTTPS, FTP, FTPS or SFTP without embedded passwords."
    );
    Ok(url)
}

pub fn safe_name(input: &str) -> String {
    normalize_name(input, 112)
}

fn normalize_name(input: &str, limit: usize) -> String {
    // Keep server-supplied filenames inside the selected directory on Windows.
    let safe: String = input
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .map(|c| {
            if c.is_control()
                || r#"<>:"|?*"#.contains(c)
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                '_'
            } else {
                c
            }
        })
        .take(8192)
        .collect();
    let trimmed = safe.trim_matches([' ', '.']);
    let count = trimmed.chars().count();
    let shortened;
    let name = if count > limit {
        let suffix = trimmed
            .rsplit_once('.')
            .filter(|(stem, ext)| !stem.is_empty() && (1..=10).contains(&ext.chars().count()))
            .map(|(_, ext)| format!(".{ext}"))
            .unwrap_or_default();
        let stem = trimmed
            .chars()
            .take(limit - suffix.chars().count())
            .collect::<String>();
        shortened = format!("{}{suffix}", stem.trim_end_matches([' ', '.']));
        shortened.as_str()
    } else {
        trimmed
    };
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let device = matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        base.strip_prefix(p)
            .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
    });
    if name.is_empty() {
        "download".into()
    } else if device {
        format!("_{name}")
    } else {
        name.into()
    }
}

pub fn decoded_name(s: &str) -> String {
    safe_name(&percent_decode_str(s).decode_utf8_lossy())
}

impl Add {
    pub fn jobs(&self) -> Result<Vec<Job>> {
        check_dir(&self.folder)?;
        ensure!(
            (1..=500).contains(&self.urls.len()),
            "Add between 1 and 500 links"
        );
        ensure!(
            self.urls.len() == 1 || (self.name.is_empty() && self.expected.is_empty()),
            "A filename and checksum can only be set for one file"
        );
        ensure!(
            self.expected.is_empty()
                || (self.expected.len() == 64
                    && self.expected.bytes().all(|c| c.is_ascii_hexdigit())),
            "Enter a 64-digit SHA-256 value"
        );
        self.media.validate()?;
        self.transfer.validate()?;
        ensure!(
            self.transfer.mirrors.is_empty() || self.urls.len() == 1,
            "Add mirrors to one download at a time."
        );
        let custom = !self.name.is_empty();
        ensure!(self.quality <= 32768, "Invalid video quality");
        ensure!(
            !custom || safe_name(&self.name) == self.name,
            "Choose a valid filename without paths or reserved characters"
        );
        self.urls
            .iter()
            .map(|input| {
                let mut url = parse_url(input)?;
                url.set_fragment(None);
                let mut kind = self.kind.unwrap_or_else(|| {
                    if !matches!(url.scheme(), "http" | "https") {
                        return Kind::File;
                    }
                    let path = url.path().to_ascii_lowercase();
                    if path.ends_with(".m3u8") {
                        Kind::Hls
                    } else if path.ends_with(".mpd") {
                        Kind::Video
                    } else {
                        Kind::File
                    }
                });
                if matches!(kind, Kind::File | Kind::Youtube | Kind::Video) {
                    if let Some(video) = crate::youtube::canonical(&url)? {
                        url = video;
                        kind = Kind::Youtube;
                    } else {
                        ensure!(kind != Kind::Youtube, "Paste a YouTube video link");
                    }
                }
                ensure!(
                    kind == Kind::File || matches!(url.scheme(), "http" | "https"),
                    "Media and offline pages require HTTP or HTTPS"
                );
                self.transfer.check_mirrors(kind, &url, &self.expected)?;
                self.smart.validate(kind, &url)?;
                let ext = self.media.extension();
                let name = if kind == Kind::Youtube && !custom {
                    format!(
                        "YouTube-{}.{ext}",
                        url.query().unwrap().trim_start_matches("v=")
                    )
                } else if kind == Kind::Video && !custom {
                    format!("Video.{ext}")
                } else if custom {
                    self.name.clone()
                } else if matches!(kind, Kind::Site | Kind::Page) {
                    let suffix = if kind == Kind::Page { "page" } else { "site" };
                    format!(
                        "{}-{suffix}.zip",
                        safe_name(url.host_str().unwrap_or("offline"))
                            .chars()
                            .take(90)
                            .collect::<String>()
                    )
                } else {
                    decoded_name(
                        url.path_segments()
                            .and_then(|mut p| p.next_back())
                            .unwrap_or(""),
                    )
                };
                if matches!(kind, Kind::Youtube | Kind::Video) {
                    ensure!(
                        name.to_ascii_lowercase().ends_with(&format!(".{ext}")),
                        "Choose a .{ext} filename for this media download"
                    );
                }
                if matches!(kind, Kind::Site | Kind::Page) {
                    ensure!(
                        name.to_ascii_lowercase().ends_with(".zip"),
                        "Choose a .zip filename for offline reading"
                    );
                }
                Ok(Job {
                    kind,
                    quality: if matches!(kind, Kind::Youtube | Kind::Video) {
                        self.quality
                    } else {
                        0
                    },
                    media: self.media.clone(),
                    transfer: self.transfer.clone(),
                    smart: self.smart.clone(),
                    units: 0,
                    summary: String::new(),
                    id: Uuid::new_v4().to_string(),
                    url: url.to_string(),
                    folder: self.folder.clone(),
                    name,
                    custom_name: custom,
                    expected: self.expected.to_ascii_lowercase(),
                    advertised_sha256: None,
                    verified_sha256: None,
                    created: now(),
                    scheduled: self.scheduled,
                    finished: 0,
                    recoveries: 0,
                    status: Status::Queued,
                    error: String::new(),
                    total: None,
                    validator: None,
                    parts: vec![],
                    done: 0,
                    speed: 0,
                    phase: String::new(),
                    active: 0,
                    estimate: 0,
                    extracted: None,
                })
            })
            .collect()
    }
}

impl Job {
    pub fn partial(&self) -> PathBuf {
        self.folder.join(format!(".aura-{}.part", self.id))
    }

    pub fn resumable(&self, total: u64, tag: &str) -> bool {
        if self.total != Some(total)
            || self.validator.as_deref() != Some(tag)
            || self
                .partial()
                .symlink_metadata()
                .map_or(true, |m| !m.is_file() || m.len() != total)
        {
            return false;
        }
        let mut parts = self.parts.clone();
        parts.sort_by_key(|s| s.start);
        let (mut pos, mut count) = (0, 0);
        for s in parts {
            if pos != s.start || s.start > s.next || s.next > s.end || s.end > total {
                return false;
            }
            count += s.next - s.start;
            pos = s.end;
        }
        pos == total && count == self.done
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    pub settings: Settings,
    pub jobs: Vec<Job>,
}

impl State {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("queue.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let mut state: Self =
            serde_json::from_reader(fs::File::open(&path)?).with_context(|| {
                format!(
                    "Could not read {}. Your saved queue is unchanged.",
                    path.display()
                )
            })?;
        for j in &mut state.jobs {
            // A completed name may include a collision suffix added at publication.
            ensure!(
                Uuid::parse_str(&j.id).is_ok()
                    && normalize_name(&j.name, 124) == j.name
                    && j.folder.is_absolute(),
                "Invalid path in saved queue"
            );
            let url = parse_url(&j.url)?;
            j.media.validate()?;
            j.transfer.validate()?;
            j.transfer.check_mirrors(j.kind, &url, &j.expected)?;
            j.smart.validate(j.kind, &url)?;
            ensure!(
                j.extracted
                    .as_ref()
                    .is_none_or(|name| safe_name(name) == *name),
                "Invalid extraction folder in saved queue."
            );
            if j.status == Status::Downloading {
                j.status = if state.settings.recovery {
                    Status::Queued
                } else {
                    Status::Paused
                };
            }
        }
        if state.settings.privacy_mode {
            state.jobs.retain(|job| job.status != Status::Complete);
        }
        Ok(state)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        tmp.write_all(&serde_json::to_vec(self)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(root.join("queue.json"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths() {
        assert_eq!(decoded_name("..%2F..%5Ccon.txt"), "_con.txt");
        assert_eq!(safe_name("..  "), "download");
        assert_eq!(safe_name("a.txt:ads"), "a.txt_ads");
        assert_eq!(safe_name("LPT3.zip"), "_LPT3.zip");
        assert!(safe_name(&format!("{}.zip", "long".repeat(66))).ends_with(".zip"));
        assert!(parse_url("file:///C:/foobar").is_err());
        assert!(parse_url("https://user:pass@example.org").is_err());
    }
    #[test]
    fn restores_interrupted_jobs_and_keeps_manual_pauses() {
        let folder = tempfile::tempdir().unwrap();
        let batch = Add {
            kind: None,
            quality: 0,
            media: Default::default(),
            transfer: Default::default(),
            smart: Default::default(),
            allow_duplicate: false,
            urls: vec![
                "https://example.org/one".into(),
                "https://example.org/two".into(),
            ],
            folder: folder.path().into(),
            name: String::new(),
            scheduled: 0,
            expected: String::new(),
        };
        let mut jobs = batch.jobs().unwrap();
        jobs[0].status = Status::Downloading;
        jobs[1].status = Status::Paused;
        let state = State {
            jobs,
            ..Default::default()
        };
        state.save(folder.path()).unwrap();
        let restored = State::load(folder.path()).unwrap();
        assert_eq!(restored.jobs[0].status, Status::Queued);
        assert_eq!(restored.jobs[1].status, Status::Paused);
        let mut paused = state;
        paused.settings.recovery = false;
        paused.save(folder.path()).unwrap();
        let restored = State::load(folder.path()).unwrap();
        assert_eq!(restored.jobs[0].status, Status::Paused);
    }

    #[test]
    fn migrate_older_preferences_without_turning_on_clipboard() {
        let prefs: Settings =
            serde_json::from_str(r#"{"parallel":2,"connections":5,"limit":50,"dark":true}"#)
                .unwrap();
        assert_eq!((prefs.parallel, prefs.connections, prefs.limit), (2, 5, 50));
        assert!(prefs.dark && prefs.recovery && prefs.adaptive);
        assert!(!prefs.clipboard && !prefs.widget);
    }
}
