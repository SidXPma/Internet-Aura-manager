use crate::{
    browser,
    model::*,
    transfer::{Limiter, Transfer},
};
use anyhow::{Context, Result, bail};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc::UnboundedReceiver, task::JoinHandle};
use tokio_util::sync::CancellationToken;

pub enum Event {
    Data(Value),
    Focus,
    Control(String, Option<String>),
    Finished(String, bool),
    Update(Result<Option<crate::updates::Update>, String>),
    Exit,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    Ready,
    Desktop {
        command: String,
        text: Option<String>,
    },
    Widget {
        shown: bool,
    },
    Add(Add),
    Qualities {
        url: String,
    },
    Pause {
        id: Option<String>,
    },
    Resume {
        id: Option<String>,
    },
    Remove {
        id: String,
    },
    Clear,
    Reveal {
        id: Option<String>,
    },
    Browse {
        folder: PathBuf,
    },
    Settings {
        settings: Settings,
    },
    Browser {
        enabled: bool,
    },
    Extension {
        firefox: bool,
    },
    Close,
}

struct Running {
    handle: JoinHandle<Result<()>>,
    token: CancellationToken,
    sample: (Instant, u64),
}

pub struct Queue {
    root: PathBuf,
    settings: Settings,
    jobs: Vec<Shared>,
    running: HashMap<String, Running>,
    client: Client,
    limiter: Arc<Limiter>,
    last_save: Instant,
    dirty: bool,
    connected: bool,
    notice: Option<String>,
    ready: bool,
}

fn shared(j: Job) -> Shared {
    Arc::new(Mutex::new(j))
}

impl Queue {
    pub fn new(root: PathBuf, state: State) -> Result<Self> {
        let connected = browser::enabled(&root);
        let client = Client::builder()
            .user_agent(concat!("InternetAuraManager/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(35))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()?;
        let limiter = Arc::new(Limiter::default());
        limiter.limit.store(state.settings.limit, Ordering::Relaxed);
        Ok(Self {
            root,
            settings: state.settings,
            jobs: state.jobs.into_iter().map(shared).collect(),
            running: HashMap::new(),
            client,
            limiter,
            last_save: Instant::now(),
            dirty: false,
            connected,
            notice: None,
            ready: false,
        })
    }

    fn state(&self) -> State {
        State {
            settings: self.settings.clone(),
            jobs: self
                .jobs
                .iter()
                .map(|j| j.lock().unwrap().clone())
                .collect(),
        }
    }

    fn persist(&mut self) -> Result<()> {
        self.dirty = true;
        self.state()
            .save(&self.root)
            .context("Unable to save the download queue")?;
        self.last_save = Instant::now();
        self.dirty = false;
        Ok(())
    }

    fn snapshot(&self) -> Value {
        let jobs: Vec<Value> = self
            .jobs
            .iter()
            .map(|j| {
                let j = j.lock().unwrap();
                let mut v = serde_json::to_value(&*j).unwrap();
                v["speed"] = json!(j.speed);
                v["phase"] = json!(j.phase);
                v["active"] = json!(j.active);
                v
            })
            .collect();
        json!({"type":"state","jobs":jobs,"settings":self.settings,"connected":self.connected,
               "browserPath":browser::folder(&self.root,false),"warning":self.notice})
    }

    fn add(&mut self, spec: Add) -> Result<()> {
        let start = self.jobs.len();
        self.jobs.extend(spec.jobs()?.into_iter().map(shared));
        if let Err(e) = self.persist() {
            self.jobs.truncate(start);
            return Err(e);
        }
        Ok(())
    }

    fn find(&self, id: &str) -> Result<Shared> {
        self.jobs
            .iter()
            .find(|j| j.lock().unwrap().id == id)
            .cloned()
            .context("Download no longer in queue")
    }

    fn act(&mut self, action: Action, send: &impl Fn(Event)) -> Result<()> {
        match action {
            Action::Ready => {
                self.ready = true;
                return Ok(());
            }
            Action::Widget { shown } => {
                self.settings.widget = shown;
            }
            Action::Desktop { .. }
            | Action::Close
            | Action::Browse { .. }
            | Action::Qualities { .. } => return Ok(()),
            Action::Add(spec) => {
                let count = spec.urls.len();
                self.add(spec)?;
                send(Event::Data(json!({"type":"added","count":count})));
                return Ok(());
            }
            Action::Pause { id } => {
                for entry in &self.jobs {
                    let mut j = entry.lock().unwrap();
                    if id.as_ref().is_some_and(|s| s != &j.id) {
                        continue;
                    }
                    if let Some(task) = self.running.get(&j.id) {
                        task.token.cancel();
                        j.phase = "Pausing".into();
                    } else if j.status == Status::Queued {
                        j.status = Status::Paused;
                    }
                }
            }
            Action::Resume { id } => {
                for entry in &self.jobs {
                    let mut j = entry.lock().unwrap();
                    if id.as_ref().is_some_and(|s| s != &j.id) {
                        continue;
                    }
                    if j.status == Status::Paused
                        || (id.is_some() && matches!(j.status, Status::Failed | Status::Queued))
                    {
                        j.status = Status::Queued;
                        if id.is_some() {
                            j.scheduled = 0;
                            j.recoveries = 0;
                        }
                        j.error.clear();
                    }
                }
                if let Some(id) = id
                    && let Some(i) = self.jobs.iter().position(|j| j.lock().unwrap().id == id)
                {
                    let item = self.jobs.remove(i);
                    self.jobs.insert(0, item);
                }
            }
            Action::Remove { id } => {
                if self.running.contains_key(&id) {
                    bail!("Pause this download before removing it");
                }
                let path = self.find(&id)?.lock().unwrap().partial();
                if path.try_exists()? {
                    fs::remove_file(path)?;
                }
                self.jobs.retain(|j| j.lock().unwrap().id != id);
            }
            Action::Clear => self
                .jobs
                .retain(|j| j.lock().unwrap().status != Status::Complete),
            Action::Reveal { id } => {
                if let Some(id) = id {
                    let j = self.find(&id)?;
                    let j = j.lock().unwrap();
                    let file = j.folder.join(&j.name);
                    if j.status == Status::Complete && file.is_file() {
                        Command::new("explorer.exe")
                            .arg("/select,")
                            .arg(file)
                            .spawn()?;
                    } else {
                        open_folder(&j.folder)?;
                    }
                } else {
                    open_folder(&self.settings.folder)?;
                }
                return Ok(());
            }
            Action::Settings { settings } => {
                settings.validate()?;
                self.limiter.limit.store(settings.limit, Ordering::Relaxed);
                self.settings = settings;
                self.persist()?;
                send(Event::Data(json!({"type":"saved"})));
                return Ok(());
            }
            Action::Browser { enabled } => {
                browser::configure(&self.root, enabled)?;
                self.connected = browser::enabled(&self.root);
                return Ok(());
            }
            Action::Extension { firefox } => {
                open_folder(&browser::folder(&self.root, firefox))?;
                return Ok(());
            }
        }
        self.persist()
    }

    async fn collect(&mut self, send: &impl Fn(Event)) -> bool {
        let finished: Vec<_> = self
            .running
            .iter()
            .filter(|(_, r)| r.handle.is_finished())
            .map(|(k, _)| k.clone())
            .collect();
        for id in &finished {
            let task = self.running.remove(id).unwrap();
            let result = task
                .handle
                .await
                .context("Transfer worker stopped")
                .and_then(|v| v);
            let Ok(job) = self.find(id) else { continue };
            let mut j = job.lock().unwrap();
            j.speed = 0;
            j.phase.clear();
            j.active = 0;
            if j.status == Status::Complete {
                j.recoveries = 0;
                if self.settings.notifications {
                    send(Event::Finished(j.name.clone(), true));
                }
                continue;
            }
            if task.token.is_cancelled() {
                j.status = Status::Paused;
            } else if let Err(e) = result {
                if self.settings.recovery
                    && let Some(delay) = crate::transfer::recovery_delay(&e, j.recoveries)
                {
                    j.recoveries = j.recoveries.saturating_add(1);
                    j.status = Status::Queued;
                    j.scheduled = now() + delay;
                    j.error = format!("Connection interrupted. Retrying in {delay}s.");
                } else {
                    j.status = Status::Failed;
                    j.error = format!("{e:#}");
                    if self.settings.notifications {
                        send(Event::Finished(j.name.clone(), false));
                    }
                }
            }
        }
        !finished.is_empty()
    }

    fn schedule(&mut self) -> bool {
        let mut changed = false;
        for entry in &self.jobs {
            let mut j = entry.lock().unwrap();
            if let Some(task) = self.running.get_mut(&j.id) {
                let elapsed = task.sample.0.elapsed().as_secs_f64();
                if elapsed >= 0.5 {
                    j.speed = (j.done.saturating_sub(task.sample.1) as f64 / elapsed) as u64;
                    task.sample = (Instant::now(), j.done);
                }
                continue;
            }
            if self.running.len() >= self.settings.parallel
                || j.status != Status::Queued
                || j.scheduled > now()
            {
                continue;
            }
            let transfer = Transfer {
                client: self.client.clone(),
                job: entry.clone(),
                connections: self.settings.connections,
                adaptive: self.settings.adaptive,
                limiter: self.limiter.clone(),
            };
            let token = CancellationToken::new();
            j.status = Status::Downloading;
            j.phase = "Connecting".into();
            j.error.clear();
            j.scheduled = 0;
            self.running.insert(
                j.id.clone(),
                Running {
                    handle: tokio::spawn(transfer.run(token.clone())),
                    token,
                    sample: (Instant::now(), j.done),
                },
            );
            changed = true;
        }
        changed
    }

    fn inbox(&mut self, send: &impl Fn(Event)) -> Result<bool> {
        let mut updated = false;
        if fs::remove_file(self.root.join("focus")).is_ok() {
            send(Event::Focus);
        }
        for item in fs::read_dir(self.root.join("inbox"))? {
            let path = item?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let mut action = || -> Result<()> {
                let input: Value = serde_json::from_reader(fs::File::open(&path)?)?;
                let browser::Incoming {
                    urls,
                    kind,
                    quality,
                } = if input.is_array() {
                    browser::Incoming {
                        urls: serde_json::from_value(input)?,
                        kind: None,
                        quality: 0,
                    }
                } else {
                    serde_json::from_value(input)?
                };
                if !urls.is_empty() {
                    self.add(Add {
                        kind,
                        quality,
                        urls,
                        folder: self.settings.folder.clone(),
                        name: String::new(),
                        expected: String::new(),
                        scheduled: 0,
                    })?;
                }
                Ok(())
            };
            let reply = match (action)() {
                Ok(()) => "ok".into(),
                Err(e) => format!("{e:#}"),
            };
            browser::acknowledge(&path, &reply)?;
            send(Event::Focus);
            updated = true;
        }
        Ok(updated)
    }

    pub async fn run(mut self, mut input: UnboundedReceiver<Action>, send: impl Fn(Event)) {
        let mut interval = tokio::time::interval(Duration::from_millis(300));
        let mut last_update = Instant::now();
        loop {
            let mut redraw = false;
            tokio::select! {
                _=interval.tick()=> {
                    match self.inbox(&send) {
                        Ok(true)=>redraw=true,
                        Err(e)=>send(error_event(e)),
                        _=>{}
                    }
                }
                msg=input.recv()=> {
                    let Some(action)=msg else {break};
                    if matches!(action,Action::Close){break;}
                    if let Err(e)=self.act(action,&send) {send(error_event(e));}
                    redraw=true;
                }
            }
            let finished = self.collect(&send).await;
            let started = self.schedule();
            let busy = !self.running.is_empty();
            if finished
                || started
                || ((busy || self.dirty) && self.last_save.elapsed() >= Duration::from_secs(1))
            {
                self.notice = self.persist().err().map(|e| format!("{e:#}"));
                redraw = true;
            }
            if self.ready
                && (redraw || (busy && last_update.elapsed() >= Duration::from_millis(280)))
            {
                send(Event::Data(self.snapshot()));
                last_update = Instant::now();
            }
        }
        // Only the transfers interrupted by closing the window should restart.
        let restart: Vec<_> = self
            .running
            .iter()
            .filter(|(_, t)| !t.token.is_cancelled())
            .map(|(key, _)| key.clone())
            .collect();
        for running in self.running.values() {
            running.token.cancel();
        }
        while !self.running.is_empty() {
            self.collect(&|_| {}).await;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for key in restart {
            if let Ok(job) = self.find(&key) {
                let mut j = job.lock().unwrap();
                if j.status == Status::Paused && self.settings.recovery {
                    j.status = Status::Queued;
                }
            }
        }
        if let Err(e) = self.persist() {
            rfd::MessageDialog::new()
                .set_title("Internet Aura Manager")
                .set_description(format!("{e:#}"))
                .show();
        }
        send(Event::Exit);
    }
}

fn open_folder(path: &Path) -> Result<()> {
    check_dir(path)?;
    Command::new("explorer.exe").arg(path).spawn()?;
    Ok(())
}

pub fn error_event(e: anyhow::Error) -> Event {
    Event::Data(json!({"type":"error","message":format!("{e:#}")}))
}
