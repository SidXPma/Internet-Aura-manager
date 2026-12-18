use crate::{
    browser,
    model::{State, Status},
    queue::Action,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State as WebState},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::Ipv4Addr,
    path::Path,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    runtime::Runtime,
    sync::{mpsc::UnboundedSender, oneshot},
};
use uuid::Uuid;

const API_FILE: &str = "api.json";

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    List,
    Add { urls: Vec<String> },
    Pause { id: String },
    Resume { id: String },
}

#[derive(Clone)]
struct Api {
    host: String,
    bearer: String,
    queue: UnboundedSender<Action>,
}

#[derive(Serialize)]
struct Access<'a> {
    endpoint: String,
    token: &'a str,
}

pub struct Server {
    task: tokio::task::JoinHandle<()>,
    _access: tempfile::TempPath,
}

impl Server {
    pub fn start(root: &Path, queue: UnboundedSender<Action>, runtime: &Runtime) -> Result<Self> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let host = listener.local_addr()?.to_string();
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let access = Access {
            endpoint: format!("http://{host}/v1"),
            token: &token,
        };
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(file.as_file_mut(), &access)?;
        file.as_file_mut().flush()?;
        let path = root.join(API_FILE);
        file.persist(&path)?;
        let access = tempfile::TempPath::try_from_path(path)?;
        let web = Router::new()
            .route("/v1/jobs", get(jobs))
            .route("/v1/queue", post(queue_command))
            .layer(DefaultBodyLimit::max(128 * 1024))
            .with_state(Api {
                host,
                bearer: format!("Bearer {token}"),
                queue,
            });
        let _entered = runtime.enter();
        let listener = TcpListener::from_std(listener)?;
        let task = runtime.spawn(async move {
            let _ = axum::serve(listener, web).await;
        });
        Ok(Self {
            task,
            _access: access,
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn jobs(WebState(api): WebState<Api>, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    dispatch(api, headers, Command::List).await
}

async fn queue_command(
    WebState(api): WebState<Api>,
    headers: HeaderMap,
    Json(command): Json<Command>,
) -> (StatusCode, Json<Value>) {
    dispatch(api, headers, command).await
}

async fn dispatch(api: Api, headers: HeaderMap, command: Command) -> (StatusCode, Json<Value>) {
    let authorized = headers.get("host").is_some_and(|h| h == api.host.as_str())
        && !headers.contains_key("origin")
        && headers
            .get("authorization")
            .is_some_and(|header| bool::from(api.bearer.as_bytes().ct_eq(header.as_bytes())));
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Invalid local API credentials."})),
        );
    }
    let (reply, result) = oneshot::channel();
    if api.queue.send(Action::External { command, reply }).is_ok() {
        match tokio::time::timeout(Duration::from_secs(5), result).await {
            Ok(Ok(Ok(value))) => return (StatusCode::OK, Json(value)),
            Ok(Ok(Err(error))) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error":format!("{error:#}")})),
                );
            }
            _ => {}
        }
    }
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error":"The desktop queue did not respond."})),
    )
}

pub fn cli(args: &[String]) -> Result<()> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let root = browser::root()?;
    match args.as_slice() {
        ["add", urls @ ..] => {
            submit(urls.iter().map(|url| (*url).to_owned()).collect())?;
        }
        ["import", file] => {
            const LIMIT: u64 = 1024 * 1024;
            let mut bytes = Vec::new();
            std::fs::File::open(file)?
                .take(LIMIT + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() as u64 <= LIMIT,
                "The queue link file is too large."
            );
            submit(serde_json::from_slice(
                bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
            )?)?;
        }
        ["export"] => {
            let state = State::load(&root)?;
            let urls: Vec<_> = state
                .jobs
                .iter()
                .filter(|job| {
                    matches!(
                        job.status,
                        Status::Queued | Status::Paused | Status::Downloading
                    )
                })
                .map(|job| &job.url)
                .take(500)
                .collect();
            println!("{}", serde_json::to_string_pretty(&urls)?);
        }
        ["webdav-list", url] => {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&runtime.block_on(crate::webdav::list(url))?)?
            );
        }
        ["list"] => {
            let jobs: Vec<_> = State::load(&root)?.jobs.iter().map(|job| {
                json!({"id":job.id,"name":job.name,"status":job.status,"done":job.done,"total":job.total})
            }).collect();
            println!("{}", serde_json::to_string_pretty(&jobs)?);
        }
        ["api-file"] => {
            let path = root.join(API_FILE);
            ensure!(
                path.is_file(),
                "Open Aura and enable the local API in Settings."
            );
            println!("{}", path.display());
        }
        ["license"] => print!("{}", include_str!("../LICENSE")),
        [] | ["help"] | ["--help"] => {
            println!(
                "Internet Aura Manager {}\n--cli add URL [URL...]\n--cli list\n--cli export\n--cli import FILE\n--cli webdav-list HTTPS_URL\n--cli api-file\n--cli license\nAppend --portable to use AuraData alongside the executable.",
                crate::setup::VERSION
            );
        }
        _ => anyhow::bail!("Use --cli help to list commands."),
    }
    Ok(())
}

fn submit(urls: Vec<String>) -> Result<()> {
    ensure!(
        (1..=500).contains(&urls.len()),
        "Pass between 1 and 500 URLs."
    );
    for url in &urls {
        crate::model::parse_url(url)?;
    }
    browser::submit(&browser::Incoming {
        urls,
        quality: 0,
        kind: None,
        destination: String::new(),
    })?;
    println!("Added to Internet Aura Manager.");
    Ok(())
}

pub fn qr(url: &str) -> Result<String> {
    let url = crate::model::parse_url(url)?;
    ensure!(url.scheme() == "https", "QR link sharing requires HTTPS.");
    ensure!(
        url.as_str().len() <= 1500,
        "This URL is too long for a readable QR code."
    );
    let code = qrcode::QrCode::new(url.as_str()).context("Could not encode this URL.")?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(300, 300)
        .build())
}
