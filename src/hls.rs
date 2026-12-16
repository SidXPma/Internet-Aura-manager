use crate::{
    model::safe_name,
    transfer::{Transfer, byte_range},
};
use anyhow::{Context, Result, ensure};
use futures_util::{StreamExt, stream};
use m3u8_rs::{ByteRange, KeyMethod, MediaPlaylist, Playlist};
use reqwest::{
    Client, Url,
    header::{ACCEPT_ENCODING, RANGE},
};
use sha2::{Digest, Sha256};
use std::io::Write;

#[derive(Debug, PartialEq, Eq)]
struct Piece {
    url: Url,
    range: Option<(u64, u64)>, // exclusive end
}

fn child(base: &Url, path: &str) -> Result<Url> {
    let url = base.join(path.trim())?;
    ensure!(
        url.origin() == base.origin() && url.username().is_empty() && url.password().is_none(),
        "This playlist references another origin. Add a same-origin media playlist directly."
    );
    Ok(url)
}

fn piece(
    base: &Url,
    path: &str,
    range: Option<&ByteRange>,
    previous: Option<&Piece>,
) -> Result<Piece> {
    let url = child(base, path)?;
    let range = if let Some(r) = range {
        let start = r
            .offset
            .or_else(|| previous.filter(|p| p.url == url)?.range.map(|x| x.1))
            .context("Missing HLS byte offset")?;
        ensure!(r.length > 0, "Empty HLS byte range");
        Some((
            start,
            start
                .checked_add(r.length)
                .context("Invalid HLS byte range")?,
        ))
    } else {
        None
    };
    Ok(Piece { url, range })
}

fn plan(base: &Url, list: &MediaPlaylist) -> Result<(Vec<Piece>, &'static str)> {
    ensure!(
        list.end_list,
        "Live or unfinished HLS playlists are unsupported. Choose a finished recording."
    );
    ensure!(
        !list.i_frames_only && (1..=50000).contains(&list.segments.len()),
        "Expected a finite media playlist with 1–50,000 segments"
    );
    let mut pieces = Vec::new();
    let mut mp4 = false;
    for (i, s) in list.segments.iter().enumerate() {
        ensure!(
            s.key
                .as_ref()
                .is_none_or(|key| matches!(key.method, KeyMethod::None)),
            "Encrypted HLS is unsupported"
        );
        ensure!(
            !s.discontinuity || i == 0,
            "This playlist requires remuxing across discontinuities"
        );
        if let Some(map) = &s.map {
            let init = piece(base, &map.uri, map.byte_range.as_ref(), None)?;
            if i == 0 {
                pieces.push(init);
                mp4 = true;
            } else {
                ensure!(
                    mp4 && pieces.first() == Some(&init),
                    "Multiple HLS initialization maps require remuxing"
                );
            }
        }
        let part = piece(base, &s.uri, s.byte_range.as_ref(), pieces.last())?;
        pieces.push(part);
    }
    let suffix = if mp4 {
        "mp4"
    } else {
        let path = pieces[0].url.path().to_ascii_lowercase();
        if path.ends_with(".aac") {
            "aac"
        } else if path.ends_with(".mp3") {
            "mp3"
        } else {
            "ts"
        }
    };
    Ok((pieces, suffix))
}

fn validate_piece(bytes: &[u8], extension: &str, init: bool) -> Result<()> {
    ensure!(!bytes.is_empty(), "Empty HLS media segment");
    let media = match extension {
        "mp4" => {
            let tag = bytes.get(4..8).context("Truncated MP4 fragment")?;
            if init {
                tag == b"ftyp" || tag == b"moov"
            } else {
                matches!(
                    tag,
                    b"styp" | b"moof" | b"sidx" | b"emsg" | b"prft" | b"free"
                )
            }
        }
        "aac" | "mp3" => {
            bytes.starts_with(b"ID3")
                || (bytes.len() > 1 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0)
        }
        _ => bytes.len() % 188 == 0 && bytes.chunks_exact(188).all(|packet| packet[0] == 0x47),
    };
    ensure!(
        media,
        "Unexpected media format. This recording needs a different container or a remuxer."
    );
    Ok(())
}

impl Transfer {
    async fn media_bytes(&self, client: &Client, part: Piece) -> Result<Vec<u8>> {
        let mut get = client
            .get(part.url.clone())
            .header(ACCEPT_ENCODING, "identity");
        if let Some((start, end)) = part.range {
            get = get.header(RANGE, format!("bytes={start}-{}", end - 1));
        }
        let response = crate::transfer::check_status(get.send().await?)?;
        if let Some((start, end)) = part.range {
            ensure!(
                response.status() == 206
                    && byte_range(response.headers())
                        .is_some_and(|(a, b, t)| a == start && b == end && b <= t),
                "HLS server returned an inconsistent byte range"
            );
        } else {
            ensure!(response.status() == 200, "Expected a complete HLS segment");
        }
        let data = self.bounded(response, 32 * 1024 * 1024).await?;
        ensure!(
            part.range
                .is_none_or(|(start, end)| data.len() as u64 == end - start),
            "Truncated HLS byte range"
        );
        Ok(data)
    }

    pub async fn hls(&self, mut url: Url) -> Result<()> {
        let client = self.scoped_client(&url)?;
        let mut level = 0;
        let mut quality = String::new();
        let (parts, ext, signature) = loop {
            ensure!(level < 4, "Too many nested HLS playlists");
            level += 1;
            self.job.lock().unwrap().phase = "Reading playlist".into();
            let r = client
                .get(url)
                .header(ACCEPT_ENCODING, "identity")
                .send()
                .await?;
            let r = crate::transfer::check_status(r)?;
            ensure!(r.status() == 200, "Expected a same-origin HLS playlist");
            url = r.url().clone();
            let bytes = self.bounded(r, 4 * 1024 * 1024).await?;
            let text = std::str::from_utf8(&bytes)?;
            ensure!(text.starts_with("#EXTM3U"), "Expected an HLS playlist");
            for line in text.lines().map(str::trim) {
                ensure!(
                    !line.starts_with("#EXT-X-SESSION-KEY:")
                        && (!line.starts_with("#EXT-X-KEY:") || line == "#EXT-X-KEY:METHOD=NONE"),
                    "Encrypted HLS is unsupported"
                );
                ensure!(
                    line != "#EXT-X-GAP",
                    "This recording has missing media segments"
                );
            }
            match m3u8_rs::parse_playlist_res(&bytes)
                .map_err(|_| anyhow::anyhow!("Invalid HLS playlist"))?
            {
                Playlist::MasterPlaylist(master) => {
                    let best=master.variants.iter().filter(|v| !v.is_i_frame && v.audio.is_none() && v.video.is_none() && !v.uri.is_empty())
                        .max_by_key(|v|v.bandwidth).context("No combined rendition. Separate audio and video tracks need a remuxer.")?;
                    if let Some(res) = &best.resolution {
                        quality = format!(" · {}p", res.height);
                    }
                    url = child(&url, &best.uri)?;
                }
                Playlist::MediaPlaylist(list) => {
                    let (pieces, ext) = plan(&url, &list)?;
                    ensure!(
                        text.lines().filter(|s| s.starts_with("#EXTINF:")).count()
                            == list.segments.len(),
                        "Incomplete HLS playlist"
                    );
                    let hash = Sha256::new()
                        .chain_update(url.as_str())
                        .chain_update([0])
                        .chain_update(&bytes)
                        .finalize();
                    break (pieces, ext, format!("hls:{hash:x}"));
                }
            }
        };
        let mut file = self.stream_file(Some(signature), None)?;
        let count = parts.len();
        let saved = {
            let mut j = self.job.lock().unwrap();
            if !j.custom_name {
                let stem = j.name.rsplit_once('.').map(|v| v.0).unwrap_or(&j.name);
                j.name = safe_name(&format!(
                    "{}.{ext}",
                    stem.chars().take(104).collect::<String>()
                ));
            }
            ensure!(j.units <= count, "Invalid HLS checkpoint");
            j.summary = format!(
                "HLS · {} segments{quality}",
                count - usize::from(ext == "mp4")
            );
            j.units
        };
        // Buffered futures fetch in parallel but yield bytes in playlist order.
        // A pause discards only uncommitted fragments. Bound in-flight memory.
        let lanes = if self.low_memory {
            1
        } else {
            self.connection_limit().min(4)
        };
        let mut stream = stream::iter(
            parts
                .into_iter()
                .skip(saved)
                .map(|p| self.media_bytes(&client, p)),
        )
        .buffered(lanes);
        for i in saved..count {
            {
                let mut j = self.job.lock().unwrap();
                j.active = lanes.min(count - i);
                j.phase = format!("Part {} of {count}", i + 1);
            }
            let bytes = stream.next().await.context("Missing HLS segment")??;
            validate_piece(&bytes, ext, i == 0)?;
            file.write_all(&bytes)?;
            let mut j = self.job.lock().unwrap();
            j.done += bytes.len() as u64;
            j.units = i + 1;
        }
        let mut j = self.job.lock().unwrap();
        j.total = Some(j.done);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base() -> Url {
        Url::parse("https://example.org/files/list.m3u8").unwrap()
    }
    #[test]
    fn ranges_follow_previous_segment_of_same_resource() {
        let r = ByteRange {
            length: 20,
            offset: Some(15),
        };
        let p = piece(&base(), "v.ts", Some(&r), None).unwrap();
        let next = ByteRange {
            length: 5,
            offset: None,
        };
        assert_eq!(
            piece(&base(), "v.ts", Some(&next), Some(&p)).unwrap().range,
            Some((35, 40))
        );
        assert!(piece(&base(), "z.ts", Some(&next), Some(&p)).is_err());
        assert!(child(&base(), "https://other.test/file").is_err());
    }
    #[test]
    fn rejects_non_media() {
        assert!(validate_piece(b"<html>no access</html>", "ts", false).is_err());
        assert!(validate_piece(&[], "mp4", true).is_err());
    }
}
