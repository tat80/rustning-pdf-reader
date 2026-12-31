use eframe::egui;

pub const SWAP_VERT: &str = "\u{e8d5}";
pub const SWAP_HORIZ: &str = "\u{e8d4}";
pub const ARROW_UPWARD: &str = "\u{e5d8}";
pub const ARROW_DOWNWARD: &str = "\u{e5db}";
pub const ARROW_FORWARD: &str = "\u{e5c8}";
pub const ARROW_BACK: &str = "\u{e5c4}";
pub const CHEVRON_LEFT: &str = "\u{e5cb}";
pub const CHEVRON_RIGHT: &str = "\u{e5cc}";
pub const FIT_SCREEN: &str = "\u{ea10}";
pub const FIT_WIDTH: &str = "\u{f779}";
pub const VIEW_REAL_SIZE: &str = "\u{f4c2}";
pub const ROTATE_CW: &str = "\u{eaab}";
pub const PRINT: &str = "\u{e8ad}";
#[cfg(target_os = "android")]
pub const SHARE: &str = "\u{e80d}";
#[cfg(not(target_os = "android"))]
pub const TEXT_SELECT: &str = "\u{f735}";
#[cfg(not(target_os = "android"))]
pub const FULLSCREEN: &str = "\u{e5d0}";
#[cfg(not(target_os = "android"))]
pub const FULLSCREEN_EXIT: &str = "\u{e5d1}";

pub fn font_family() -> egui::FontFamily {
    egui::FontFamily::Name("material-icons".into())
}
