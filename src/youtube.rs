use crate::{model::safe_name, transfer::Transfer};
use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::Ordering,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
};
use windows_sys::Win32::{Foundation::CloseHandle, System::JobObjects::*};

/// Only hand a single validated, public watch URL to the video helper. Drop
/// playlist state, tracking parameters, timestamps and any other query data.
pub fn canonical(url: &Url) -> Result<Option<Url>> {
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    let mut segments = url.path_segments().into_iter().flatten();
    let first = segments.next().unwrap_or_default();
    let id = match host {
        "youtu.be" | "www.youtu.be" => first.to_owned(),
        "youtube.com"
        | "www.youtube.com"
        | "m.youtube.com"
        | "music.youtube.com"
        | "youtube-nocookie.com"
        | "www.youtube-nocookie.com" => match first {
            "watch" => url
                .query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default(),
            "shorts" | "embed" | "live" | "v" => segments.next().unwrap_or_default().to_owned(),
            _ => String::new(),
        },
        _ => return Ok(None),
    };
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        "Use a single YouTube video or Short link. Channels and playlists are unsupported."
    );
    Ok(Some(Url::parse(&format!(
        "https://www.youtube.com/watch?v={id}"
    ))?))
}

// yt-dlp may run Node and FFmpeg. Keep its whole process tree tied to the
// transfer so pausing, closing or dropping the future also stops those tools.
struct ProcessGroup(isize);
impl ProcessGroup {
    fn attach(child: &Child) -> Result<Self> {
        let process = child.raw_handle().context("No process handle")?;
        // SAFETY: child owns a live process handle. We own the job handle until
        // Drop and pass a correctly sized extended-limit structure to Win32.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let group = Self(handle as isize);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
            ) == 0
                || AssignProcessToJobObject(handle, process) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(group)
        }
    }
}
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // SAFETY: this is the unique job handle created above.
        unsafe {
            CloseHandle(self.0 as _);
        }
    }
}

// Windows may keep a just-terminated child's output open for a short time.
// Let the writer release its handles before TempDir attempts cleanup.
struct VideoWork(tempfile::TempDir);
impl VideoWork {
    fn path(&self) -> &Path {
        self.0.path()
    }
}
impl Drop for VideoWork {
    fn drop(&mut self) {
        use std::os::windows::fs::OpenOptionsExt;
        for _ in 0..50 {
            let Ok(mut files) = fs::read_dir(self.path()) else {
                break;
            };
            let busy = files.any(|entry| {
                entry.is_ok_and(|e| {
                    e.file_type().is_ok_and(|t| t.is_file())
                        && fs::OpenOptions::new()
                            .read(true)
                            .share_mode(0)
                            .open(e.path())
                            .is_err_and(|err| matches!(err.raw_os_error(), Some(32 | 33)))
                })
            });
            if !busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn tools() -> Result<PathBuf> {
    let folder = dirs::data_local_dir()
        .context("Local AppData unavailable")?
        .join("Internet Aura Manager/Tools");
    ensure!(
        ["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe"]
            .iter()
            .all(|tool| folder.join(tool).is_file()),
        "Install the video tools with Install-VideoTools.ps1, then retry."
    );
    Ok(folder)
}

fn helper(tools: &Path, folder: &Path) -> Command {
    let mut cmd = command(&tools.join("yt-dlp.exe"), folder);
    cmd.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-remote-components",
        "--no-cookies",
        "--no-cookies-from-browser",
        "--no-playlist",
        "--no-cache-dir",
        "--no-js-runtimes",
    ]);
    let node = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .map(|p| p.join("nodejs/node.exe"));
    if let Some(node) = node.filter(|p| p.is_file()) {
        cmd.arg("--js-runtimes")
            .arg(format!("node:{}", node.display()));
    }

    cmd.arg("--ffmpeg-location").arg(tools).args([
        "--match-filter",
        "!is_live",
        "--playlist-end",
        "1",
        "--socket-timeout",
        "18",
        "--encoding",
        "utf-8",
        "--no-warnings",
    ]);
    cmd
}

fn sort_order(quality: u16) -> String {
    let resolution = if quality == 0 {
        "res".into()
    } else {
        format!("res:{quality}")
    };
    format!("{resolution},fps,br,vcodec:h264,acodec:aac")
}

fn levels(formats: &Value) -> Result<Vec<Value>> {
    let mut unique = std::collections::BTreeMap::new();
    for fmt in formats.as_array().context("No video formats available")? {
        let (Some(w), Some(h)) = (fmt["width"].as_u64(), fmt["height"].as_u64()) else {
            continue;
        };
        if w == 0
            || h == 0
            || w > 32768
            || h > 32768
            || fmt["vcodec"] == "none"
            || fmt["has_drm"] == true
        {
            continue;
        }
        let fps = fmt["fps"].as_f64().unwrap_or_default().round() as u64;
        let value = w.min(h);
        let level = unique.entry(value).or_insert((0, 0, 0));
        if (fps, w * h) > (level.0, level.1 * level.2) {
            *level = (fps, w, h);
        }
    }
    ensure!(!unique.is_empty(), "No public video resolutions found.");
    Ok(unique.into_iter().rev().take(64).map(|(value,(fps,width,height))|serde_json::json!({"value":value,"width":width,"height":height,"fps":fps})).collect())
}

pub async fn qualities(input: &str) -> Result<Vec<Value>> {
    let url = crate::model::parse_url(input)?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "Use a public video page."
    );
    let page = canonical(&url)?.unwrap_or(url);
    let tools = tools()?;
    let work = tempfile::tempdir()?;
    let child = helper(&tools, work.path())
        .args([
            "--simulate",
            "--print",
            "%(formats.:.{width,height,vcodec,acodec,fps,has_drm})j",
            "--",
        ])
        .arg(page.as_str())
        .spawn()?;
    let _group = ProcessGroup::attach(&child)?;
    let output = tokio::time::timeout(Duration::from_secs(35), child.wait_with_output())
        .await
        .context("Looking up video quality timed out")??;
    ensure!(
        output.status.success(),
        "{}",
        failure(&String::from_utf8_lossy(&output.stderr))
    );
    levels(&serde_json::from_slice(&output.stdout).context("No public video formats found")?)
}

pub fn lookup(input: &str) -> Result<Vec<Value>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(qualities(input))
}
fn title_name(title: &str) -> String {
    let title = safe_name(&title.replace(['/', '\\'], " - "));
    format!(
        "{}.mp4",
        title
            .chars()
            .take(100)
            .collect::<String>()
            .trim_end_matches([' ', '.'])
    )
}
fn failure(log: &str) -> &'static str {
    let log = log.to_ascii_lowercase();
    if [
        "private video",
        "sign in",
        "login",
        "logged-in",
        "logged in",
        "members-only",
        "age-restricted",
        "drm",
    ]
    .iter()
    .any(|s| log.contains(s))
    {
        "This site requires access or sign-in. Only public, unprotected videos can be downloaded."
    } else if log.contains("unavailable") || log.contains("removed") {
        "This video is unavailable. Check the link and try a public video."
    } else if log.contains("requested format") {
        "No MP4 was available at that quality. Try Best or update the video tools."
    } else if log.contains("no space") || log.contains("not enough space") {
        "There is not enough space for the video and its audio track."
    } else if log.contains("timed out") || log.contains("network") {
        "The site did not respond. Check the connection and retry."
    } else {
        "Video download failed. Check the public video link or update the video tools."
    }
}
fn command(path: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.current_dir(dir)
        .creation_flags(0x08000000)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}
async fn verify(tools: &Path, dir: &Path) -> Result<(u64, u64)> {
    let probe = command(&tools.join("ffprobe.exe"), dir)
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-f",
            "mov",
            "-show_entries",
            "stream=codec_type,width,height",
            "-of",
            "json",
            "media.mp4",
        ])
        .output()
        .await?;
    ensure!(
        probe.status.success(),
        "The downloaded file is not a playable MP4."
    );
    let data: Value = serde_json::from_slice(&probe.stdout)?;
    let streams = data["streams"]
        .as_array()
        .context("No tracks in the downloaded video")?;
    ensure!(
        streams.iter().any(|s| s["codec_type"] == "audio"),
        "The downloaded video has no audio track."
    );
    streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .and_then(|s| Some((s["width"].as_u64()?, s["height"].as_u64()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .context("The downloaded file has no video track.")
}

impl Transfer {
    pub(crate) async fn youtube(&self, url: Url) -> Result<()> {
        let watch = canonical(&url)?.unwrap_or(url);
        ensure!(
            matches!(watch.scheme(), "http" | "https"),
            "Choose a public video page"
        );
        let source = watch.host_str().unwrap_or("Video");
        let tools = tools()?;
        let (folder, quality, path) = {
            let mut j = self.job.lock().unwrap();
            j.phase = "Finding video".into();
            j.done = 0;
            j.total = None;
            j.summary.clear();
            j.validator = None;
            j.parts.clear();
            (j.folder.clone(), j.quality, j.partial())
        };
        let work = VideoWork(
            tempfile::Builder::new()
                .prefix(".aura-video-")
                .tempdir_in(folder)?,
        );
        let mut cmd = helper(&tools, work.path());
        let rate = self.limiter.limit.load(Ordering::Relaxed);
        if rate > 0 {
            cmd.arg("--limit-rate").arg(format!("{rate}K"));
        }
        cmd.args(["-f", "bv*+ba/b", "--format-sort-force", "-S"])
            .arg(sort_order(quality))
            .args([
                "--merge-output-format",
                "mp4",
                "--remux-video",
                "mp4",
                "--retries",
                "3",
                "--extractor-retries",
                "2",
                "--abort-on-unavailable-fragments",
                "--no-simulate",
                "--newline",
                "--progress",
                "--progress-delta",
                "0.25",
                "--print",
                "before_dl:meta %(.{title,height,filesize,filesize_approx})j",
                "--print",
                "after_move:done %(ext)s",
                "--progress-template",
                "download:p %(info.format_id)s %(progress.downloaded_bytes)s",
                "--progress-template",
                "postprocess:merge",
                "-o",
                "media.%(ext)s",
                "--",
            ])
            .arg(watch.as_str());
        let mut child = cmd.spawn().context("Cannot start the video helper")?;
        let _group = ProcessGroup::attach(&child).context("Cannot manage the video helper")?;
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut err = BufReader::new(child.stderr.take().unwrap()).lines();
        let mut errors = String::new();
        let mut finished = false;
        let mut totals = std::collections::HashMap::new();
        let (mut stdout, mut stderr) = (true, true);
        while stdout || stderr {
            tokio::select! {
                next=out.next_line(), if stdout=>{
                    let Some(line)=next? else { stdout=false;continue };
                    let mut j=self.job.lock().unwrap();
                    if let Some(json)=line.strip_prefix("meta ") {
                        let meta:Value=serde_json::from_str(json)?;
                        if !j.custom_name && let Some(title)=meta["title"].as_str() {
                            j.name=title_name(title);
                        }
                        j.total=meta["filesize"].as_u64().or_else(||meta["filesize_approx"].as_u64());
                        j.phase="Downloading video".into();
                        j.active=1;
                    } else if let Some((track,n))=line.strip_prefix("p ").and_then(|s|s.split_once(' ')) && let Ok(bytes)=n.parse::<u64>() {
                        totals.insert(track.to_owned(),bytes);
                        j.done=totals.values().sum();
                        if j.total.is_some_and(|n|n<j.done){j.total=None;}
                        if totals.len()>1 {j.phase="Downloading audio".into();}
                    } else if line=="merge"{
                        j.phase="Combining tracks".into();
                    } else if line=="done mp4"{
                        finished=true;
                    }
                }
                next=err.next_line(),if stderr=>{
                    if let Some(msg)=next? {
                        if errors.len()<16384 {errors.push_str(&msg);}
                    } else {stderr=false;}
                }
            }
        }
        if !child.wait().await?.success() {
            bail!("{}", failure(&errors));
        }
        ensure!(
            finished,
            "Choose a published video. Live broadcasts are unsupported."
        );
        let (width, height) =
            tokio::time::timeout(Duration::from_secs(30), verify(&tools, work.path()))
                .await
                .context("Video verification timed out")??;
        let media = work.path().join("media.mp4");
        let len = fs::metadata(&media)?.len();
        ensure!(len > 0, "The video file is empty");
        if let Ok(meta) = path.symlink_metadata() {
            ensure!(meta.is_file(), "Unexpected partial file type");
            fs::remove_file(&path)?;
        }
        fs::rename(media, path)?;
        let mut j = self.job.lock().unwrap();
        j.done = len;
        j.total = Some(len);
        j.summary = format!("{source} · {width} × {height} · MP4 with audio");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_public_resolutions_in_descending_order() {
        let rows = levels(&serde_json::json!([
            {"width":720,"height":1280,"fps":30},
            {"width":7680,"height":4320,"fps":60},
            {"width":1280,"height":720,"fps":60},
            {"width":1920,"height":1080,"has_drm":true},
            {"width":96,"height":72,"vcodec":"none"}
        ]))
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["value"], 4320);
        assert_eq!(rows[1]["fps"], 60);
        assert!(sort_order(0).starts_with("res,"));
    }
    #[test]
    fn canonical_video_links_only() {
        for link in [
            "https://youtu.be/BaW_jenozKc?si=example",
            "https://www.youtube.com/watch?list=test&v=BaW_jenozKc&t=1",
            "https://m.youtube.com/shorts/BaW_jenozKc",
            "https://www.youtube-nocookie.com/embed/BaW_jenozKc",
        ] {
            assert_eq!(
                canonical(&Url::parse(link).unwrap())
                    .unwrap()
                    .unwrap()
                    .as_str(),
                "https://www.youtube.com/watch?v=BaW_jenozKc"
            );
        }
        for link in [
            "https://youtube.com/playlist?list=abc",
            "https://youtube.com/watch?v=bad",
            "https://youtu.be/--help",
            "https://youtube.com:8080/watch?v=BaW_jenozKc",
        ] {
            assert!(canonical(&Url::parse(link).unwrap()).is_err());
        }
        assert!(
            canonical(&Url::parse("https://youtube.com.example.org/watch?v=BaW_jenozKc").unwrap())
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn video_titles_are_safe_and_keep_mp4_suffix() {
        for raw in ["CON", "./a:b/..\\f.exe", &"x".repeat(152)] {
            let name = title_name(raw);
            assert_eq!(safe_name(&name), name);
            assert!(name.ends_with(".mp4"));
        }
    }
}
