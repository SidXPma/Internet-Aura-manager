use crate::transfer::Transfer;
use anyhow::{Context, Result, bail, ensure};
use percent_encoding::percent_decode_str;
use reqwest::Url;
use std::{
    io::{self, Write},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};

const WAIT: Duration = Duration::from_secs(30);
struct Control(BufReader<TcpStream>);

impl Control {
    async fn line(&mut self) -> Result<String> {
        let mut bytes = Vec::new();
        let n = (&mut self.0)
            .take(8192)
            .read_until(b'\n', &mut bytes)
            .await?;
        ensure!(n > 0 && bytes.ends_with(b"\n"), "Incomplete FTP reply");
        Ok(String::from_utf8_lossy(&bytes).trim_end().to_string())
    }
    async fn reply(&mut self) -> Result<(u16, String)> {
        let line = self.line().await?;
        let number = line.get(..3).context("Missing FTP reply code")?;
        let code = number.parse()?;
        if line.as_bytes().get(3) == Some(&b'-') {
            let end = format!("{number} ");
            for _ in 0..100 {
                let more = self.line().await?;
                if let Some(detail) = more.strip_prefix(&end) {
                    return Ok((code, detail.to_string()));
                }
            }
            bail!("FTP greeting is too long")
        }
        Ok((code, line.get(4..).unwrap_or_default().to_owned()))
    }
    async fn command(&mut self, command: &str) -> Result<(u16, String)> {
        ensure!(!command.chars().any(char::is_control), "Invalid FTP path");
        timeout(WAIT, async {
            if !command.is_empty() {
                self.0
                    .get_mut()
                    .write_all(format!("{command}\r\n").as_bytes())
                    .await?;
            }
            self.reply().await
        })
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    }

    async fn passive(&mut self) -> Result<TcpStream> {
        let mut peer = self.0.get_ref().peer_addr()?;
        let (code, detail) = self.command("EPSV").await?;
        let port = if code == 229 {
            passive_port(&detail, true)?
        } else {
            ensure!(peer.is_ipv4(), "This IPv6 FTP server requires EPSV");
            let (code, detail) = self.command("PASV").await?;
            ensure!(code == 227, "Passive FTP unavailable ({code})");
            passive_port(&detail, false)?
        };
        // Always use the control peer, even when PASV advertises a separate address.
        ensure!(port >= 1024, "Unexpected FTP data port");
        peer.set_port(port);
        Ok(timeout(WAIT, TcpStream::connect(peer))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??)
    }
}

fn passive_port(line: &str, extended: bool) -> Result<u16> {
    let text = line
        .split_once('(')
        .and_then(|(_, v)| v.split_once(')'))
        .context("Missing passive FTP endpoint")?
        .0;
    if extended {
        let sep = text.chars().next().context("Missing EPSV delimiter")?;
        let fields = text.split(sep).collect::<Vec<_>>();
        ensure!(
            fields.len() == 5 && fields[..3] == ["", "", ""] && fields[4].is_empty(),
            "Malformed EPSV reply"
        );
        Ok(fields[3].parse()?)
    } else {
        let fields = text
            .split(',')
            .map(|s| s.trim().parse::<u8>())
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(fields.len() == 6, "Malformed PASV reply");
        Ok(u16::from_be_bytes([fields[4], fields[5]]))
    }
}

impl Transfer {
    pub async fn ftp(&self, url: Url) -> Result<()> {
        let host = url
            .host_str()
            .context("Missing FTP host")?
            .trim_matches(['[', ']']);
        let path = percent_decode_str(url.path()).decode_utf8()?;
        ensure!(
            !path.ends_with('/') && !path.chars().any(char::is_control) && url.query().is_none(),
            "Enter an anonymous FTP file URL without a query"
        );
        let socket = timeout(WAIT, TcpStream::connect((host, url.port().unwrap_or(21))))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        let mut control = Control(BufReader::new(socket));
        ensure!(
            control.command("").await?.0 == 220,
            "FTP server is unavailable"
        );
        match control.command("USER anonymous").await?.0 {
            230 => {}
            331 => ensure!(
                control.command("PASS anonymous@example.invalid").await?.0 == 230,
                "The server does not allow anonymous FTP"
            ),
            _ => bail!("The server does not allow anonymous FTP"),
        }
        ensure!(
            control.command("TYPE I").await?.0 == 200,
            "FTP binary transfer unavailable"
        );
        let (code, size) = control.command(&format!("SIZE {path}")).await?;
        let total = if code == 213 {
            Some(size.trim().parse::<u64>()?)
        } else {
            None
        };
        let (code, modified) = control.command(&format!("MDTM {path}")).await?;
        let tag = (code == 213
            && total.is_some()
            && modified.len() >= 14
            && modified.bytes().take(14).all(|c| c.is_ascii_digit()))
        .then(|| format!("ftp:{modified}"));
        let mut file = self.stream_file(tag, total)?;
        let mut pos = self.job.lock().unwrap().done;
        let mut data = control.passive().await?;
        if pos > 0 && control.command(&format!("REST {pos}")).await?.0 != 350 {
            drop(file);
            file = self.stream_file(None, total)?;
            pos = 0;
        }
        let (code, _) = control.command(&format!("RETR {path}")).await?;
        ensure!(
            matches!(code, 125 | 150),
            "FTP could not open the selected file ({code})"
        );
        {
            let mut j = self.job.lock().unwrap();
            j.phase = "Downloading".into();
            j.active = 1;
        }
        let mut buf = vec![0; 65536];
        loop {
            let n = timeout(WAIT, data.read(&mut buf))
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
            if n == 0 {
                break;
            }
            if total.is_some_and(|length| pos + n as u64 > length) {
                self.job.lock().unwrap().validator = None;
                bail!("FTP server returned more than the requested size. Retry to restart.");
            }
            let mut begin = 0;
            while begin < n {
                let count = self.limiter.allow(n - begin).await;
                file.write_all(&buf[begin..begin + count])?;
                pos += count as u64;
                begin += count;
                self.job.lock().unwrap().done = pos;
            }
        }
        drop(data);
        let (code, _) = control.command("").await?;
        if total.is_some_and(|n| pos != n) || code == 426 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        ensure!(
            matches!(code, 226 | 250),
            "FTP transfer incomplete ({code})"
        );
        self.job.lock().unwrap().total = Some(pos);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passive_endpoints() {
        assert_eq!(passive_port("Extended (|||45566|)", true).unwrap(), 45566);
        assert_eq!(passive_port("(192,0,2,4,100,1)", false).unwrap(), 25601);
        assert!(passive_port("(192,0,2,4,500,1)", false).is_err());
    }
}
