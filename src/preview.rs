use anyhow::{Context, Result, ensure};
use std::{io, path::Path, sync::Arc, time::Duration};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinHandle,
};
use uuid::Uuid;

pub struct Session(JoinHandle<()>);
impl Drop for Session {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl Session {
    pub fn open(path: &Path) -> Result<(Self, String)> {
        let mime = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("mp4") => "video/mp4",
            Some("webm") => "video/webm",
            Some("mkv") => "video/x-matroska",
            Some("mp3") => "audio/mpeg",
            Some("flac") => "audio/flac",
            Some("wav") => "audio/wav",
            Some("aac") => "audio/aac",
            Some("m4a") => "audio/mp4",
            _ => anyhow::bail!("Preview requires a completed audio or video file outside a ZIP."),
        };
        // Open only the queue entry picked by the user. HTTP requests cannot select files.
        ensure!(
            path.symlink_metadata()?.is_file(),
            "Preview requires a regular file."
        );
        let file = std::fs::File::open(path).context("The media file could not be opened")?;
        let size = file.metadata()?.len();
        ensure!(size > 0, "The media file is empty.");
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let listener = TcpListener::from_std(listener)?;
        let route = format!("/{}", Uuid::new_v4());
        let host = listener.local_addr()?.to_string();
        let url = format!("http://{host}{route}");
        let file = Arc::new(tokio::sync::Mutex::new(File::from_std(file)));
        let task = tokio::spawn(async move {
            let permits = Arc::new(Semaphore::new(4));
            let mut requests = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _=requests.join_next(),if !requests.is_empty()=>{}
                    incoming=listener.accept()=>{
                        let Ok((socket,_))=incoming else {break};
                        let Ok(permit)=permits.clone().try_acquire_owned() else {continue};
                        let file=file.clone();
                        let (route,host)=(route.clone(),host.clone());
                        requests.spawn(async move{
                            let _permit=permit;
                            let _=serve(socket,file,&route,&host,mime,size).await;
                        });
                    }
                }
            }
        });
        Ok((Self(task), url))
    }
}

fn range(header: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = header.strip_prefix("bytes=")?.split_once('-')?;
    if start.is_empty() {
        let suffix = end.parse::<u64>().ok()?.min(size);
        return (suffix > 0).then_some((size - suffix, size - 1));
    }
    let start = start.parse::<u64>().ok()?;
    let end = if end.is_empty() {
        size - 1
    } else {
        end.parse::<u64>().ok()?.min(size - 1)
    };
    (start <= end).then_some((start, end))
}

async fn serve(
    mut socket: TcpStream,
    file: Arc<tokio::sync::Mutex<File>>,
    route: &str,
    host: &str,
    mime: &str,
    size: u64,
) -> io::Result<()> {
    let headers = tokio::time::timeout(Duration::from_secs(5), async {
        let mut data = Vec::new();
        let mut chunk = [0u8; 2048];
        while data.len() < 8192 {
            let n = socket.read(&mut chunk).await?;
            if n == 0 {
                return Ok::<_, io::Error>(None);
            }
            data.extend_from_slice(&chunk[..n]);
            if data.windows(4).any(|b| b == b"\r\n\r\n") {
                return Ok(Some(data));
            }
        }
        Ok(None)
    })
    .await??;
    let Some(headers) = headers else {
        return Ok(());
    };
    let Ok(headers) = std::str::from_utf8(&headers) else {
        return Ok(());
    };
    let Some((head, _)) = headers.split_once("\r\n\r\n") else {
        return Ok(());
    };
    let mut lines = head.lines();
    let mut request = lines.next().unwrap_or_default().split_ascii_whitespace();
    let (Some(method), Some(path), Some("HTTP/1.0" | "HTTP/1.1")) =
        (request.next(), request.next(), request.next())
    else {
        return Ok(());
    };
    let mut authorized = false;
    let mut requested = None;
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        if name.eq_ignore_ascii_case("host") {
            authorized = value.trim() == host;
        }
        if name.eq_ignore_ascii_case("range") {
            requested = Some(value.trim());
        }
    }
    if !authorized || path != route || !matches!(method, "GET" | "HEAD") {
        return socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
            .await;
    }
    let (start, end, status, content_range) = if let Some(value) = requested {
        let Some((start, end)) = range(value, size) else {
            return socket.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").as_bytes()).await;
        };
        (
            start,
            end,
            "206 Partial Content",
            format!("Content-Range: bytes {start}-{end}/{size}\r\n"),
        )
    } else {
        (0, size - 1, "200 OK", String::new())
    };
    let len = end - start + 1;
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {len}\r\n{content_range}Accept-Ranges: bytes\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n"
    );
    socket.write_all(response.as_bytes()).await?;
    if method == "GET" {
        let mut bytes = vec![0; 128 * 1024];
        let mut position = start;
        while position <= end {
            let amount = (bytes.len() as u64).min(end - position + 1) as usize;
            let read = {
                let mut file = file.lock().await;
                file.seek(SeekFrom::Start(position)).await?;
                file.read(&mut bytes[..amount]).await?
            };
            if read == 0 {
                break;
            }
            socket.write_all(&bytes[..read]).await?;
            position += read as u64;
        }
    }
    Ok(())
}
