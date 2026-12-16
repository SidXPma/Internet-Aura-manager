use crate::{NAME, model::parse_url, queue::Event};
use std::{cell::RefCell, mem::size_of, ptr};
use tao::{event_loop::EventLoopProxy, platform::windows::WindowExtWindows, window::Window};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const ICON_EVENT: u32 = WM_APP + 71;
thread_local! {
    static DISPATCH:RefCell<Option<EventLoopProxy<Event>>>= const { RefCell::new(None) };
}

fn signal(command: &str) {
    DISPATCH.with(|p| {
        if let Some(tx) = p.borrow().as_ref() {
            let _ = tx.send_event(Event::Control(command.into(), None));
        }
    });
}

unsafe extern "system" fn handler(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    taskbar: usize,
) -> LRESULT {
    if msg != 0 && msg as usize == taskbar {
        signal("restoreTray");
    }
    if msg == WM_CLIPBOARDUPDATE {
        signal("clipboardChanged");
    }
    if msg == ICON_EVENT && w == 1 {
        match l as u32 {
            WM_LBUTTONUP | NIN_BALLOONUSERCLICK | NIN_KEYSELECT | NIN_SELECT => signal("show"),
            WM_RBUTTONUP | WM_CONTEXTMENU => signal("trayMenu"),
            _ => {}
        }
        return 0;
    }
    // SAFETY: this is a subclass callback and all other messages pass through unchanged.
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

fn fill(buffer: &mut [u16], s: &str) {
    for (slot, c) in buffer.iter_mut().zip(s.encode_utf16()) {
        *slot = c;
    }
    if let Some(end) = buffer.last_mut() {
        *end = 0;
    }
}

pub struct Tray {
    hwnd: HWND,
    hooked: bool,
    pub available: bool,
    listening: bool,
}
impl Tray {
    pub fn new(window: &Window, proxy: EventLoopProxy<Event>) -> Self {
        let hwnd = window.hwnd() as HWND;
        DISPATCH.with(|p| *p.borrow_mut() = Some(proxy));
        // SAFETY: Tao owns this window on the current thread. The subclass
        // stores only the registered message number, never a Rust pointer.
        let hooked = unsafe {
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            SetWindowSubclass(hwnd, Some(handler), 1, taskbar as usize) != 0
        };
        let mut tray = Self {
            hwnd,
            hooked,
            available: false,
            listening: false,
        };
        tray.restore();
        tray
    }
    fn info(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }
    pub fn restore(&mut self) {
        if !self.hooked {
            return;
        }
        let mut data = self.info();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = ICON_EVENT;
        fill(&mut data.szTip, NAME);
        // SAFETY: resource 1 is the shared application icon embedded in build.rs.
        unsafe {
            data.hIcon = LoadIconW(GetModuleHandleW(ptr::null()), ptr::without_provenance(1));
            self.available =
                Shell_NotifyIconW(NIM_ADD, &data) != 0 || Shell_NotifyIconW(NIM_MODIFY, &data) != 0;
        }
    }
    pub fn message(&self, title: &str, body: &str, error: bool) -> bool {
        if !self.available {
            return false;
        }
        let mut data = self.info();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = if error { NIIF_WARNING } else { NIIF_INFO };
        fill(&mut data.szInfoTitle, title);
        fill(&mut data.szInfo, body);
        // SAFETY: Windows copies the bounded UTF-16 strings synchronously.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
    }
    pub fn menu(&self, widget: bool) {
        // SAFETY: native menu and all labels live through the modal call.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            AppendMenuW(menu, MF_STRING, 1, w!("Open Internet Aura Manager"));
            AppendMenuW(menu, MF_STRING, 2, w!("Add download…"));
            AppendMenuW(
                menu,
                MF_STRING | if widget { MF_CHECKED } else { 0 },
                3,
                w!("Floating widget"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            AppendMenuW(menu, MF_STRING, 4, w!("Pause all"));
            AppendMenuW(menu, MF_STRING, 5, w!("Resume all"));
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            AppendMenuW(menu, MF_STRING, 6, w!("Exit"));
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            SetForegroundWindow(self.hwnd);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                self.hwnd,
                ptr::null(),
            );
            DestroyMenu(menu);
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            match choice {
                1 => signal("show"),
                2 => signal("add"),
                3 => signal("widget"),
                4 => signal("pause"),
                5 => signal("resume"),
                6 => signal("exit"),
                _ => {}
            }
        }
    }
    pub fn monitor(&mut self, on: bool) -> bool {
        if self.hooked && self.listening != on {
            // SAFETY: the listener is scoped to the application's main HWND.
            unsafe {
                if on {
                    self.listening = AddClipboardFormatListener(self.hwnd) != 0;
                } else {
                    RemoveClipboardFormatListener(self.hwnd);
                    self.listening = false;
                }
            }
        }
        self.listening == on
    }
    pub fn copied_link(&self) -> Option<String> {
        if !self.listening {
            return None;
        }
        // SAFETY: only plain text is read. The memory remains locked while
        // copying and belongs to the clipboard. No data is written or logged.
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return None;
            }
            let handle = GetClipboardData(13); // CF_UNICODETEXT
            let mut result = None;
            if !handle.is_null() {
                let count = GlobalSize(handle) / 2;
                if (1..=8193).contains(&count) {
                    let text = GlobalLock(handle) as *const u16;
                    if !text.is_null() {
                        let input = std::slice::from_raw_parts(text, count);
                        let end = input.iter().position(|ch| *ch == 0).unwrap_or(count);
                        result = String::from_utf16(&input[..end])
                            .ok()
                            .and_then(|s| single_link(&s));
                        GlobalUnlock(handle);
                    }
                }
            }
            CloseClipboard();
            result
        }
    }
    pub fn remove(&mut self) {
        self.monitor(false);
        if self.hooked {
            // SAFETY: called before the main window is destroyed.
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.info());
                RemoveWindowSubclass(self.hwnd, Some(handler), 1);
            }
            self.available = false;
            self.hooked = false;
            DISPATCH.with(|p| p.borrow_mut().take());
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

fn single_link(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > 8192 || !text.contains("://") || text.contains(char::is_whitespace) {
        return None;
    }
    parse_url(text).ok().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_accepts_one_plain_link_only() {
        assert_eq!(
            single_link(" https://example.com/file.zip\n").as_deref(),
            Some("https://example.com/file.zip")
        );
        for invalid in [
            "text https://example.com",
            "file:///C:/Downloads",
            "https://one.org\nhttps://two.org",
            "https://a:b@example.org",
            "javascript:alert(1)",
        ] {
            assert_eq!(single_link(invalid), None);
        }
    }
}
