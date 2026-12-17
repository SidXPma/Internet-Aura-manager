use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use tao::{platform::windows::WindowExtWindows, window::Window};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::UI::Controls::MARGINS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    #[default]
    Solid,
    Glass,
    Mica,
    Oled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub material: Material,
    pub accent: String,
    pub compact: bool,
    pub dashboard: bool,
    pub show_active: bool,
    pub show_transferred: bool,
    pub show_completed: bool,
    pub language: String,
    pub shortcuts: [String; 4],
}
impl Default for Options {
    fn default() -> Self {
        Self {
            material: Material::Solid,
            accent: "#6552dd".into(),
            compact: false,
            dashboard: false,
            show_active: true,
            show_transferred: true,
            show_completed: true,
            language: "en".into(),
            shortcuts: [
                "Ctrl+N".into(),
                "Ctrl+F".into(),
                "Ctrl+K".into(),
                "Ctrl+Shift+S".into(),
            ],
        }
    }
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.accent.starts_with('#')
                && self.accent.len() == 7
                && self.accent[1..].bytes().all(|c| c.is_ascii_hexdigit()),
            "Choose a six-digit accent color."
        );
        ensure!(
            matches!(self.language.as_str(), "en" | "es"),
            "Choose English or Spanish."
        );
        let mut selected = std::collections::HashSet::new();
        for shortcut in &self.shortcuts {
            let valid = matches!(shortcut.as_str(), "Ctrl+N" | "Ctrl+F" | "Ctrl+K")
                || shortcut.strip_prefix("Ctrl+Shift+").is_some_and(|key| {
                    key.len() == 1 && key.bytes().all(|b| b.is_ascii_uppercase())
                });
            ensure!(
                valid && selected.insert(shortcut),
                "Use distinct keyboard shortcuts."
            );
        }
        Ok(())
    }
}

pub fn mica(window: &Window, web: &wry::WebView, enabled: bool) -> bool {
    let hwnd = window.hwnd() as _;
    let backdrop = if enabled {
        DWMSBT_MAINWINDOW
    } else {
        DWMSBT_NONE
    };
    let margin = if enabled { -1 } else { 0 };
    let margins = MARGINS {
        cxLeftWidth: margin,
        cxRightWidth: margin,
        cyTopHeight: margin,
        cyBottomHeight: margin,
    };
    // SAFETY: Tao owns this HWND and the attribute value and margin structure
    // remain valid for the duration of the native calls.
    let applied = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&backdrop as *const i32).cast(),
            std::mem::size_of_val(&backdrop) as u32,
        ) >= 0
            && DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0
    };
    let transparent = enabled && applied;
    web.set_background_color(if transparent {
        (0, 0, 0, 0)
    } else {
        (18, 20, 29, 255)
    })
    .is_ok()
        && transparent
}
