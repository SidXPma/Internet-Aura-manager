use crate::{
    media::{self, Format, Options},
    model::safe_name,
    transfer::Transfer,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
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

async fn tools(require_runtime: bool) -> Result<PathBuf> {
    let root = crate::browser::root()?;
    let folder = crate::video_tools::directory(&root);
    if crate::video_tools::core_present(&folder)
        && (!require_runtime || folder.join("deno.exe").is_file())
    {
        return Ok(folder);
    }
    crate::video_tools::install(&root, false).await
}

fn helper(tools: &Path, folder: &Path) -> Command {
    let mut cmd = command(&tools.join("yt-dlp.exe"), folder);
    cmd.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-remote-components",
        "--no-cookies",
        "--no-cookies-from-browser",
        "--no-cache-dir",
        "--no-js-runtimes",
    ]);
    let deno = tools.join("deno.exe");
    if deno.is_file() {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }

    cmd.arg("--ffmpeg-location").arg(tools).args([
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
    format!("{resolution},fps,hdr:12,br,vcodec:h264,acodec:aac")
}

fn levels(formats: &Value, duration: Option<f64>) -> Result<Vec<Value>> {
    let mut unique = std::collections::BTreeMap::new();
    let formats = formats.as_array().context("No video formats available")?;
    let audio_size = formats
        .iter()
        .rev()
        .find(|f| f["vcodec"] == "none" && has_audio(f) && f["has_drm"] != true)
        .and_then(|f| estimate(f, duration));
    for fmt in formats {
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
        let hdr = fmt["dynamic_range"].as_str().filter(|v| *v != "SDR");
        let size = estimate(fmt, duration).and_then(|bytes| {
            if fmt["acodec"] == "none" {
                bytes.checked_add(audio_size?)
            } else {
                Some(bytes)
            }
        });
        let rank = (fps, hdr.is_some(), w * h);
        let row = serde_json::json!({"value":value,"width":w,"height":h,"fps":fps,"hdr":hdr,"bytes":size});
        let level = unique.entry(value).or_insert_with(|| (rank, row.clone()));
        if rank >= level.0 {
            *level = (rank, row);
        }
    }
    ensure!(!unique.is_empty(), "No public video resolutions found.");
    Ok(unique
        .into_values()
        .rev()
        .take(64)
        .map(|(_, row)| row)
        .collect())
}

fn has_audio(format: &Value) -> bool {
    format["acodec"]
        .as_str()
        .is_some_and(|codec| !matches!(codec, "none" | ""))
}
fn estimate(format: &Value, duration: Option<f64>) -> Option<u64> {
    format["filesize"]
        .as_u64()
        .or_else(|| format["filesize_approx"].as_u64())
        .or_else(|| {
            let bytes = format["tbr"].as_f64()? * 125.0 * duration?;
            (bytes.is_finite() && bytes > 0.).then_some(bytes as u64)
        })
        .filter(|n| *n > 0)
}

#[derive(serde::Serialize)]
pub struct VideoInfo {
    pub levels: Vec<Value>,
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub duration: Option<f64>,
    pub live: bool,
}

async fn probe(mut command: Command) -> Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut child = command.spawn()?;
    let _group = ProcessGroup::attach(&child)?;
    let mut stdout = child.stdout.take().unwrap().take(8 * 1024 * 1024 + 1);
    let mut stderr = child.stderr.take().unwrap().take(65537);
    tokio::time::timeout(Duration::from_secs(45), async {
        let (mut data, mut errors) = (Vec::new(), Vec::new());
        tokio::try_join!(
            stdout.read_to_end(&mut data),
            stderr.read_to_end(&mut errors)
        )?;
        ensure!(
            data.len() <= 8 * 1024 * 1024 && errors.len() <= 65536,
            "The video lookup returned too much data."
        );
        ensure!(
            child.wait().await?.success(),
            "{}",
            failure(&String::from_utf8_lossy(&errors))
        );
        Ok(data)
    })
    .await
    .context("Looking up media timed out")?
}
pub async fn qualities(input: &str) -> Result<VideoInfo> {
    let url = crate::model::parse_url(input)?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "Use a public video page."
    );
    let youtube = canonical(&url)?;
    let tools = tools(youtube.is_some()).await?;
    let page = youtube.unwrap_or(url);
    let work = tempfile::tempdir()?;
    let mut command = helper(&tools, work.path());
    command.args(["--no-playlist","--playlist-end","1","--simulate",
        "--format-sort-force","-S",&sort_order(0),
        "--print","%(formats.:.{width,height,vcodec,acodec,fps,has_drm,dynamic_range,filesize,filesize_approx,tbr,language})j",
        "--print","%(.{subtitles,automatic_captions,duration,is_live})j","--"
    ]).arg(page.as_str());
    let output = probe(command).await?;
    let data = std::str::from_utf8(&output)?;
    let (formats, info) = data
        .trim()
        .split_once('\n')
        .context("No public video formats found")?;
    let formats: Value = serde_json::from_str(formats)?;
    let info: Value = serde_json::from_str(info)?;
    let audio: std::collections::BTreeSet<_> = formats
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| has_audio(f) && f["has_drm"] != true)
        .filter_map(|f| f["language"].as_str())
        .filter(|s| media::language(s))
        .map(str::to_owned)
        .collect();
    let subtitles: std::collections::BTreeSet<_> = ["subtitles", "automatic_captions"]
        .into_iter()
        .filter_map(|k| info[k].as_object())
        .flat_map(|o| o.keys())
        .filter(|s| media::language(s))
        .cloned()
        .collect();
    Ok(VideoInfo {
        levels: levels(&formats, info["duration"].as_f64()).unwrap_or_default(),
        audio: audio.into_iter().take(120).collect(),
        subtitles: subtitles.into_iter().take(240).collect(),
        duration: info["duration"].as_f64(),
        live: info["is_live"] == true,
    })
}

pub async fn collection(input: &str) -> Result<Vec<Value>> {
    let url = crate::model::parse_url(input)?;
    ensure!(
        matches!(
            url.host_str(),
            Some("youtube.com" | "www.youtube.com" | "m.youtube.com")
        ) && matches!(url.scheme(), "https" | "http")
            && url.port().is_none(),
        "Paste a public YouTube playlist or channel link."
    );
    let mut segments = url.path_segments().into_iter().flatten();
    let first = segments.next().unwrap_or_default();
    let mut collection = Url::parse("https://www.youtube.com/")?;
    if first == "playlist" || first == "watch" {
        let list = url
            .query_pairs()
            .find(|(key, _)| key == "list")
            .map(|(_, v)| v)
            .filter(|id| {
                (3..=128).contains(&id.len())
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            })
            .context("Paste a link that contains a public playlist ID.")?;
        collection.set_path("/playlist");
        collection.query_pairs_mut().append_pair("list", &list);
    } else {
        let (owner, id) = if first.starts_with('@') {
            ("", first)
        } else {
            (first, segments.next().unwrap_or_default())
        };
        ensure!(
            (owner.is_empty() || matches!(owner, "channel" | "c" | "user"))
                && (2..=128).contains(&id.len())
                && !matches!(id, ".." | "."),
            "Paste a public YouTube playlist or channel link."
        );
        let mut path = collection.path_segments_mut().unwrap();
        path.clear();
        if !owner.is_empty() {
            path.push(owner);
        }
        let id = percent_encoding::percent_decode_str(id).decode_utf8()?;
        path.push(&id).push("videos");
    }
    let tools = tools(true).await?;
    let work = tempfile::tempdir()?;
    let mut cmd = helper(&tools, work.path());
    cmd.args([
        "--flat-playlist",
        "--yes-playlist",
        "--lazy-playlist",
        "--playlist-end",
        "100",
        "--simulate",
        "--print",
        "%(.{id,title})j",
        "--",
    ])
    .arg(collection.as_str());
    let mut seen = std::collections::HashSet::new();
    let output = probe(cmd).await?;
    let rows: Vec<_> = std::str::from_utf8(&output)?
        .lines()
        .take(100)
        .filter_map(|line| {
            let entry: Value = serde_json::from_str(line).ok()?;
            let id = entry["id"].as_str()?;
            let mut url = Url::parse("https://www.youtube.com/watch").ok()?;
            url.query_pairs_mut().append_pair("v", id);
            let video = canonical(&url).ok()??;
            if !seen.insert(video.clone()) {
                return None;
            }
            let title: String = entry["title"]
                .as_str()
                .unwrap_or(id)
                .chars()
                .take(150)
                .collect();
            Some(serde_json::json!({"url":video.as_str(),"title":title}))
        })
        .collect();
    ensure!(
        !rows.is_empty(),
        "No public videos were found in that playlist or channel."
    );
    Ok(rows)
}

pub fn lookup(input: &str) -> Result<VideoInfo> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(qualities(input))
}
fn title_name(title: &str, ext: &str) -> String {
    let title = safe_name(&title.replace(['/', '\\'], " - "));
    format!(
        "{}.{ext}",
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
        "The requested stream or audio language was unavailable. Check quality and try again."
    } else if log.contains("no space") || log.contains("not enough space") {
        "There is not enough space for the video and its audio track."
    } else if log.contains("timed out") || log.contains("network") {
        "The site did not respond. Check the connection and retry."
    } else {
        "Media download failed. Check whether the public player and selected options are supported, or update the video tools."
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
async fn verify(tools: &Path, dir: &Path, format: Format) -> Result<Vec<Value>> {
    let demuxer = match format {
        Format::Mp4 | Format::Aac => "mov",
        Format::Mkv | Format::Webm => "matroska",
        _ => format.ext(),
    };
    let probe = command(&tools.join("ffprobe.exe"), dir)
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-f",
            demuxer,
            "-show_entries",
            "stream=codec_type,width,height,codec_name",
            "-of",
            "json",
        ])
        .arg(format!("media.{}", format.ext()))
        .output()
        .await?;
    ensure!(
        probe.status.success(),
        "The downloaded file is not playable."
    );
    let data: Value = serde_json::from_slice(&probe.stdout)?;
    let streams = data["streams"].as_array().context("No playable tracks")?;
    ensure!(
        streams.iter().any(|s| s["codec_type"] == "audio"),
        "The downloaded file has no audio track."
    );
    ensure!(
        format.audio()
            || streams
                .iter()
                .any(|s| s["codec_type"] == "video" && s["width"].as_u64().is_some_and(|w| w > 0)),
        "The downloaded file has no video track."
    );
    Ok(streams.clone())
}

fn media_args(cmd: &mut Command, quality: u16, options: &Options) {
    cmd.args(["--no-playlist", "--playlist-end", "1", "--match-filter"]);
    if let Some(seconds) = options.live_seconds {
        cmd.arg("is_live & !has_drm")
            .args(["--downloader", "ffmpeg", "--downloader-args"])
            .arg(format!("ffmpeg_o:-t {seconds}"))
            .args([
                "--downloader-args",
                "ffmpeg_i:-protocol_whitelist http,https,tcp,tls,crypto",
            ]);
    } else {
        cmd.arg("!is_live & !has_drm");
        if let Some(end) = options.end {
            cmd.arg("--download-sections")
                .arg(format!("*{}-{end}", options.start.unwrap_or(0)))
                .args([
                    "--downloader-args",
                    "ffmpeg_i:-protocol_whitelist http,https,tcp,tls,crypto",
                ]);
        }
    }
    let languages: Vec<_> = options.audio_languages().collect();
    let selector = if options.live_seconds.is_some() {
        "b[protocol^=m3u8]".to_owned()
    } else if languages.is_empty() {
        if options.format.audio() {
            "ba/b"
        } else {
            "bv*+ba/b"
        }
        .to_owned()
    } else if options.format.audio() {
        format!("ba[language={0}]/b[language={0}]", languages[0])
    } else {
        let selected = languages
            .iter()
            .map(|lang| format!("+ba[language={lang}]"))
            .collect::<String>();
        if languages.len() > 1 {
            cmd.arg("--audio-multistreams");
            format!("bv{selected}")
        } else {
            format!("bv{selected}/b[language={}]", languages[0])
        }
    };
    cmd.args([
        "-f",
        &selector,
        "--format-sort-force",
        "-S",
        &sort_order(quality),
    ]);
    let ext = options.format.ext();
    match options.format {
        Format::Mp4 | Format::Mkv => {
            cmd.args(["--merge-output-format", ext, "--remux-video", ext]);
        }
        Format::Webm => {
            cmd.args(["--merge-output-format", "mkv", "--recode-video", "webm"]);
        }
        _ => {
            cmd.args(["--extract-audio", "--audio-format", ext]);
        }
    }
    if !options.subtitles.is_empty() {
        cmd.args(["--write-subs", "--write-auto-subs", "--sub-langs"])
            .arg(options.subtitles.join(","))
            .args(["--convert-subs", "srt"]);
        if options.embed {
            cmd.arg("--embed-subs");
        }
    }
    if options.thumbnail {
        cmd.arg("--write-thumbnail");
    }
}

async fn package(dir: &Path, media: &Path, options: &Options, metadata: Value) -> Result<PathBuf> {
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let out = dir.join("bundle.zip");
    let mut zip = ZipWriter::new(fs::File::create_new(&out)?);
    let opts = SimpleFileOptions::default().large_file(true);
    let mut sources = vec![(
        media.to_path_buf(),
        format!("media.{}", options.format.ext()),
    )];
    let mut subtitles = 0;
    let mut thumbnail = false;
    for candidate in fs::read_dir(dir)? {
        let entry = candidate?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if options.thumbnail
            && matches!(
                name.as_str(),
                "media.jpg" | "media.jpeg" | "media.png" | "media.webp"
            )
        {
            thumbnail = true;
            sources.push((entry.path(), name));
        } else if !options.embed
            && let Some(lang) = name
                .strip_prefix("media.")
                .and_then(|n| n.strip_suffix(".srt"))
            && options.subtitles.iter().any(|s| s == lang)
        {
            subtitles += 1;
            sources.push((entry.path(), name));
        }
    }
    ensure!(
        options.embed || subtitles == options.subtitles.len(),
        "Only {subtitles} of {} requested subtitle languages were available.",
        options.subtitles.len()
    );
    ensure!(
        !options.thumbnail || thumbnail,
        "This video has no downloadable thumbnail."
    );
    for (path, name) in sources {
        use std::io::Read;
        zip.start_file(name, opts)?;
        let mut input = fs::File::open(path)?;
        let mut bytes = vec![0; 1024 * 1024];
        loop {
            let n = input.read(&mut bytes)?;
            if n == 0 {
                break;
            }
            zip.write_all(&bytes[..n])?;
            tokio::task::yield_now().await;
        }
    }
    if options.metadata {
        zip.start_file("metadata.json", opts)?;
        serde_json::to_writer_pretty(&mut zip, &metadata)?;
    }
    zip.finish()?;
    Ok(out)
}

impl Transfer {
    pub(crate) async fn youtube(&self, url: Url) -> Result<()> {
        let youtube = canonical(&url)?;
        let needs_runtime = youtube.is_some();
        let watch = youtube.unwrap_or(url);
        ensure!(
            matches!(watch.scheme(), "http" | "https"),
            "Choose a public video page"
        );
        let source = watch.host_str().unwrap_or("Video");
        self.job.lock().unwrap().phase = "Preparing video tools".into();
        let tools = tools(needs_runtime).await?;
        let (folder, quality, options, path) = {
            let mut j = self.job.lock().unwrap();
            j.phase = "Finding video".into();
            j.done = 0;
            j.total = None;
            j.summary.clear();
            j.validator = None;
            j.parts.clear();
            (j.folder.clone(), j.quality, j.media.clone(), j.partial())
        };
        let work = VideoWork(
            tempfile::Builder::new()
                .prefix(".aura-video-")
                .tempdir_in(folder)?,
        );
        let mut cmd = helper(&tools, work.path());
        let rate = self.rate();
        if rate > 0 {
            cmd.arg("--limit-rate").arg(format!("{rate}K"));
        }
        media_args(&mut cmd, quality, &options);
        cmd.args([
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
                "before_dl:meta %(.{title,channel,uploader,duration,upload_date,width,height,fps,dynamic_range,filesize,filesize_approx})j",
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
        let mut metadata = Value::Null;
        let ext = options.format.ext();
        let mut totals = std::collections::HashMap::new();
        let (mut stdout, mut stderr) = (true, true);
        let deadline = options.live_seconds.map(|seconds| {
            tokio::time::Instant::now() + Duration::from_secs(u64::from(seconds) + 150)
        });
        let live_timeout = async {
            if let Some(end) = deadline {
                tokio::time::sleep_until(end).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::pin!(live_timeout);
        while stdout || stderr {
            tokio::select! {
                _=&mut live_timeout=>bail!("The livestream stalled. Try a fresh public link."),
                next=out.next_line(), if stdout=>{
                    let Some(line)=next? else { stdout=false;continue };
                    let mut j=self.job.lock().unwrap();
                    if let Some(json)=line.strip_prefix("meta ") {
                        let meta:Value=serde_json::from_str(json)?;
                        if !j.custom_name && let Some(title)=meta["title"].as_str() {
                            j.name=title_name(title,options.extension());
                        }
                        j.total=meta["filesize"].as_u64().or_else(||meta["filesize_approx"].as_u64());
                        metadata=meta;
                        j.phase=if options.live_seconds.is_some() {"Recording livestream"} else if options.format.audio() {"Downloading audio"} else {"Downloading video"}.into();
                        j.active=1;
                    } else if let Some((track,n))=line.strip_prefix("p ").and_then(|s|s.split_once(' ')) && let Ok(bytes)=n.parse::<u64>() {
                        totals.insert(track.to_owned(),bytes);
                        j.done=totals.values().sum();
                        if j.total.is_some_and(|n|n<j.done){j.total=None;}
                        if totals.len()>1 {j.phase="Downloading audio".into();}
                    } else if line=="merge"{
                        j.phase="Combining tracks".into();
                    } else if line.strip_prefix("done ")==Some(ext){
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
            "No playable media was produced. Check the public link, selected audio language or recording mode."
        );
        let mut media = work.path().join(format!("media.{ext}"));
        let streams = tokio::time::timeout(
            Duration::from_secs(30),
            verify(&tools, work.path(), options.format),
        )
        .await
        .context("Media verification timed out")??;
        if options.embed {
            ensure!(
                streams
                    .iter()
                    .filter(|s| s["codec_type"] == "subtitle")
                    .count()
                    >= options.subtitles.len(),
                "Not all requested subtitle languages could be embedded."
            );
        }
        ensure!(
            streams
                .iter()
                .filter(|s| s["codec_type"] == "audio")
                .count()
                >= options.audio_languages().count(),
            "The saved file is missing a requested audio track."
        );
        if options.bundle() {
            self.job.lock().unwrap().phase = "Packaging media".into();
            media = package(work.path(), &media, &options, metadata).await?;
        }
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
        let detail = streams
            .iter()
            .find(|s| s["codec_type"] == "video")
            .map(|s| format!("{} × {} · ", s["width"], s["height"]))
            .unwrap_or_default();
        j.summary = format!(
            "{source} · {detail}{}{}",
            ext.to_uppercase(),
            if options.bundle() { " in ZIP" } else { "" }
        );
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
            {"width":7680,"height":4320,"fps":120,"dynamic_range":"HDR10","filesize_approx":2000,"acodec":"none"},
            {"vcodec":"none","acodec":"opus","filesize":300},
            {"width":1280,"height":720,"fps":60},
            {"width":1920,"height":1080,"has_drm":true},
            {"width":96,"height":72,"vcodec":"none"}
        ]), None)
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["value"], 4320);
        assert_eq!(rows[0]["hdr"], "HDR10");
        assert_eq!(rows[0]["fps"], 120);
        assert_eq!(rows[0]["bytes"], 2300);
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
            let name = title_name(raw, "mp4");
            assert_eq!(safe_name(&name), name);
            assert!(name.ends_with(".mp4"));
        }
    }
}
