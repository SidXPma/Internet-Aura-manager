use crate::queue::Event;
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    platform::windows::WindowBuilderExtWindows,
    window::{Window, WindowBuilder},
};
use wry::{WebContext, WebView, WebViewBuilder};

pub struct Widget {
    web: WebView,
    pub window: Window,
    snapshot: Value,
}
#[derive(Deserialize)]
struct Message {
    command: String,
    text: Option<String>,
}
impl Widget {
    pub fn new(
        target: &EventLoopWindowTarget<Event>,
        context: &mut WebContext,
        proxy: EventLoopProxy<Event>,
    ) -> Result<Self> {
        let mut builder = WindowBuilder::new()
            .with_title("Aura mini")
            .with_inner_size(LogicalSize::new(342., 100.))
            .with_resizable(false)
            .with_focused(false)
            .with_decorations(false)
            .with_always_on_top(true)
            .with_skip_taskbar(true);
        if let Some(m) = target.primary_monitor() {
            let size = m.size().to_logical::<f64>(m.scale_factor());
            builder = builder.with_position(LogicalPosition::new(
                (size.width - 366.).max(0.),
                (size.height - 196.).max(0.),
            ));
        }
        let window = builder.build(target)?;
        let first = std::cell::Cell::new(true);
        let web = WebViewBuilder::new_with_web_context(context)
            .with_html(include_str!("../ui/widget.html"))
            .with_navigation_handler(move |_| first.replace(false))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_ipc_handler(move |req| {
                if let Ok(msg) = serde_json::from_str::<Message>(req.body())
                    && matches!(
                        msg.command.as_str(),
                        "move" | "show" | "pause" | "resume" | "hideWidget" | "add" | "miniReady"
                    )
                {
                    let _ = proxy.send_event(Event::Control(msg.command, msg.text));
                }
            })
            .build(&window)?;
        Ok(Self {
            web,
            window,
            snapshot: Value::Null,
        })
    }
    pub fn update(&mut self, state: &Value) {
        let Some(jobs) = state["jobs"].as_array() else {
            return;
        };
        let running = jobs.iter().any(|j| j["status"] == "downloading");
        let active: Vec<_> = jobs
            .iter()
            .filter(|j| j["status"] == "downloading" || (!running && j["status"] == "queued"))
            .collect();
        let paused = jobs.iter().any(|j| j["status"] == "paused");
        let speed = active
            .iter()
            .filter_map(|j| j["speed"].as_u64())
            .sum::<u64>();
        let (done, total) = active.iter().fold((0u128, Some(0u128)), |(d, t), j| {
            (
                d + j["done"].as_u64().unwrap_or(0) as u128,
                t.and_then(|n| j["total"].as_u64().map(|m| n + m as u128)),
            )
        });
        let progress = total
            .filter(|n| *n > 0)
            .map(|n| (100 * done / n).min(100) as u64);
        let name = match active.len() {
            0 if paused => "Downloads paused".into(),
            0 => "Internet Aura Manager".to_owned(),
            1 => active[0]["name"].as_str().unwrap_or("Downloading").into(),
            n => format!("{n} downloads"),
        };
        self.snapshot = json!({"dark":state["settings"]["dark"],"running":running,"count":active.len(),"speed":speed,"paused":paused,"name":name,"progress":progress});
        self.render();
    }
    pub fn render(&self) {
        if !self.snapshot.is_null() {
            let _ = self
                .web
                .evaluate_script(&format!("window.renderMini?.({})", self.snapshot));
        }
    }
}
