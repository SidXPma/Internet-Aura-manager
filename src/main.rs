#![windows_subsystem = "windows"]
mod appearance;
mod browser;
mod control;
mod ftp;
mod hls;
mod media;
mod model;
mod native;
mod offline;
mod performance;
mod preview;
mod queue;
mod secure_transfer;
mod security;
mod setup;
mod smart;
mod transfer;
mod updates;
mod video_tools;
mod webdav;
mod widget;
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
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| arg != "--portable")
        .collect();
    if args.first().is_some_and(|arg| arg == "--cli") {
        if let Err(error) = control::cli(&args[1..]) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    if browser::from_browser(&args) {
        let _ = browser::serve();
        return;
    }
    match setup::handle(&args) {
        Ok(true) => return,
        Ok(false) => (),
        Err(e) => {
            if std::env::var_os("AURA_DATA_DIR").is_none()
                && !args.iter().any(|s| {
                    matches!(
                        s.as_str(),
                        "--no-launch"
                            | "--register-install"
                            | "--finish-update"
                            | "--install-video-tools"
                            | "--refresh-video-tools"
                    )
                })
            {
                report(e);
            } else {
                eprintln!("{e:#}");
            }
            std::process::exit(1);
        }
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
    if let Err(e) = desktop(
        args.first().is_some_and(|a| a == "--handoff"),
        args.first().is_some_and(|a| a == "--welcome"),
        args.iter().any(|a| a == "--skip-video-tools"),
    ) {
        report(e);
    }
}

fn report(e: anyhow::Error) {
    rfd::MessageDialog::new()
        .set_title(NAME)
        .set_level(rfd::MessageLevel::Error)
        .set_description(format!("{e:#}"))
        .show();
}

fn theme(dark: bool) -> Option<Theme> {
    Some(if dark { Theme::Dark } else { Theme::Light })
}

fn desktop(handoff: bool, mut welcome: bool, skip_video_tools: bool) -> Result<()> {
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
    let mut settings = state.settings.clone();
    let dark = settings.dark || settings.interface.material == appearance::Material::Oled;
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
        .replace("/*INTERFACE*/", include_str!("../ui/interface.js"))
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
                Ok(Action::Collection { url }) => {
                    let proxy = picker.clone();
                    probe_runtime.spawn(async move {
                        let response = match youtube::collection(&url).await {
                            Ok(videos) => json!({"type":"collection","url":url,"videos":videos}),
                            Err(e) => json!({"type":"collection","url":url,"error":e.to_string()}),
                        };
                        let _ = proxy.send_event(Notice::Data(response));
                    });
                }
                Ok(Action::Qualities { url }) => {
                    let proxy = picker.clone();
                    probe_runtime.spawn(async move {
                        let answer = match youtube::qualities(&url).await {
                            Ok(info) => json!({"type":"qualities","url":url,"info":info}),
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
                Ok(Action::Desktop { command, text }) => {
                    let _ = picker.send_event(Notice::Control(command, text));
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

    let mut tray = native::Tray::new(&window, events.create_proxy());
    let mut mini: Option<widget::Widget> = None;
    let mut updater = updates::Manager::default();
    let mut api = None;
    let mut api_requested = false;
    let mut installing_video_tools = false;
    let installed = setup::installed(&root);
    let isolated = std::env::var_os("AURA_DATA_DIR").is_some();
    let proxy = events.create_proxy();
    if installed && !isolated {
        let clock = events.create_proxy();
        runtime.spawn(async move {
            use tokio::time::{Duration, sleep};
            sleep(Duration::from_secs(5)).await;
            while clock
                .send_event(Notice::Control("scheduledCheck".into(), None))
                .is_ok()
            {
                sleep(Duration::from_secs(3600)).await;
            }
        });
    }
    let mut explained = false;
    let mut mica_applied = appearance::mica(
        &window,
        &web,
        settings.interface.material == appearance::Material::Mica,
    );
    events.run(move |event, target, flow| {
        let _hold = &lock;
        *flow = ControlFlow::Wait;
        let show = || {
            window.set_visible(true);
            window.set_minimized(false);
            window.set_focus();
        };
        let emit = |data: serde_json::Value| {
            let _ = web.evaluate_script(&format!("window.receive?.({data})"));
        };
        let status = |message: String| emit(json!({"type":"update","message":message}));
        let toggle = |shown| {
            let _ = sender.send(Action::Widget { shown });
        };
        let hide = |tray: &native::Tray, explained: &mut bool| {
            if tray.available {
                window.set_visible(false);
                if !*explained && settings.notifications && !isolated {
                    tray.message(
                        NAME,
                        "Downloads continue in the tray. Right-click the icon to exit.",
                        false,
                    );
                }
                *explained = true;
            }
        };
        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id != window.id() {
                    toggle(false);
                } else if settings.background && tray.available {
                    hide(&tray, &mut explained);
                } else {
                    let _ = sender.send(Action::Close);
                }
            }
            Event::UserEvent(Notice::Exit) => {
                tray.remove();
                if let Some(update) = updater.pending.take()
                    && let Err(e) = setup::replace(&root, update)
                {
                    report(e);
                }
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(Notice::Focus) => show(),
            Event::UserEvent(Notice::Shutdown) => {
                let result = std::env::var_os("SystemRoot")
                    .context("Windows system directory unavailable.")
                    .and_then(|root| {
                        use std::os::windows::process::CommandExt;
                        Ok(std::process::Command::new(
                            std::path::PathBuf::from(root).join("System32/shutdown.exe"),
                        )
                        .args(["/s", "/t", "0"])
                        .creation_flags(0x08000000)
                        .spawn()?)
                    });
                if let Err(error) = result {
                    emit(json!({"type":"error","message":format!("Could not schedule shutdown: {error}")}));
                }
            }
            Event::UserEvent(Notice::Finished(name, ok)) => {
                if settings.notifications && !isolated {
                    tray.message(
                        if ok {
                            "Download complete"
                        } else {
                            "Download failed"
                        },
                        &name,
                        !ok,
                    );
                }
            }
            Event::UserEvent(Notice::Update(result)) => {
                if let Some(message) = updater.finish(result, settings.updates) {
                    status(message);
                }
            }
            Event::UserEvent(Notice::Control(command, text)) => match command.as_str() {
                "show" => show(),
                "hide" => hide(&tray, &mut explained),
                "exit" => {
                    let _ = sender.send(Action::Close);
                }
                "add" => {
                    show();
                    emit(json!({"type":"openAdd","text":text}));
                }
                "trayMenu" => tray.menu(settings.widget),
                "restoreTray" => {
                    tray.restore();
                    if !tray.available {
                        show();
                    }
                }
                "widget" => toggle(!settings.widget),
                "hideWidget" => toggle(false),
                "move" => {
                    if let Some(m) = &mini {
                        let _ = m.window.drag_window();
                    }
                }
                "miniReady" => {
                    if let Some(m) = &mini {
                        m.render();
                    }
                }
                "pause" => {
                    let _ = sender.send(Action::Pause { id: None });
                }
                "resume" => {
                    let _ = sender.send(Action::Resume { id: None });
                }
                "clipboardChanged" => {
                    if settings.clipboard
                        && let Some(url) = tray.copied_link()
                    {
                        if settings.notifications
                            && !isolated
                            && (!window.is_visible() || window.is_minimized())
                        {
                            tray.message(NAME, "Copied a link. Open Aura to review it.", false);
                        }
                        emit(json!({"type":"clipboard","url":url}));
                    }
                }
                "testNotification" => {
                    let ok = tray.message(NAME, "Download notifications are ready.", false);
                    emit(json!({"type":"testNotification","ok":ok}));
                }
                "setupVideoTools" | "updateVideoTools" => {
                    let refresh = command == "updateVideoTools";
                    if !installing_video_tools && (refresh || !skip_video_tools) {
                        installing_video_tools = true;
                        let root = root.clone();
                        let proxy = proxy.clone();
                        emit(json!({"type":"videoTools","busy":true,"message":"Preparing video tools. You can keep using Aura."}));
                        runtime.spawn(async move {
                            let result = video_tools::install(&root, refresh).await;
                            let message = match result {
                                Ok(_) => "Video tools are ready.".into(),
                                Err(error) => format!("{error:#}"),
                            };
                            let _ = proxy.send_event(Notice::Data(json!({
                                "type":"videoTools", "busy":false, "message":message
                            })));
                        });
                    }
                }
                "settingsBackup" | "settingsRestore" => {
                    let sender = sender.clone();
                    let save = command == "settingsBackup";
                    std::thread::spawn(move || {
                        let dialog = rfd::FileDialog::new().add_filter("Aura settings", &["aurabackup"]);
                        let path = if save { dialog.set_file_name("Aura-settings.aurabackup").save_file() }
                            else { dialog.pick_file() };
                        if let Some(path) = path {
                            let action = if save { Action::Backup { path } } else { Action::Restore { path } };
                            let _ = sender.send(action);
                        }
                    });
                }
                "shareQr" => {
                    match text.as_deref().context("Choose a link.").and_then(control::qr) {
                        Ok(svg) => emit(json!({"type":"shareQr","image":base64::prelude::BASE64_STANDARD.encode(svg)})),
                        Err(error) => emit(json!({"type":"error","message":error.to_string()})),
                    }
                }
                "checkUpdates" | "scheduledCheck" => {
                    let manual = command == "checkUpdates";
                    if installed && (manual || settings.updates) {
                        if let Some(message) = updater.start(&root, manual, &runtime, proxy.clone())
                        {
                            status(message);
                        }
                    } else if manual {
                        status("Run the Windows installer to enable updates.".into());
                    }
                }
                _ => {}
            },
            Event::UserEvent(Notice::Data(mut data)) => {
                if data["type"] == "videoTools" {
                    installing_video_tools = false;
                }
                if data["type"] == "state"
                    && let Ok(next) =
                        serde_json::from_value::<model::Settings>(data["settings"].clone())
                {
                    if settings.dark != next.dark
                        || settings.interface.material != next.interface.material
                    {
                        window.set_theme(theme(
                            next.dark || next.interface.material == appearance::Material::Oled,
                        ));
                    }
                    if settings.updates && !next.updates {
                        updater.disable();
                        status("Automatic updates disabled.".into());
                    }
                    if settings.interface.material != next.interface.material {
                        mica_applied = appearance::mica(
                            &window,
                            &web,
                            next.interface.material == appearance::Material::Mica,
                        );
                    }
                    settings = next;
                    if settings.local_api != api_requested {
                        api_requested = settings.local_api;
                        if api_requested {
                            match control::Server::start(&root, sender.clone(), &runtime) {
                                Ok(server) => api = Some(server),
                                Err(error) => emit(json!({"type":"error","message":format!("Local API: {error:#}")})),
                            }
                        } else {
                            api = None;
                        }
                    }
                    data["apiPath"] = json!(api.as_ref().map(|_| root.join("api.json")));
                    data["portable"] = json!(browser::portable());
                    data["micaApplied"] = json!(mica_applied);
                    data["trayAvailable"] = json!(tray.available);
                    data["installed"] = json!(installed);
                    data["welcome"] = json!(std::mem::take(&mut welcome));
                    data["clipboardReady"] = json!(tray.monitor(settings.clipboard));
                    if settings.widget && mini.is_none() {
                        match widget::Widget::new(target, &mut context, proxy.clone()) {
                            Ok(m) => mini = Some(m),
                            Err(e) => {
                                toggle(false);
                                emit(json!({"type":"error","message":e.to_string()}));
                            }
                        }
                    } else if !settings.widget {
                        mini = None;
                    }
                    if let Some(m) = &mut mini {
                        m.update(&data);
                    }
                }
                emit(data);
            }
            _ => {}
        }
    });
}
