use crate::{browser, transfer::Transfer};
use anyhow::{Context, Result, ensure};
use percent_encoding::percent_decode_str;
use reqwest::Url;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};

fn system_tool(name: &str) -> Result<PathBuf> {
    let path = PathBuf::from(env::var_os("SystemRoot").context("Windows directory unavailable.")?)
        .join("System32")
        .join(name);
    ensure!(
        path.is_file(),
        "The Windows {name} component is unavailable."
    );
    Ok(path)
}

fn sftp_path(path: &str) -> Result<String> {
    ensure!(
        !path
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\\' | '*' | '?' | '[')),
        "SFTP file paths must be literal paths without wildcards or control characters."
    );
    Ok(format!("\"{path}\""))
}

fn sftp(url: &Url, output: &Path, rate: u32) -> Result<(Command, String)> {
    let account = url.username();
    ensure!(
        !account.starts_with('-')
            && account
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')),
        "Use a plain SSH account name."
    );
    let remote = percent_decode_str(url.path()).decode_utf8()?;
    ensure!(
        remote.starts_with('/') && !remote.ends_with('/'),
        "Choose one SFTP file."
    );
    let root = browser::root()?;
    let known_hosts = root.join("known_hosts");
    ensure!(
        known_hosts.is_file(),
        "Add the verified SSH server key to Aura's known_hosts file first."
    );
    let known_hosts = sftp_path(&known_hosts.to_string_lossy().replace('\\', "/"))?;
    let host = url.host_str().context("SFTP server missing.")?;
    let target = if account.is_empty() {
        host.to_owned()
    } else {
        format!("{account}@{host}")
    };
    let mut command = Command::new(system_tool("OpenSSH/sftp.exe")?);
    command
        .args([
            "-b",
            "-",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ConnectTimeout=20",
            "-o",
            "ServerAliveInterval=20",
            "-o",
            "ServerAliveCountMax=3",
            "-o",
            "GlobalKnownHostsFile=NUL",
        ])
        .arg("-o")
        .arg(format!("UserKnownHostsFile={known_hosts}"))
        .arg("-P")
        .arg(url.port().unwrap_or(22).to_string());
    if rate > 0 {
        command.arg("-l").arg((u64::from(rate) * 8).to_string());
    }
    let identity = root.join("ssh_identity");
    if identity.is_file() {
        command.arg("-i").arg(identity);
    }
    command.arg("--").arg(target);
    let local = sftp_path(&output.to_string_lossy().replace('\\', "/"))?;
    let batch = format!("get {} {local}\n", sftp_path(&remote)?);
    Ok((command, batch))
}

impl Transfer {
    pub async fn secure_file(&self, url: Url) -> Result<()> {
        let partial = {
            let mut job = self.job.lock().unwrap();
            job.phase = "Downloading securely".into();
            job.parts.clear();
            job.done = 0;
            job.total = None;
            job.validator = None;
            job.active = 1;
            job.partial()
        };
        let staging = tempfile::tempdir_in(partial.parent().context("Choose a download folder.")?)?;
        let output = staging.path().join("download");
        let rate = self.rate();
        let (mut command, input) = if url.scheme() == "sftp" {
            sftp(&url, &output, rate)?
        } else {
            ensure!(!url.path().ends_with('/'), "Choose one FTPS file.");
            let mut command = Command::new(system_tool("curl.exe")?);
            command
                .args([
                    "--disable",
                    "--silent",
                    "--show-error",
                    "--globoff",
                    "--proto",
                    "=ftps",
                    "--connect-timeout",
                    "20",
                    "--speed-limit",
                    "1",
                    "--speed-time",
                    "60",
                ])
                .arg("--output")
                .arg(&output)
                .arg("--url")
                .arg(url.as_str());
            let ca = browser::root()?.join("ftps-ca.pem");
            if ca.is_file() {
                command.arg("--cacert").arg(ca);
            }
            if rate > 0 {
                command.arg("--limit-rate").arg(format!("{rate}k"));
            }
            (command, String::new())
        };
        let mut child = command
            .creation_flags(0x08000000)
            .kill_on_drop(true)
            .stdin(if input.is_empty() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input.as_bytes()).await?;
        }
        let mut progress = tokio::time::interval(Duration::from_millis(500));
        let status = loop {
            tokio::select! {
                status = child.wait() => break status?,
                _ = progress.tick() => {
                    if let Ok(meta) = fs::metadata(&output) {
                        self.job.lock().unwrap().done = meta.len();
                    }
                }
            }
        };
        ensure!(
            status.success(),
            "{} transfer failed ({status}). Check the server, trust and authentication settings.",
            url.scheme().to_uppercase()
        );
        let meta = output.symlink_metadata()?;
        ensure!(meta.is_file(), "The server did not return a regular file.");
        if let Ok(meta) = partial.symlink_metadata() {
            ensure!(meta.is_file(), "Unexpected partial file type.");
            fs::remove_file(&partial)?;
        }
        fs::rename(output, partial)?;
        let mut job = self.job.lock().unwrap();
        job.done = meta.len();
        job.total = Some(meta.len());
        Ok(())
    }
}
