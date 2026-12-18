use crate::{
    browser,
    model::*,
    performance::{Connections, Environment},
    transfer::{HttpClients, Limiter, Transfer},
};
use anyhow::{Context, Result, bail};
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
    Shutdown,
    Exit,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    Ready,
    Repair {
        id: String,
        url: Option<String>,
    },
    Extracted {
        id: String,
    },
    Desktop {
        command: String,
        text: Option<String>,
    },
    Widget {
        shown: bool,
    },
    Add(Add),
    Collection {
        url: String,
    },
    TransferPolicy {
        id: String,
        priority: Priority,
        bandwidth: u32,
    },
    Preview {
        id: Option<String>,
    },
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
    Backup {
        path: PathBuf,
    },
    Restore {
        path: PathBuf,
    },
    Shutdown {
        armed: bool,
    },
    #[serde(skip)]
    External {
        command: crate::control::Command,
        reply: tokio::sync::oneshot::Sender<Result<Value>>,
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
    limiter: Arc<Limiter>,
}

pub struct Queue {
    root: PathBuf,
    settings: Settings,
    jobs: Vec<Shared>,
    running: HashMap<String, Running>,
    clients: Arc<HttpClients>,
    environment: Environment,
    last_environment: Instant,
    allocation: Arc<Connections>,
    isolated: bool,
    limiter: Arc<Limiter>,
    last_save: Instant,
    dirty: bool,
    connected: bool,
    preview: Option<crate::preview::Session>,
    notice: Option<String>,
    ready: bool,
    shutdown_armed: bool,
    shutdown_deadline: Option<Instant>,
}

fn shared(j: Job) -> Shared {
    Arc::new(Mutex::new(j))
}

impl Queue {
    pub fn new(root: PathBuf, state: State) -> Result<Self> {
        crate::security::clean_inbox(&root);
        let connected = browser::enabled(&root);
        let clients = Arc::new(HttpClients::new()?);
        let isolated = std::env::var_os("AURA_DATA_DIR").is_some();
        let environment = if isolated {
            Environment::default()
        } else {
            Environment::detect()
        };
        let limiter = Arc::new(Limiter::default());
        limiter.limit.store(state.settings.limit, Ordering::Relaxed);
        Ok(Self {
            root,
            settings: state.settings,
            jobs: state.jobs.into_iter().map(shared).collect(),
            running: HashMap::new(),
            clients,
            environment,
            last_environment: Instant::now(),
            allocation: Arc::new(Connections::default()),
            isolated,
            limiter,
            last_save: Instant::now(),
            dirty: false,
            connected,
            preview: None,
            notice: None,
            ready: false,
            shutdown_armed: false,
            shutdown_deadline: None,
        })
    }

    fn state(&self) -> State {
        State {
            settings: self.settings.clone(),
            jobs: self
                .jobs
                .iter()
                .filter_map(|job| {
                    let job = job.lock().unwrap();
                    (!self.settings.privacy_mode || job.status != Status::Complete)
                        .then(|| job.clone())
                })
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
                v["estimate"] = json!(j.estimate);
                v["phase"] = json!(j.phase);
                v["active"] = json!(j.active);
                if let Some(warning) = crate::security::source_warning(&j.url, &self.settings) {
                    v["sourceWarning"] = json!(warning);
                }
                v
            })
            .collect();
        json!({"type":"state","jobs":jobs,"settings":self.settings,"connected":self.connected,
               "shutdownArmed":self.shutdown_armed,"shutdownCountdown":self.shutdown_deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()).as_secs()+1),
               "browserPath":browser::folder(&self.root,false),"warning":self.notice,"environment":self.environment})
    }

    fn add(&mut self, spec: Add, use_rule_folder: bool) -> Result<usize> {
        let candidates = spec.jobs()?;
        let urls: std::collections::HashSet<_> =
            candidates.iter().map(|j| j.url.as_str()).collect();
        let mut history = HashMap::<String, Vec<Shared>>::new();
        if !spec.allow_duplicate {
            for old in &self.jobs {
                let job = old.lock().unwrap();
                if urls.contains(job.url.as_str()) {
                    history
                        .entry(job.url.clone())
                        .or_default()
                        .push(old.clone());
                }
            }
        }
        let mut pending = Vec::new();
        for mut job in candidates {
            crate::smart::apply_rule(&self.settings, &mut job, use_rule_folder)?;
            if !spec.allow_duplicate
                && (pending.iter().any(|old| crate::smart::duplicate(old, &job))
                    || history.get(&job.url).is_some_and(|older| {
                        older
                            .iter()
                            .any(|old| crate::smart::duplicate(&old.lock().unwrap(), &job))
                    }))
            {
                continue;
            }
            pending.push(job);
        }
        let count = pending.len();
        anyhow::ensure!(
            count > 0,
            "This download is already in the queue or was saved. Choose Download again to request another copy."
        );
        let start = self.jobs.len();
        self.jobs.extend(pending.into_iter().map(shared));
        if let Err(e) = self.persist() {
            self.jobs.truncate(start);
            return Err(e);
        }
        Ok(count)
    }

    fn find(&self, id: &str) -> Result<Shared> {
        self.jobs
            .iter()
            .find(|j| j.lock().unwrap().id == id)
            .cloned()
            .context("Download no longer in queue")
    }

    fn incoming(&mut self, batch: browser::Incoming) -> Result<usize> {
        let folder = browser::resolve_destination(&self.settings, &batch.destination)?;
        let use_rule_folder = folder.is_none();
        self.add(
            Add {
                kind: batch.kind,
                quality: batch.quality,
                media: Default::default(),
                transfer: Default::default(),
                smart: Default::default(),
                allow_duplicate: false,
                urls: batch.urls,
                folder: folder.unwrap_or_else(|| self.settings.folder.clone()),
                name: String::new(),
                expected: String::new(),
                scheduled: 0,
            },
            use_rule_folder,
        )
    }

    fn external(
        &mut self,
        command: crate::control::Command,
        send: &impl Fn(Event),
    ) -> Result<Value> {
        use crate::control::Command as Api;
        anyhow::ensure!(self.settings.local_api, "The local API is disabled.");
        match command {
            Api::List => Ok(json!({"jobs":self.jobs.iter().map(|entry| {
                let job = entry.lock().unwrap();
                json!({"id":job.id,"name":job.name,"status":job.status,"done":job.done,"total":job.total})
            }).collect::<Vec<_>>()})),
            Api::Add { urls } => {
                let count = self.incoming(browser::Incoming {
                    urls,
                    quality: 0,
                    kind: None,
                    destination: String::new(),
                })?;
                Ok(json!({"added":count}))
            }
            Api::Pause { id } => {
                self.find(&id)?;
                self.act(Action::Pause { id: Some(id) }, send)?;
                Ok(json!({"ok":true}))
            }
            Api::Resume { id } => {
                self.find(&id)?;
                self.act(Action::Resume { id: Some(id) }, send)?;
                Ok(json!({"ok":true}))
            }
        }
    }

    fn shutdown_after_queue(&mut self, finished: bool, send: &impl Fn(Event)) {
        if !self.shutdown_armed {
            return;
        }
        if !self.running.is_empty()
            || self
                .jobs
                .iter()
                .any(|j| j.lock().unwrap().status != Status::Complete)
        {
            self.shutdown_deadline = None;
            return;
        }
        if finished && !self.jobs.is_empty() && self.shutdown_deadline.is_none() {
            self.shutdown_deadline = Some(Instant::now() + Duration::from_secs(60));
        }
        if self
            .shutdown_deadline
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            self.shutdown_armed = false;
            self.shutdown_deadline = None;
            if !self.isolated {
                send(Event::Shutdown);
            }
        }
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
            Action::TransferPolicy {
                id,
                priority,
                bandwidth,
            } => {
                anyhow::ensure!(
                    bandwidth <= 1_000_000,
                    "Invalid per-download bandwidth limit."
                );
                let job = self.find(&id)?;
                let mut job = job.lock().unwrap();
                job.transfer.priority = priority;
                job.transfer.bandwidth = bandwidth;
                drop(job);
                if let Some(task) = self.running.get(&id) {
                    task.limiter.limit.store(bandwidth, Ordering::Relaxed);
                }
                self.persist()?;
                send(Event::Data(json!({"type":"policySaved"})));
                return Ok(());
            }
            Action::Preview { id } => {
                self.preview = None;
                if let Some(id) = id {
                    let path = {
                        let job = self.find(&id)?;
                        let job = job.lock().unwrap();
                        anyhow::ensure!(
                            job.status == Status::Complete,
                            "Wait for the download to finish."
                        );
                        job.folder.join(&job.name)
                    };
                    let (session, url) = crate::preview::Session::open(&path)?;
                    self.preview = Some(session);
                    send(Event::Data(json!({"type":"preview","id":id,"url":url})));
                }
                return Ok(());
            }
            Action::Desktop { .. }
            | Action::Close
            | Action::Browse { .. }
            | Action::Collection { .. }
            | Action::Qualities { .. } => return Ok(()),
            Action::Add(spec) => {
                let requested = spec.urls.len();
                let count = self.add(spec, true)?;
                send(Event::Data(
                    json!({"type":"added","count":count,"duplicates":requested-count}),
                ));
                return Ok(());
            }
            Action::Repair { id, url } => {
                anyhow::ensure!(
                    !self.running.contains_key(&id),
                    "Pause this download before repairing it."
                );
                let job = self.find(&id)?;
                let mut job = job.lock().unwrap();
                anyhow::ensure!(
                    matches!(job.status, Status::Paused | Status::Failed),
                    "Repair is available for paused or failed transfers."
                );
                if let Some(url) = url.filter(|v| !v.trim().is_empty()) {
                    anyhow::ensure!(
                        job.kind == Kind::File && job.url.starts_with("http"),
                        "Replace links for direct HTTP or HTTPS files."
                    );
                    let mut url = parse_url(&url)?;
                    anyhow::ensure!(
                        matches!(url.scheme(), "http" | "https"),
                        "Use an HTTP or HTTPS replacement link."
                    );
                    url.set_fragment(None);
                    job.url = url.into();
                    job.transfer.mirrors.clear();
                    job.smart.refresh_url.clear();
                    job.validator = None;
                }
                let reusable = job.validator.as_deref().is_some_and(|validator| {
                    if !job.parts.is_empty() {
                        return job.total.is_some_and(|size| job.resumable(size, validator));
                    }
                    job.partial()
                        .symlink_metadata()
                        .is_ok_and(|file| file.is_file() && file.len() >= job.done)
                });
                // The next request validates the remote identity even when the
                // existing local checkpoint is structurally intact.
                if !reusable {
                    job.validator = None;
                    job.parts.clear();
                    job.done = 0;
                    job.total = None;
                    job.units = 0;
                }
                job.status = Status::Queued;
                job.scheduled = 0;
                job.recoveries = 0;
                job.error.clear();
                job.smart.start_when = crate::smart::StartWhen::Ready;
                drop(job);
                self.persist()?;
                send(Event::Data(json!({"type":"repairQueued"})));
                return Ok(());
            }
            Action::Extracted { id } => {
                let job = self.find(&id)?;
                let job = job.lock().unwrap();
                let name = job.extracted.as_ref().context("No extracted folder")?;
                open_folder(&job.folder.join(name))?;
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
                            j.smart.start_when = crate::smart::StartWhen::Ready;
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
                let previous = std::mem::replace(&mut self.settings, settings);
                if let Err(error) = self.persist() {
                    self.settings = previous;
                    return Err(error);
                }
                self.limiter
                    .limit
                    .store(self.settings.limit, Ordering::Relaxed);
                send(Event::Data(json!({"type":"saved"})));
                return Ok(());
            }
            Action::Backup { path } => {
                crate::security::backup(&path, &self.settings)?;
                send(Event::Data(
                    json!({"type":"settingsBackup","message":"Encrypted settings saved."}),
                ));
                return Ok(());
            }
            Action::Restore { path } => {
                let settings = crate::security::restore(&path)?;
                self.act(Action::Settings { settings }, send)?;
                send(Event::Data(
                    json!({"type":"settingsBackup","message":"Settings restored."}),
                ));
                return Ok(());
            }
            Action::Shutdown { armed } => {
                anyhow::ensure!(
                    !armed
                        || self.jobs.iter().any(|job| matches!(
                            job.lock().unwrap().status,
                            Status::Queued | Status::Downloading
                        )),
                    "Queue a download before arming shutdown."
                );
                self.shutdown_armed = armed;
                self.shutdown_deadline = None;
                return Ok(());
            }
            Action::External { command, reply } => {
                let result = self.external(command, send);
                let _ = reply.send(result);
                return Ok(());
            }
            Action::Browser { enabled } => {
                browser::configure(&self.root, enabled)?;
                self.connected = browser::enabled(&self.root);
                return Ok(());
            }
            Action::Extension { firefox } => {
                if browser::portable() {
                    browser::export(&self.root)?;
                }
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
            j.estimate = 0;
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
        if !self.isolated && self.last_environment.elapsed() >= Duration::from_secs(5) {
            let environment = Environment::detect();
            changed = environment != self.environment;
            self.environment = environment;
            self.last_environment = Instant::now();
        }
        let (parallel, budget) = self.environment.limits(&self.settings);
        let mut ready = Vec::new();
        let now = now();
        let night = crate::smart::nighttime();
        let idle = self.running.is_empty();
        for entry in &self.jobs {
            let mut j = entry.lock().unwrap();
            if let Some(task) = self.running.get_mut(&j.id) {
                let elapsed = task.sample.0.elapsed().as_secs_f64();
                if elapsed >= 0.5 {
                    j.speed = (j.done.saturating_sub(task.sample.1) as f64 / elapsed) as u64;
                    j.estimate = if j.speed == 0 || j.estimate == 0 {
                        j.speed
                    } else {
                        j.estimate.saturating_mul(3).saturating_add(j.speed) / 4
                    };
                    task.sample = (Instant::now(), j.done);
                }
                continue;
            }
            let start = j.smart.start_when;
            let ready_now = match start {
                crate::smart::StartWhen::Ready => true,
                crate::smart::StartWhen::Unmetered => self.isolated || self.environment.unmetered(),
                crate::smart::StartWhen::Idle => idle,
                crate::smart::StartWhen::Night => night,
            };
            if j.status == Status::Queued && j.scheduled <= now && ready_now {
                ready.push((std::cmp::Reverse(j.transfer.priority), start, entry.clone()));
            }
        }
        let slots = parallel.saturating_sub(self.running.len()).min(ready.len());
        self.allocation.update(budget, self.running.len() + slots);
        ready.sort_by_key(|(priority, ..)| *priority);
        let mut started = 0;
        for (_, start, entry) in ready {
            if started == slots {
                break;
            }
            // An idle-only transfer gets its own slot when the queue is empty.
            if start == crate::smart::StartWhen::Idle && !self.running.is_empty() {
                continue;
            }
            started += 1;
            let mut j = entry.lock().unwrap();
            let job_limiter = Arc::new(Limiter::default());
            job_limiter
                .limit
                .store(j.transfer.bandwidth, Ordering::Relaxed);
            let transfer = Transfer {
                clients: self.clients.clone(),
                job: entry.clone(),
                connections: self.settings.connections,
                adaptive: self.settings.adaptive,
                limiter: self.limiter.clone(),
                job_limiter: job_limiter.clone(),
                allocation: self.allocation.clone(),
                low_memory: self.settings.low_memory,
                defender_scan: self.settings.defender_scan,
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
                    limiter: job_limiter,
                },
            );
            changed = true;
        }
        self.allocation.update(budget, self.running.len());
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
                let batch: browser::Incoming = if input.is_array() {
                    browser::Incoming {
                        urls: serde_json::from_value(input)?,
                        kind: None,
                        quality: 0,
                        destination: String::new(),
                    }
                } else {
                    serde_json::from_value(input)?
                };
                self.incoming(batch)?;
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
            let countdown = self.shutdown_deadline.is_some();
            self.shutdown_after_queue(finished, &send);
            if self.settings.privacy_mode && (redraw || finished) {
                self.jobs.retain(|entry| {
                    let job = entry.lock().unwrap();
                    job.status != Status::Complete || self.running.contains_key(&job.id)
                });
            }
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
                && (redraw
                    || ((countdown || busy) && last_update.elapsed() >= Duration::from_millis(280)))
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
