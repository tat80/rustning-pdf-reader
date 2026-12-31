#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::PathBuf;

use eframe::egui;

use rustning_pdf_reader_core::{PdfReaderApp, configure_japanese_fonts, is_pdf_path};

/// The app icon (same artwork as the Android launcher icon), embedded
/// from the PNG the icon generator writes next to the Android mipmaps.
fn app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/app_icon.png");
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

// ---------------------------------------------------------------------------
// Window size memory (desktop only)
//
// The last window size is kept in `window_size.txt` next to the app's
// settings.txt and restored on the next launch. At startup the restored
// size is clamped so the whole window (frame included) fits the usable
// area at the position the OS opened it at - the saved size may come
// from a larger display, and a window opened away from the corner would
// otherwise hang off the far edges. On Windows the usable area is the
// monitor's work area, which excludes the taskbar; with an auto-hiding
// taskbar Windows reports (almost) the full monitor there, so both
// taskbar styles are handled by the same code path.

const MIN_WINDOW_WIDTH: f32 = 320.0;
const MIN_WINDOW_HEIGHT: f32 = 240.0;

fn window_size_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"));
    base.map(|dir| dir.join("rustning-pdf-reader").join("window_size.txt"))
}

fn load_saved_window_size() -> Option<egui::Vec2> {
    let path = window_size_path()?;
    let text = std::fs::read_to_string(&path).ok().or_else(|| {
        // Pre-rename directory fallback, like settings and session.
        let legacy = path
            .parent()?
            .parent()?
            .join("rust-flash-pdf-reader")
            .join("window_size.txt");
        std::fs::read_to_string(legacy).ok()
    })?;
    let (width, height) = text.trim().split_once('x')?;
    let width: f32 = width.parse().ok()?;
    let height: f32 = height.parse().ok()?;
    let size = egui::vec2(width, height);
    (size.x.is_finite()
        && size.y.is_finite()
        && size.x >= MIN_WINDOW_WIDTH
        && size.y >= MIN_WINDOW_HEIGHT)
        .then_some(size)
}

fn save_window_size(size: egui::Vec2) {
    let Some(path) = window_size_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, format!("{:.0}x{:.0}", size.x, size.y));
}

/// Largest inner (client-area) size that keeps the whole window -
/// frame included - inside `area`, given the window's outer top-left is
/// at `outer_min` and the frame takes `decorations` points (outer size
/// minus inner size). The minimum size wins over the area: a window
/// opened mostly off-screen cannot be shrunk into view, only kept
/// usable.
fn clamped_inner_size_in_area(
    size: egui::Vec2,
    area: egui::Rect,
    outer_min: egui::Pos2,
    decorations: egui::Vec2,
) -> egui::Vec2 {
    let room = area.max - outer_min;
    let max_inner = egui::vec2(
        (room.x - decorations.x).max(MIN_WINDOW_WIDTH),
        (room.y - decorations.y).max(MIN_WINDOW_HEIGHT),
    );
    egui::vec2(size.x.min(max_inner.x), size.y.min(max_inner.y))
}

/// The area the restored window must fit into, in egui points. On
/// Windows this is the work area of the monitor the window opened on
/// (see `windows_work_area`); elsewhere the monitor itself, measured
/// from its top-left.
fn usable_area(ctx: &egui::Context, outer: egui::Rect, monitor: egui::Vec2) -> egui::Rect {
    #[cfg(target_os = "windows")]
    if let Some(work) = windows_work_area(ctx, outer) {
        return work;
    }
    let _ = (ctx, outer);
    egui::Rect::from_min_size(egui::Pos2::ZERO, monitor)
}

/// Work area (the part of the monitor not covered by the taskbar) of
/// the monitor containing the centre of `outer`, in egui points. The
/// Win32 values are physical pixels in virtual-screen coordinates;
/// egui points are the same coordinates divided by the scale factor.
/// An auto-hiding taskbar reserves only a couple of pixels, so the
/// reported work area is then (almost) the full monitor - no special
/// case is needed for it.
#[cfg(target_os = "windows")]
fn windows_work_area(ctx: &egui::Context, outer: egui::Rect) -> Option<egui::Rect> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        monitor: WinRect,
        work: WinRect,
        flags: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WinPoint {
        x: i32,
        y: i32,
    }
    unsafe extern "system" {
        fn MonitorFromPoint(point: WinPoint, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    }
    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    let ppp = ctx.pixels_per_point();
    if !(ppp > 0.0) {
        return None;
    }
    let centre = outer.center();
    let point = WinPoint {
        x: (centre.x * ppp).round() as i32,
        y: (centre.y * ppp).round() as i32,
    };
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    if monitor == 0 {
        return None;
    }
    let empty = WinRect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut info = MonitorInfo {
        size: std::mem::size_of::<MonitorInfo>() as u32,
        monitor: empty,
        work: empty,
        flags: 0,
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let work = info.work;
    Some(egui::Rect::from_min_max(
        egui::pos2(work.left as f32 / ppp, work.top as f32 / ppp),
        egui::pos2(work.right as f32 / ppp, work.bottom as f32 / ppp),
    ))
}

/// Wraps the reader app to remember the window size: tracks the current
/// inner size while the app runs (ignoring minimized/maximized states)
/// and writes it out on exit; on the first frames it clamps the restored
/// size to the monitor.
struct DesktopApp {
    inner: PdfReaderApp,
    last_size: Option<egui::Vec2>,
    clamp_attempts: u8,
}

impl DesktopApp {
    /// One startup-clamp try; returns true once it could be decided
    /// (monitor size known), false while viewport info is incomplete.
    fn clamp_to_monitor(&mut self, ctx: &egui::Context) -> bool {
        let viewport = ctx.input(|input| input.viewport().clone());
        let (Some(monitor), Some(inner), Some(outer)) = (
            viewport.monitor_size,
            viewport.inner_rect,
            viewport.outer_rect,
        ) else {
            return false;
        };
        let area = usable_area(ctx, outer, monitor);
        let decorations = outer.size() - inner.size();
        let clamped = clamped_inner_size_in_area(inner.size(), area, outer.min, decorations);
        if (clamped - inner.size()).abs().max_elem() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(clamped));
        }
        true
    }

    fn track_window_size(&mut self, ctx: &egui::Context) {
        let viewport = ctx.input(|input| input.viewport().clone());
        if viewport.minimized == Some(true)
            || viewport.maximized == Some(true)
            || viewport.fullscreen == Some(true)
        {
            return;
        }
        if let Some(inner) = viewport.inner_rect {
            let size = inner.size();
            if size.x >= MIN_WINDOW_WIDTH && size.y >= MIN_WINDOW_HEIGHT {
                self.last_size = Some(size);
            }
        }
    }
}

impl eframe::App for DesktopApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // F11 toggles fullscreen. The app always starts windowed (see
        // the viewport builder in `main`).
        let fullscreen = ctx.input(|input| input.viewport().fullscreen) == Some(true);
        if ctx.input(|input| input.key_pressed(egui::Key::F11)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        } else if fullscreen && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        if self.clamp_attempts < 10 {
            self.clamp_attempts += 1;
            if self.clamp_to_monitor(ctx) {
                self.clamp_attempts = 10;
            }
        }
        self.track_window_size(ctx);
        self.inner.logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.inner.ui(ui, frame);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(size) = self.last_size {
            save_window_size(size);
        }
        self.inner.on_exit(gl);
    }
}

fn main() -> eframe::Result {
    let initial_size = load_saved_window_size().unwrap_or(egui::vec2(960.0, 720.0));
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size(initial_size)
        .with_min_inner_size(egui::vec2(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT))
        .with_title("Rustning PDF Reader")
        .with_fullscreen(false)
        .with_drag_and_drop(true);
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    // Every PDF argument opens, in argument order, as one document set.
    let startup_paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| is_pdf_path(path))
        .collect();

    eframe::run_native(
        "Rustning PDF Reader",
        options,
        Box::new(move |cc| {
            configure_japanese_fonts(&cc.egui_ctx);
            cc.egui_ctx
                .options_mut(|options| options.input_options.line_scroll_speed *= 3.6);
            let mut app = PdfReaderApp::default();
            app.set_repaint_context(cc.egui_ctx.clone());
            // Desktop launches never restore a session: restoration is
            // only for recovering from Android killing the process.
            if !startup_paths.is_empty() {
                app.open_set(startup_paths, false);
            }
            Ok(Box::new(DesktopApp {
                inner: app,
                last_size: None,
                clamp_attempts: 0,
            }))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_keeps_sizes_that_fit() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let clamped = clamped_inner_size_in_area(
            egui::vec2(960.0, 720.0),
            area,
            egui::Pos2::ZERO,
            egui::vec2(16.0, 40.0),
        );
        assert_eq!(clamped, egui::vec2(960.0, 720.0));
    }

    #[test]
    fn clamp_shrinks_to_the_monitor_minus_the_frame() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let clamped = clamped_inner_size_in_area(
            egui::vec2(2400.0, 1400.0),
            area,
            egui::Pos2::ZERO,
            egui::vec2(16.0, 40.0),
        );
        assert_eq!(clamped, egui::vec2(1904.0, 1040.0));
    }

    #[test]
    fn clamp_accounts_for_the_window_position() {
        // Opened at (100, 50) on a 1920x1080 monitor, a 1900x1000 window
        // would hang off the right and bottom edges; it shrinks by the
        // offset instead of moving.
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let clamped = clamped_inner_size_in_area(
            egui::vec2(1900.0, 1000.0),
            area,
            egui::pos2(100.0, 50.0),
            egui::vec2(16.0, 40.0),
        );
        assert_eq!(clamped, egui::vec2(1804.0, 990.0));
    }

    #[test]
    fn clamp_respects_a_work_area_shorter_than_the_monitor() {
        // A bottom taskbar takes 40 points: the work area ends at 1040.
        let area = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1920.0, 1040.0));
        let clamped = clamped_inner_size_in_area(
            egui::vec2(1920.0, 1080.0),
            area,
            egui::Pos2::ZERO,
            egui::vec2(16.0, 40.0),
        );
        assert_eq!(clamped, egui::vec2(1904.0, 1000.0));
    }

    #[test]
    fn clamp_never_goes_below_the_minimum() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0));
        let clamped = clamped_inner_size_in_area(
            egui::vec2(900.0, 700.0),
            area,
            egui::Pos2::ZERO,
            egui::vec2(16.0, 40.0),
        );
        assert_eq!(clamped, egui::vec2(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT));
    }
}
