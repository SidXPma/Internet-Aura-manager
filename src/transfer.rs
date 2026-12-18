use crate::model::*;
use anyhow::{Context, Result, bail, ensure};
use futures_util::{
    StreamExt,
    stream::{self, FuturesUnordered},
};
use reqwest::{Client, Response, StatusCode, header::*};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

const MIN_SPLIT: u64 = 1024 * 1024;

#[derive(Default)]
pub struct Limiter {
    pub limit: AtomicU32,
    next: tokio::sync::Mutex<Option<Instant>>,
}

impl Limiter {
    pub(crate) async fn allow(&self, count: usize) -> usize {
        if self.limit.load(Ordering::Relaxed) == 0 {
            return count;
        }
        // Queue short time slices across all jobs. Hold the async lock while
        // waiting so a change to the cap takes effect within one slice.
        let mut next = self.next.lock().await;
        let rate = self.limit.load(Ordering::Relaxed) as usize * 1024;
        if rate == 0 {
            *next = None;
            return count;
        }
        let now = Instant::now();
        let at = next.unwrap_or(now);
        if at > now {
            tokio::time::sleep_until(at.into()).await;
        }
        let size = count.min((rate / 25).clamp(1, 65536));
        // Compensate for timer granularity without accumulating idle credit.
        let base = at.max(Instant::now() - Duration::from_millis(40));
        *next = Some(base + Duration::from_secs_f64(size as f64 / rate as f64));
        size
    }
}

#[derive(Clone)]
pub struct Transfer {
    pub clients: Arc<HttpClients>,
    pub job: Shared,
    pub connections: usize,
    pub adaptive: bool,
    pub limiter: Arc<Limiter>,
    pub job_limiter: Arc<Limiter>,
    pub allocation: Arc<crate::performance::Connections>,
    pub low_memory: bool,
    pub defender_scan: bool,
}

pub struct HttpClients {
    direct: Client,
    scoped: Mutex<VecDeque<(reqwest::Url, Client)>>,
}
impl HttpClients {
    pub fn new() -> Result<Self> {
        Ok(Self {
            direct: Self::builder()
                .redirect(reqwest::redirect::Policy::limited(10))
                .build()?,
            scoped: Mutex::new(VecDeque::new()),
        })
    }
    fn builder() -> reqwest::ClientBuilder {
        Client::builder()
            .user_agent(concat!("InternetAuraManager/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(35))
            .pool_idle_timeout(Duration::from_secs(45))
            .pool_max_idle_per_host(2)
    }
    fn scoped(&self, base: &reqwest::Url) -> Result<Client> {
        let origin = base.origin();
        let key = reqwest::Url::parse(&origin.ascii_serialization())?;
        let mut cache = self.scoped.lock().unwrap();
        if let Some(index) = cache.iter().position(|(known, _)| *known == key) {
            let item = cache.remove(index).unwrap();
            let client = item.1.clone();
            cache.push_front(item);
            return Ok(client);
        }
        let client = Self::builder()
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                let url = attempt.url();
                if attempt.previous().len() < 8
                    && url.origin() == origin
                    && url.username().is_empty()
                    && url.password().is_none()
                {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()?;
        cache.push_front((key, client.clone()));
        if cache.len() > 8 {
            cache.pop_back();
        }
        Ok(client)
    }
}
fn header(h: &HeaderMap, k: HeaderName) -> Option<&str> {
    h.get(k)?.to_str().ok()
}

struct Source {
    url: String,
    tag: String,
    blocked: Mutex<Option<Instant>>,
}
impl Source {
    fn new(url: String, tag: String) -> Self {
        Self {
            url,
            tag,
            blocked: Mutex::default(),
        }
    }
    fn wait(&self) -> Duration {
        self.blocked
            .lock()
            .unwrap()
            .map_or(Duration::ZERO, |until| {
                until.saturating_duration_since(Instant::now())
            })
    }
    fn cooldown(&self, error: &anyhow::Error) {
        let wait = error
            .downcast_ref::<ServerBusy>()
            .map_or(Duration::from_secs(5), |busy| {
                busy.delay.max(Duration::from_secs(5))
            });
        // An extreme Retry-After makes this source ineligible for this attempt.
        let until = Instant::now() + wait.min(Duration::from_secs(7200));
        let mut blocked = self.blocked.lock().unwrap();
        *blocked = Some(blocked.map_or(until, |old| old.max(until)));
    }
}

fn expired(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status)
        .is_some_and(|s| matches!(s.as_u16(), 401 | 403 | 410))
}

fn ranged(response: &Response) -> Option<(u64, String)> {
    if response.status() != StatusCode::PARTIAL_CONTENT || !identity(response) {
        return None;
    }
    let (start, end, size) = byte_range(response.headers())?;
    if start != 0 || end != 1 || size == 0 {
        return None;
    }
    Some((size, validator(response.headers())?))
}

fn validator(h: &HeaderMap) -> Option<String> {
    header(h, ETAG)
        .filter(|v| v.starts_with('"') && v.ends_with('"'))
        .or_else(|| header(h, LAST_MODIFIED))
        .map(str::to_owned)
}

fn filename(h: &HeaderMap) -> Option<String> {
    let disposition = header(h, CONTENT_DISPOSITION)?;
    let mut plain = None;
    for field in disposition.split(';').skip(1) {
        let Some((key, raw)) = field.trim().split_once('=') else {
            continue;
        };
        let v = raw.trim().trim_matches('"');
        if key.eq_ignore_ascii_case("filename*")
            && let Some(encoded) = v.splitn(3, '\'').nth(2)
        {
            return Some(decoded_name(encoded));
        }
        if key.eq_ignore_ascii_case("filename") && !v.is_empty() {
            plain = Some(safe_name(v));
        }
    }
    plain
}

pub(crate) fn byte_range(h: &HeaderMap) -> Option<(u64, u64, u64)> {
    let (span, total) = header(h, CONTENT_RANGE)?
        .strip_prefix("bytes ")?
        .split_once('/')?;
    let (start, last) = span.split_once('-')?;
    Some((
        start.parse().ok()?,
        last.parse::<u64>().ok()?.checked_add(1)?,
        total.parse().ok()?,
    ))
}

pub(crate) fn identity(r: &Response) -> bool {
    header(r.headers(), CONTENT_ENCODING).is_none_or(|v| v.eq_ignore_ascii_case("identity"))
}

// A free worker claims an unassigned interval first, then splits the largest
// outstanding tail. The existing worker observes its new end before every write.
fn claim(parts: &mut Vec<Segment>, busy: &HashSet<usize>) -> Option<usize> {
    let (index, s) = parts
        .iter()
        .enumerate()
        .filter(|(_, s)| s.next < s.end)
        .max_by_key(|(i, s)| (!busy.contains(i), s.end - s.next))?;
    if !busy.contains(&index) {
        return Some(index);
    }
    if s.end - s.next < MIN_SPLIT {
        return None;
    }
    let end = s.end;
    let mid = s.next + (end - s.next) / 2;
    parts[index].end = mid;
    parts.push(Segment {
        start: mid,
        next: mid,
        end,
    });
    Some(parts.len() - 1)
}

#[derive(Debug)]
struct UnsupportedRange;
impl std::fmt::Display for UnsupportedRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Inconsistent byte ranges")
    }
}
impl std::error::Error for UnsupportedRange {}

#[derive(Debug)]
struct ServerBusy {
    status: StatusCode,
    delay: Duration,
}

impl std::fmt::Display for ServerBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Server busy ({}). Retry later.", self.status)
    }
}
impl std::error::Error for ServerBusy {}

pub(crate) fn check_status(r: Response) -> Result<Response> {
    if matches!(r.status().as_u16(), 429 | 503) {
        let delay = header(r.headers(), RETRY_AFTER)
            .and_then(|value| {
                value
                    .parse::<u64>()
                    .ok()
                    .map(Duration::from_secs)
                    .or_else(|| {
                        httpdate::parse_http_date(value)
                            .ok()?
                            .duration_since(std::time::SystemTime::now())
                            .ok()
                    })
            })
            .unwrap_or_default();
        return Err(ServerBusy {
            status: r.status(),
            delay,
        }
        .into());
    }
    Ok(r.error_for_status()?)
}

pub(crate) fn transient(err: &anyhow::Error) -> bool {
    err.downcast_ref::<reqwest::Error>().is_some_and(|e| {
        e.is_timeout()
            || e.is_connect()
            || e.is_body()
            || e.is_decode()
            || e.status()
                .is_some_and(|s| s.is_server_error() || matches!(s.as_u16(), 408 | 429))
    }) || err.downcast_ref::<std::io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::HostUnreachable
        )
    })
}
pub(crate) fn recovery_delay(err: &anyhow::Error, count: u32) -> Option<u64> {
    let delay = (15u64 << count.min(5)).min(300);
    if let Some(busy) = err.downcast_ref::<ServerBusy>() {
        return (busy.delay.as_secs() <= 3600 && count < 6)
            .then(|| delay.max(busy.delay.as_secs()));
    }
    if !transient(err) {
        return None;
    }
    let disconnected = err
        .downcast_ref::<reqwest::Error>()
        .is_some_and(|e| e.is_connect());
    (count < 8 || disconnected).then_some(delay)
}

// Compare throughput before and after a concurrency increase. If more
// requests add little throughput, return to the previous level and cool down.
struct Adaptive {
    target: usize,
    ceiling: usize,
    reference: Option<(usize, u64)>,
    cooldown: u8,
}
impl Adaptive {
    fn new(ceiling: usize, remaining: u64, limit: u32) -> Self {
        let mut controller = Self {
            target: if remaining >= 32 * 1024 * 1024 {
                ceiling.min(4)
            } else {
                ceiling
            },
            ceiling,
            reference: None,
            cooldown: 0,
        };
        controller.target = controller.target.min(controller.cap(limit));
        controller
    }
    fn cap(&self, limit: u32) -> usize {
        if limit == 0 {
            self.ceiling
        } else {
            self.ceiling.min(limit.div_ceil(512) as usize)
        }
    }
    fn sample(&mut self, speed: u64, limit: u32, active: usize, remaining: u64) {
        let cap = self.cap(limit);
        if cap < self.target {
            self.target = cap;
            self.reference = None;
            return;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return;
        }
        if let Some((previous, baseline)) = self.reference.take()
            && speed < baseline.saturating_mul(110) / 100
        {
            self.target = previous.min(cap);
            self.cooldown = 12;
            return;
        }
        if speed == 0
            || active < self.target
            || remaining < MIN_SPLIT * self.target as u64
            || self.target >= cap
            || (limit > 0 && speed >= limit as u64 * 950)
        {
            return;
        }
        self.reference = Some((self.target, speed));
        self.target = (self.target * 2).min(cap);
    }
}
impl Transfer {
    pub(crate) fn scoped_client(&self, base: &reqwest::Url) -> Result<Client> {
        self.clients.scoped(base)
    }
    pub(crate) fn connection_limit(&self) -> usize {
        self.connections.min(self.allocation.per_job())
    }
    pub(crate) fn rate(&self) -> u32 {
        let a = self.limiter.limit.load(Ordering::Relaxed);
        let b = self.job_limiter.limit.load(Ordering::Relaxed);
        if a == 0 || b == 0 { a.max(b) } else { a.min(b) }
    }
    pub(crate) async fn allow(&self, count: usize) -> usize {
        let rate = self.rate();
        let count = if rate == 0 {
            count
        } else {
            count.min((rate as usize * 1024 / 25).clamp(1, 65536))
        };
        let count = self.job_limiter.allow(count).await;
        self.limiter.allow(count).await
    }

    pub(crate) async fn bounded(&self, mut response: Response, max: usize) -> Result<Vec<u8>> {
        response.error_for_status_ref()?;
        ensure!(
            matches!(response.status().as_u16(), 200 | 206) && identity(&response),
            "Expected an unencoded same-origin response, got HTTP {}",
            response.status()
        );
        ensure!(
            response
                .content_length()
                .is_none_or(|len| len <= max as u64),
            "Resource exceeds {} MiB",
            max / 1048576
        );
        let mut bytes = Vec::new();
        while let Some(buf) = response.chunk().await? {
            ensure!(
                buf.len() <= max - bytes.len(),
                "Resource exceeds {} MiB",
                max / 1048576
            );
            let mut offset = 0;
            while offset < buf.len() {
                offset += self.allow(buf.len() - offset).await;
            }
            bytes.extend_from_slice(&buf);
        }
        Ok(bytes)
    }

    // Non-ranged formats checkpoint a contiguous prefix. Discard uncommitted
    // trailing bytes after a crash and restart if the remote identity changed.
    pub(crate) fn stream_file(&self, tag: Option<String>, total: Option<u64>) -> Result<File> {
        let mut j = self.job.lock().unwrap();
        let path = j.partial();
        let mut file = match path.symlink_metadata() {
            Ok(meta) => {
                ensure!(meta.is_file(), "Unexpected partial file type");
                let resume = tag.is_some()
                    && tag == j.validator
                    && total == j.total
                    && total.is_none_or(|len| j.done <= len)
                    && meta.len() >= j.done;
                if resume {
                    let mut file = OpenOptions::new().write(true).read(true).open(path)?;
                    file.set_len(j.done)?;
                    file.seek(SeekFrom::Start(j.done))?;
                    return Ok(file);
                }
                fs::remove_file(&path)?;
                File::create_new(path)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => File::create_new(path)?,
            Err(e) => return Err(e.into()),
        };
        file.rewind()?;
        j.parts.clear();
        j.units = 0;
        j.done = 0;
        j.total = total;
        j.validator = tag;
        j.speed = 0;
        j.summary.clear();
        Ok(file)
    }

    pub async fn run(mut self, stop: CancellationToken) -> Result<()> {
        let work = async {
            for attempt in 0..=3 {
                {
                    let mut j = self.job.lock().unwrap();
                    j.phase = "Connecting".into();
                    j.active = 0;
                    j.advertised_sha256 = None;
                }
                match self.attempt().await {
                    Ok(()) => return self.finish().await,
                    Err(err) => {
                        let retryable = transient(&err);
                        let overload = err.downcast_ref::<ServerBusy>();
                        if (!retryable && overload.is_none()) || attempt == 3 {
                            return Err(err);
                        }
                        let mut delay = Duration::from_secs(1 << attempt);
                        if let Some(busy) = overload {
                            if busy.delay > Duration::from_secs(3600) {
                                bail!(
                                    "Server requested a wait of {} seconds. Schedule this download for later.",
                                    busy.delay.as_secs()
                                );
                            }
                            delay = delay.max(busy.delay);
                            // Preserve completed ranges and reduce only this transfer's worker count.
                            self.connections = if attempt == 2 {
                                1
                            } else {
                                (self.connections / 2).max(1)
                            };
                        }
                        {
                            let mut j = self.job.lock().unwrap();
                            j.phase = format!("Retry {} of 3 · {}s", attempt + 1, delay.as_secs());
                            if overload.is_some() {
                                j.summary = format!(
                                    "Server busy · Retrying with up to {} connections",
                                    self.connections
                                );
                            }
                            j.active = 0;
                        }
                        sleep(delay).await;
                    }
                }
            }
            unreachable!()
        };
        tokio::select! {
            biased;
            _=stop.cancelled()=>Ok(()),
            result=work=>result,
        }
    }

    async fn attempt(&self) -> Result<()> {
        let (url, kind, mirrors, expected, refresh) = {
            let j = self.job.lock().unwrap();
            (
                j.url.clone(),
                j.kind,
                j.transfer.mirrors.clone(),
                j.expected.clone(),
                j.smart.refresh_url.clone(),
            )
        };
        match kind {
            Kind::Video | Kind::Youtube => return self.youtube(parse_url(&url)?).await,
            Kind::Hls => return self.hls(parse_url(&url)?).await,
            Kind::Page | Kind::Site => {
                return self.offline(parse_url(&url)?, kind == Kind::Site).await;
            }
            Kind::File if url.starts_with("ftp:") => return self.ftp(parse_url(&url)?).await,
            Kind::File if url.starts_with("ftps:") || url.starts_with("sftp:") => {
                return self.secure_file(parse_url(&url)?).await;
            }
            Kind::File => {}
        }
        let result = if mirrors.is_empty() {
            self.http_file(&url).await
        } else {
            self.mirrored(&url, mirrors, &expected).await
        };
        match result {
            Err(error) if !refresh.is_empty() && expired(&error) => {
                self.job.lock().unwrap().phase = "Refreshing link".into();
                self.http_file(&refresh).await
            }
            result => result,
        }
    }

    async fn http_file(&self, url: &str) -> Result<()> {
        let request = || {
            self.clients
                .direct
                .get(url)
                .header(ACCEPT_ENCODING, "identity")
        };
        let probe = request().header(RANGE, "bytes=0-0").send().await?;
        if probe.status() == StatusCode::OK {
            return self.single(probe).await;
        }
        if let Some((size, tag)) = ranged(&probe) {
            self.set_response_digest(probe.headers(), false)?;
            let identity = Sha256::new()
                .chain_update(probe.url().as_str())
                .chain_update([0])
                .chain_update(tag.as_bytes())
                .finalize();
            self.prepare(
                probe.headers(),
                Some(size),
                Some(&format!("http:{identity:x}")),
            )?;
            // Consume only the advertised one-byte probe before reusing its connection.
            if probe.content_length() == Some(1) {
                let _ = probe.bytes().await;
            }
            let sources = [Source::new(url.to_owned(), tag)];
            match self.parallel(&sources, size).await {
                Err(e) if e.is::<UnsupportedRange>() => {}
                result => return result,
            }
        } else if !matches!(probe.status().as_u16(), 206 | 400 | 403 | 405 | 416 | 501) {
            let resp = check_status(probe)?;
            bail!("Unexpected HTTP response {}", resp.status());
        }
        self.single(request().send().await?).await
    }

    async fn mirrored(&self, primary: &str, mirrors: Vec<String>, expected: &str) -> Result<()> {
        let mut urls = vec![primary.to_owned()];
        for mirror in mirrors {
            let url: String = parse_url(&mirror)?.into();
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
        let mut probes = stream::iter(urls.iter().cloned())
            .map(|url| async move {
                let started = Instant::now();
                let response = self
                    .clients
                    .direct
                    .get(&url)
                    .header(ACCEPT_ENCODING, "identity")
                    .header(RANGE, "bytes=0-0")
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await;
                (url, response, started.elapsed())
            })
            .buffer_unordered(self.connection_limit().min(4));
        let mut candidates = Vec::new();
        let mut singles = Vec::new();
        let mut error = None;
        while let Some((url, response, latency)) = probes.next().await {
            match response {
                Ok(response) if ranged(&response).is_some() => {
                    let (size, tag) = ranged(&response).unwrap();
                    let headers = response.headers().clone();
                    if response.content_length() == Some(1) {
                        let _ = response.bytes().await;
                    }
                    candidates.push((latency, size, Source::new(url, tag), headers));
                }
                Ok(response) if response.status() == StatusCode::OK && identity(&response) => {
                    singles.push((latency, url));
                }
                Ok(response) => {
                    if let Err(failure) = check_status(response) {
                        error = Some(failure);
                    }
                }
                Err(failure) => error = Some(failure.into()),
            }
        }
        candidates.sort_by_key(|candidate| candidate.0);
        if let Some(first) = candidates.first() {
            let size = candidates
                .iter()
                .find(|v| v.2.url == primary)
                .unwrap_or(first)
                .1;
            let headers = candidates
                .iter()
                .find(|v| v.2.url == primary)
                .unwrap_or(first)
                .3
                .clone();
            let sources: Vec<_> = candidates
                .into_iter()
                .filter_map(|(_, n, source, _)| (n == size).then_some(source))
                .collect();
            self.prepare(&headers, Some(size), Some(&format!("sha256:{expected}")))?;
            self.job.lock().unwrap().summary = format!(
                "Using {} compatible source{}",
                sources.len(),
                if sources.len() == 1 { "" } else { "s" }
            );
            match self.parallel(&sources, size).await {
                Err(e) if !singles.is_empty() && (transient(&e) || e.is::<ServerBusy>()) => {
                    error = Some(e);
                }
                Err(e) if e.is::<UnsupportedRange>() => {
                    singles.extend(sources.into_iter().map(|s| (Duration::ZERO, s.url)));
                    error = Some(e);
                }
                result => return result,
            }
        }
        singles.sort_by_key(|v| v.0);
        for (_, url) in singles {
            let result = self
                .clients
                .direct
                .get(url)
                .header(ACCEPT_ENCODING, "identity")
                .send()
                .await;
            match result {
                Ok(response) => match self.single(response).await {
                    Ok(()) => return Ok(()),
                    Err(failure) => error = Some(failure),
                },
                Err(failure) => error = Some(failure.into()),
            }
        }
        Err(error.unwrap_or_else(|| anyhow::anyhow!("No mirror returned a usable HTTP file.")))
    }

    fn prepare(&self, headers: &HeaderMap, total: Option<u64>, tag: Option<&str>) -> Result<()> {
        let mut j = self.job.lock().unwrap();
        if !j.custom_name
            && let Some(name) = filename(headers)
        {
            j.name = name;
        }
        j.phase = "Downloading".into();
        if let (Some(size), Some(t)) = (total, tag)
            && j.resumable(size, t)
        {
            return Ok(());
        }
        let path = j.partial();
        if let Ok(meta) = path.symlink_metadata() {
            ensure!(meta.is_file(), "Unexpected partial file type");
            fs::remove_file(&path)?;
        }
        if let Some(bytes) = total {
            crate::performance::check_space(&j.folder, bytes)?;
        }
        j.parts.clear();
        j.total = total;
        j.validator = tag.map(str::to_owned);
        j.done = 0;
        j.speed = 0;
        let file = File::create_new(&path)
            .context("Could not create a partial file in the download folder")?;
        if let Some(n) = total
            && tag.is_some()
        {
            crate::performance::reserve(&file, n)?;
            j.parts.push(Segment {
                start: 0,
                next: 0,
                end: n,
            });
        }
        Ok(())
    }

    async fn single(&self, response: Response) -> Result<()> {
        let mut r = check_status(response)?;
        ensure!(
            r.status() == StatusCode::OK && identity(&r),
            "Expected the complete unencoded file, got HTTP {}",
            r.status()
        );
        let total = r.content_length();
        self.set_response_digest(r.headers(), true)?;
        self.prepare(r.headers(), total, None)?;
        let path = {
            let mut j = self.job.lock().unwrap();
            j.active = 1;
            j.partial()
        };
        let mut f = OpenOptions::new().write(true).open(path)?;
        let mut pos = 0;
        while let Some(buf) = r.chunk().await? {
            let mut data = &buf[..];
            while !data.is_empty() {
                let n = self.allow(data.len()).await;
                pos += n as u64;
                ensure!(
                    total.is_none_or(|len| pos <= len),
                    "File is larger than advertised"
                );
                f.write_all(&data[..n])?;
                self.job.lock().unwrap().done = pos;
                data = &data[n..];
            }
        }
        if total.is_some_and(|n| pos != n) {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        self.job.lock().unwrap().total = Some(pos);
        Ok(())
    }

    fn set_response_digest(&self, headers: &HeaderMap, full: bool) -> Result<()> {
        let mut job = self.job.lock().unwrap();
        if job.expected.is_empty() {
            job.advertised_sha256 = crate::security::response_digest(headers, full)?;
        }
        Ok(())
    }

    async fn parallel(&self, sources: &[Source], size: u64) -> Result<()> {
        let mut busy = HashSet::new();
        let mut next_source = 0;
        let mut workers = FuturesUnordered::new();
        let mut stops = std::collections::BTreeMap::new();
        let mut last = self.job.lock().unwrap().done;
        let limit = || self.rate();
        let mut adaptive = Adaptive::new(self.connections, size.saturating_sub(last), limit());
        adaptive.target = if self.adaptive {
            adaptive.target.min(self.connection_limit())
        } else {
            self.connection_limit()
        };
        let mut tick = tokio::time::interval(Duration::from_millis(650));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;
        let mut sampled = std::time::Instant::now();
        loop {
            {
                let mut job = self.job.lock().unwrap();
                while busy.len() < adaptive.target {
                    let Some(i) = claim(&mut job.parts, &busy) else {
                        break;
                    };
                    let stop = CancellationToken::new();
                    stops.insert(i, stop.clone());
                    busy.insert(i);
                    let first = next_source;
                    next_source = (next_source + 1) % sources.len();
                    workers.push(async move {
                        tokio::select! {
                            biased;
                            _=stop.cancelled()=>Ok(i),
                            result=self.download_segment(sources,first,size,i)=>result
                        }
                    });
                }
                job.active = busy.len();
            }
            tokio::select! {
                next=workers.next()=>match next{
                    Some(result)=>{let i=result?;busy.remove(&i);stops.remove(&i);}
                    None=>return Ok(())
                },
                _=tick.tick()=>{
                    let done=self.job.lock().unwrap().done;
                    let speed=(done.saturating_sub(last) as f64 / sampled.elapsed().as_secs_f64()) as u64;
                    sampled=std::time::Instant::now();
                    last=done;
                    adaptive.ceiling=self.connection_limit();
                    if self.adaptive{
                        adaptive.sample(speed,limit(),busy.len(),size.saturating_sub(done));
                    }else{adaptive.target=adaptive.ceiling;}
                    // A retired worker leaves an exact checkpoint for the next claim.
                    for token in stops.values().skip(adaptive.target){ token.cancel(); }
                }
            }
        }
    }

    async fn download_segment(
        &self,
        sources: &[Source],
        first: usize,
        size: u64,
        index: usize,
    ) -> Result<usize> {
        if let [source] = sources {
            return self.segment(&source.url, size, &source.tag, index).await;
        }
        let mut error = None;
        for i in 0..sources.len() {
            let source = &sources[(first + i) % sources.len()];
            if !source.wait().is_zero() {
                continue;
            }
            match self.segment(&source.url, size, &source.tag, index).await {
                Ok(index) => return Ok(index),
                Err(e) if e.is::<UnsupportedRange>() || e.is::<ServerBusy>() || transient(&e) => {
                    source.cooldown(&e);
                    error = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(e) = error {
            return Err(e);
        }
        let delay = sources.iter().map(Source::wait).min().unwrap_or_default();
        Err(ServerBusy {
            status: StatusCode::SERVICE_UNAVAILABLE,
            delay,
        }
        .into())
    }
    async fn segment(&self, url: &str, size: u64, tag: &str, i: usize) -> Result<usize> {
        let (mut pos, end, path) = {
            let j = self.job.lock().unwrap();
            (j.parts[i].next, j.parts[i].end, j.partial())
        };
        let mut r = self
            .clients
            .direct
            .get(url)
            .header(ACCEPT_ENCODING, "identity")
            .header(RANGE, format!("bytes={pos}-{}", end - 1))
            .header(IF_RANGE, tag)
            .send()
            .await?;
        if matches!(r.status().as_u16(), 400 | 403 | 412 | 416) {
            return Err(UnsupportedRange.into());
        }
        r = check_status(r)?;
        if r.status() != StatusCode::PARTIAL_CONTENT
            || !identity(&r)
            || byte_range(r.headers()) != Some((pos, end, size))
            || validator(r.headers()).is_some_and(|v| v != tag)
        {
            return Err(UnsupportedRange.into());
        }
        let mut file = OpenOptions::new().write(true).open(path)?;
        file.seek(SeekFrom::Start(pos))?;
        while let Some(buf) = r.chunk().await? {
            let mut data = &buf[..];
            while !data.is_empty() {
                let allowed = self.allow(data.len()).await;
                let mut j = self.job.lock().unwrap();
                let left = j.parts[i].end - pos;
                let n = left.min(allowed as u64) as usize;
                file.write_all(&data[..n])?;
                pos += n as u64;
                j.parts[i].next = pos;
                j.done += n as u64;
                if pos == j.parts[i].end {
                    return Ok(i);
                }
                data = &data[n..];
            }
        }
        Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into())
    }

    async fn finish(&self) -> Result<()> {
        let (path, expected, size) = {
            let mut j = self.job.lock().unwrap();
            j.active = 0;
            j.phase = "Verifying".into();
            ensure!(Some(j.done) == j.total, "Incomplete transfer");
            let expected = if j.expected.is_empty() {
                j.advertised_sha256.clone().unwrap_or_default()
            } else {
                j.expected.clone()
            };
            (j.partial(), expected, j.done)
        };
        {
            let mut f = OpenOptions::new().read(true).write(true).open(&path)?;
            f.sync_all()?;
            ensure!(f.metadata()?.len() == size, "File length mismatch");
            if !expected.is_empty() {
                let mut buf = vec![
                    0;
                    if self.low_memory {
                        64 * 1024
                    } else {
                        1024 * 1024
                    }
                ];
                let mut hash = Sha256::new();
                loop {
                    let n = f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    hash.update(&buf[..n]);
                    tokio::task::yield_now().await;
                }
                if format!("{:x}", hash.finalize()) != expected {
                    self.job.lock().unwrap().validator = None;
                    bail!("SHA-256 mismatch. File was not published. Check the link and checksum.");
                }
            }
        }
        if self.defender_scan {
            self.job.lock().unwrap().phase = "Scanning with Microsoft Defender".into();
            crate::security::scan(&path, size).await?;
        }
        mark_internet(&path);
        let extraction = {
            let mut j = self.job.lock().unwrap();
            publish(&mut j, &path)?;
            j.verified_sha256 = (!expected.is_empty()).then_some(expected);
            if j.kind == Kind::File && j.summary.starts_with("Server busy") {
                j.summary = format!(
                    "Server limit detected · Finished with up to {} connections",
                    self.connections
                );
            }
            j.status = Status::Complete;
            j.finished = now();
            j.parts.clear();
            j.validator = None;
            (j.smart.extract_zip && j.name.to_ascii_lowercase().ends_with(".zip"))
                .then(|| j.folder.join(&j.name))
        };
        if let Some(archive) = extraction {
            self.job.lock().unwrap().phase = "Extracting ZIP".into();
            let result = crate::smart::extract_zip(&archive).await;
            let mut j = self.job.lock().unwrap();
            match result {
                Ok(name) => j.extracted = Some(name),
                Err(e) => j.summary = format!("ZIP saved. Extraction skipped: {e}"),
            }
            j.phase.clear();
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) fn mark_internet(path: &Path) {
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    // Some removable media do not support alternate data streams.
    let _ = fs::write(zone, b"[ZoneTransfer]\r\nZoneId=3\r\n");
}
#[cfg(not(windows))]
fn mark_internet(_: &Path) {}

fn publish(job: &mut Job, path: &Path) -> Result<()> {
    let original = job.name.clone();
    let name = Path::new(&original);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let suffix = name
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let mut tmp = tempfile::TempPath::try_from_path(path)?;
    tmp.disable_cleanup(true);
    for index in 0..10000 {
        let candidate = if index == 0 {
            original.clone()
        } else {
            format!("{stem} ({index}){suffix}")
        };
        match tmp.persist_noclobber(job.folder.join(&candidate)) {
            Ok(()) => {
                job.name = candidate;
                return Ok(());
            }
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => tmp = e.path,
            Err(e) => return Err(e.error).context("Could not save the completed file"),
        }
    }
    bail!("Choose a different filename")
}

#[cfg(test)]
mod tests {
    #[test]
    fn feedback_reverts_flat_speed_and_honors_limit() {
        let size = 100 * 1024 * 1024;
        let mut a = super::Adaptive::new(16, size, 0);
        assert_eq!(a.target, 4);
        a.sample(1000, 0, 4, size);
        assert_eq!(a.target, 8);
        a.sample(1800, 0, 8, size);
        assert_eq!(a.target, 16);
        a.sample(1810, 0, 16, size);
        assert_eq!(a.target, 8);
        a.sample(1000, 128, 8, size);
        assert_eq!(a.target, 1);
    }
    #[test]
    fn recovery_is_selective_and_bounded() {
        let reset = std::io::Error::from(std::io::ErrorKind::ConnectionReset).into();
        assert_eq!(super::recovery_delay(&reset, 0), Some(15));
        assert_eq!(super::recovery_delay(&reset, 7), Some(300));
        assert_eq!(super::recovery_delay(&reset, 8), None);
        assert_eq!(
            super::recovery_delay(&anyhow::anyhow!("SHA-256 mismatch"), 0),
            None
        );
    }
    use super::*;
    #[test]
    fn rejects_impossible_and_overflowing_ranges() {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_RANGE, "bytes 10-19/20".parse().unwrap());
        assert_eq!(byte_range(&h), Some((10, 20, 20)));
        h.insert(
            CONTENT_RANGE,
            "bytes 0-18446744073709551615/20".parse().unwrap(),
        );
        assert_eq!(byte_range(&h), None);
    }
    #[test]
    fn prefers_utf8_disposition_and_discards_directories() {
        let mut h = HeaderMap::new();
        h.insert(
            CONTENT_DISPOSITION,
            "attachment; filename=test; filename*=utf-8''..%2F%C3%A9.zip"
                .parse()
                .unwrap(),
        );
        assert_eq!(filename(&h).unwrap(), "é.zip");
    }
    #[test]
    fn splits_only_unwritten_tail() {
        let mut p = vec![Segment {
            start: 0,
            next: 100,
            end: 2 * MIN_SPLIT + 100,
        }];
        assert_eq!(claim(&mut p, &HashSet::from([0])), Some(1));
        assert_eq!(p[0].end, MIN_SPLIT + 100);
        assert_eq!(p[1].start, p[0].end);
        assert_eq!(p[1].next, p[1].start);
        assert_eq!(claim(&mut p, &HashSet::new()), Some(1));
        assert_eq!(p.len(), 2);
    }
}
