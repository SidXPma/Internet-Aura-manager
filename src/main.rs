#![windows_subsystem = "windows"]
mod browser;
mod ftp;
mod hls;
mod model;
mod offline;
mod queue;
mod transfer;
mod youtube;

use anyhow::{Context, Result};
use base64::Engine;
use queue::{Action, Event as Notice, Queue};
use serde_json::json;
use std::fs::OpenOptions;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::IconExtWindows,
    window::{Icon, Theme, WindowBuilder},
};
use wry::{WebContext, WebViewBuilder};

const NAME: &str = "Internet Aura Manager";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if browser::from_browser(&args) {
        let _ = browser::serve();
        return;
    }
    if args.first().is_some_and(|a| a == "--install-chrome") {
        let result = browser::root().and_then(|root| browser::install_chrome(&root));
        std::process::exit(i32::from(result.is_err()));
    }
    if args.first().is_some_and(|a| a == "--export-extensions") {
        let result = std::env::current_exe()
            .map_err(anyhow::Error::from)
            .and_then(|exe| browser::export(exe.parent().unwrap()));
        std::process::exit(i32::from(result.is_err()));
    }
    if let Err(e) = desktop(args.first().is_some_and(|a| a == "--handoff")) {
        rfd::MessageDialog::new()
            .set_title(NAME)
            .set_level(rfd::MessageLevel::Error)
            .set_description(format!("{e:#}"))
            .show();
    }
}

fn theme(dark: bool) -> Option<Theme> {
    Some(if dark { Theme::Dark } else { Theme::Light })
}

fn desktop(handoff: bool) -> Result<()> {
    let root = browser::root()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("app.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            if !handoff {
                std::fs::write(root.join("focus"), [])?;
            }
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }
    let state = model::State::load(&root)?;
    let mut dark = state.settings.dark;
    let queue = Queue::new(root.clone(), state)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?;
    let events = EventLoopBuilder::<Notice>::with_user_event().build();
    let notify = events.create_proxy();
    let mut size = LogicalSize::new(1140.0_f64, 745.0_f64);
    if let Some(monitor) = events.primary_monitor() {
        let display = monitor.size().to_logical::<f64>(monitor.scale_factor());
        size.width = (display.width - 60.).clamp(820., size.width);
        size.height = (display.height - 115.).clamp(540., size.height);
    }
    let window = WindowBuilder::new()
        .with_title(NAME)
        .with_inner_size(size)
        .with_min_inner_size(LogicalSize::new(820., 540.))
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_theme(theme(dark))
        .build(&events)?;
    let html = include_str!("../ui/index.html")
        .replace("/*CSS*/", include_str!("../ui/style.css"))
        .replace(
            "<!--LOGO-->",
            &format!(
                "<img alt=\"\" src=\"data:image/png;base64,{}\">",
                base64::engine::general_purpose::STANDARD
                    .encode(include_bytes!("../extension/icon.png"))
            ),
        )
        .replace("__VERSION__", env!("CARGO_PKG_VERSION"))
        .replace("<!--ART-->", include_str!("../ui/empty.svg"))
        .replace("<!--ICONS-->", include_str!("../ui/icons.svg"))
        .replace("/*APP*/", include_str!("../ui/app.js"))
        .replace("__THEME__", if dark { "dark" } else { "light" });
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let input = sender.clone();
    let picker = events.create_proxy();
    let probe_runtime = runtime.handle().clone();
    let mut context = WebContext::new(Some(root.join("WebView")));
    let first_navigation = std::cell::Cell::new(true);
    let web = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(html)
        .with_devtools(false)
        .with_navigation_handler(move |_| first_navigation.replace(false))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_ipc_handler(
            move |req| match serde_json::from_str::<Action>(req.body()) {
                Ok(Action::Qualities { url }) => {
                    let proxy = picker.clone();
                    probe_runtime.spawn(async move {
                        let answer = match youtube::qualities(&url).await {
                            Ok(levels) => json!({"type":"qualities","url":url,"levels":levels}),
                            Err(err) => {
                                json!({"type":"qualities","url":url,"error":err.to_string()})
                            }
                        };
                        let _ = proxy.send_event(Notice::Data(answer));
                    });
                }
                Ok(Action::Browse { folder }) => {
                    let proxy = picker.clone();
                    std::thread::spawn(move || {
                        if let Some(path) =
                            rfd::FileDialog::new().set_directory(folder).pick_folder()
                        {
                            let _ = proxy
                                .send_event(Notice::Data(json!({"type":"folder","path":path})));
                        }
                    });
                }
                Ok(action) => {
                    let _ = input.send(action);
                }
                Err(e) => {
                    let _ = picker.send_event(queue::error_event(e.into()));
                }
            },
        )
        .build(&window)
        .context("Could not open Microsoft Edge WebView2")?;
    runtime.spawn(queue.run(receiver, move |event| {
        let _ = notify.send_event(event);
    }));
    events.run(move |event, _, flow| {
        let _hold = (&lock, &runtime, &context);
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                window.set_visible(false);
                let _ = sender.send(Action::Close);
            }
            Event::UserEvent(Notice::Exit) => *flow = ControlFlow::Exit,
            Event::UserEvent(Notice::Focus) => {
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(Notice::Data(data)) => {
                if let Some(value) = data["settings"]["dark"].as_bool()
                    && dark != value
                {
                    dark = value;
                    window.set_theme(theme(value));
                }
                let _ = web.evaluate_script(&format!("window.receive({data})"));
            }
            _ => {}
        }
    });
}
