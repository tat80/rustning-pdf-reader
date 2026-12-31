use std::fs;
use std::io;
use std::path::PathBuf;
#[cfg(target_os = "android")]
use std::sync::OnceLock;

use eframe::egui::ThemePreference;

use crate::config::i18n::Language;
use crate::rendering::cache::{
    DEFAULT_COMPRESSED_CACHE_MB, DEFAULT_GPU_WORK_MEMORY_MB, MIN_COMPRESSED_CACHE_MB,
    MIN_GPU_WORK_MEMORY_MB, max_gpu_work_memory_mb,
};

const MB: usize = 1024 * 1024;

/// Scale of the whole toolbar (buttons, text fields and the slider). Small is the original size; the others scale it up for touch use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarIconSize {
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl ToolbarIconSize {
    pub(crate) const ALL: [ToolbarIconSize; 4] = [
        ToolbarIconSize::Small,
        ToolbarIconSize::Medium,
        ToolbarIconSize::Large,
        ToolbarIconSize::ExtraLarge,
    ];

    /// Multiplier on the toolbar's style metrics (see `scaled_toolbar_style`). Small is 1.0, the size used before this setting.
    pub(crate) fn scale(self) -> f32 {
        match self {
            ToolbarIconSize::Small => 1.0,
            ToolbarIconSize::Medium => 1.3,
            ToolbarIconSize::Large => 1.6,
            ToolbarIconSize::ExtraLarge => 2.0,
        }
    }

    fn to_text(self) -> &'static str {
        match self {
            ToolbarIconSize::Small => "small",
            ToolbarIconSize::Medium => "medium",
            ToolbarIconSize::Large => "large",
            ToolbarIconSize::ExtraLarge => "extra_large",
        }
    }

    fn from_text(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.to_text() == text)
    }
}

/// The device's physical core count, or `None` when it cannot be determined
/// (`num_cpus` reports 0 then).
pub(crate) fn physical_cores() -> Option<usize> {
    match num_cpus::get_physical() {
        0 => None,
        cores => Some(cores),
    }
}

/// The recommended render thread count for a device with `cores` physical cores:
/// half of them, at least 2. Each render thread keeps its own parsed document and
/// hayro `RenderCache`, so more threads also mean proportionally more memory held
/// by the pool; half the cores balances parallelism against that per-thread cost.
fn recommended_for(cores: usize) -> usize {
    (cores / 2).max(2)
}

/// The recommended render thread count on this device, or `None` when the core
/// count is unknown (the settings dialog shows it as unknown then).
pub(crate) fn recommended_render_threads() -> Option<usize> {
    physical_cores().map(recommended_for)
}

/// The `render_threads` default: the recommended count, or 4 when unknown.
pub(crate) fn default_render_threads() -> usize {
    recommended_render_threads().unwrap_or(4)
}

/// Largest thread count the setting accepts.
pub(crate) const MAX_RENDER_THREADS: usize = 1024;

/// Resolves a legacy word value of `render_threads` (the setting was a choice
/// briefly) to a count on this device.
fn legacy_render_threads(text: &str) -> Option<usize> {
    match text {
        // `full` meant every physical core when it was stored; keep that meaning.
        "full" => Some(physical_cores().unwrap_or(4)),
        "half" => Some(recommended_render_threads().unwrap_or(4)),
        "four" => Some(4),
        "two" => Some(2),
        _ => None,
    }
}

/// Recommended prefetch basis percent for this device. The basis is
/// the area of the base image (the compressed-cache page) relative to
/// rendering at 100% true size. On Android the true-size base grew
/// with the display density (about 160 pt/inch against the old 96
/// convention), making cached pages larger and slower to handle, so
/// the recommendation scales the area back to the 96 convention:
/// (96 / density)^2. Without a device report it is 30%. Desktop keeps
/// 100%.
pub(crate) fn recommended_prefetch_basis_percent() -> usize {
    #[cfg(target_os = "android")]
    {
        match crate::platform::display_dpi::device_points_per_inch() {
            Some(density) => {
                let ratio = crate::platform::display_dpi::DEFAULT_POINTS_PER_INCH / density;
                ((ratio * ratio * 100.0).round() as usize).clamp(5, 100)
            }
            None => 30,
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        100
    }
}

/// App settings stored in `settings.txt`, one `key=value` line each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AppSettings {
    /// The GPU work memory store (ワークGPUメモリ): cap on the GPU texture cache (MB).
    pub(crate) gpu_work_memory_mb: usize,
    pub(crate) compressed_cache_mb: usize,
    pub(crate) theme: ThemePreference,
    /// Disables the hybrid page compression: every page is stored with lossless LZ4.
    pub(crate) force_lz4: bool,
    pub(crate) language: Language,
    /// Toolbar slides away while reading forward. Off keeps the toolbar in the layout at all times.
    pub(crate) toolbar_autohide: bool,
    /// Flips horizontal scrolling to left to right. Off keeps the right-to-left page order.
    pub(crate) reverse_horizontal: bool,
    /// Flicks turn whole pages while a page fits the view in the
    /// scroll direction.
    pub(crate) page_snap_scroll: bool,
    /// Shows the developer overlay (stats panel and codec labels). Only read in builds with the `debug` feature.
    pub(crate) memory_overlay: bool,
    /// Size of the toolbar's icon buttons.
    pub(crate) toolbar_icon_size: ToolbarIconSize,
    /// How many render threads the pool runs.
    pub(crate) render_threads: usize,
    /// Display density in points per inch. `None` until first launch
    /// stores the device estimate (see `display_dpi`).
    pub(crate) display_dpi: Option<f32>,
    /// True-size percent a double tap/click zooms in to.
    pub(crate) double_tap_zoom_percent: usize,
    /// Keep the main-axis scroll bar always visible (solid, taking space).
    pub(crate) always_show_scrollbar: bool,
    /// Prefetch basis percent: base-image area relative to 100% true
    /// size (see `recommended_prefetch_basis_percent`). `None` until
    /// first launch stores the recommendation.
    pub(crate) prefetch_basis_percent: Option<usize>,
}

/// Default double-tap zoom percent: true size on Android, where the
/// density estimate already makes 100% physically readable; 150% on
/// desktop.
fn default_double_tap_zoom_percent() -> usize {
    if cfg!(target_os = "android") {
        100
    } else {
        150
    }
}

impl AppSettings {
    pub(crate) fn defaults(memory_bytes: usize) -> Self {
        Self {
            gpu_work_memory_mb: DEFAULT_GPU_WORK_MEMORY_MB,
            compressed_cache_mb: DEFAULT_COMPRESSED_CACHE_MB,
            theme: ThemePreference::System,
            force_lz4: false,
            language: Language::from_system(),
            toolbar_autohide: true,
            reverse_horizontal: false,
            page_snap_scroll: false,
            memory_overlay: false,
            toolbar_icon_size: ToolbarIconSize::Medium,
            render_threads: default_render_threads(),
            display_dpi: None,
            double_tap_zoom_percent: default_double_tap_zoom_percent(),
            always_show_scrollbar: false,
            prefetch_basis_percent: None,
        }
        .clamped(memory_bytes)
    }

    /// Keeps both stores within half of physical memory, lowering the GPU work memory first.
    pub(crate) fn clamped(self, memory_bytes: usize) -> Self {
        let compressed_cache_mb = self.compressed_cache_mb.clamp(
            MIN_COMPRESSED_CACHE_MB,
            compressed_max_mb(memory_bytes, MIN_GPU_WORK_MEMORY_MB),
        );
        let texture_max = gpu_work_memory_max_mb(memory_bytes, compressed_cache_mb);
        Self {
            gpu_work_memory_mb: self
                .gpu_work_memory_mb
                .clamp(MIN_GPU_WORK_MEMORY_MB, texture_max),
            compressed_cache_mb,
            theme: self.theme,
            force_lz4: self.force_lz4,
            language: self.language,
            toolbar_autohide: self.toolbar_autohide,
            reverse_horizontal: self.reverse_horizontal,
            page_snap_scroll: self.page_snap_scroll,
            memory_overlay: self.memory_overlay,
            toolbar_icon_size: self.toolbar_icon_size,
            render_threads: self.render_threads.clamp(2, MAX_RENDER_THREADS),
            display_dpi: self
                .display_dpi
                .map(crate::platform::display_dpi::clamp_points_per_inch),
            double_tap_zoom_percent: self.double_tap_zoom_percent.clamp(20, 500),
            always_show_scrollbar: self.always_show_scrollbar,
            prefetch_basis_percent: self
                .prefetch_basis_percent
                .map(|percent| percent.clamp(5, 400)),
        }
    }

    fn to_text(self) -> String {
        let mut text = format!(
            "gpu_work_memory_mb={}\ncompressed_cache_mb={}\ntheme={}\nforce_lz4={}\nlanguage={}\ntoolbar_autohide={}\nreverse_horizontal={}\npage_snap_scroll={}\ndebug_mode={}\ntoolbar_icon_size={}\nrender_threads={}\n",
            self.gpu_work_memory_mb,
            self.compressed_cache_mb,
            theme_to_text(self.theme),
            self.force_lz4,
            self.language.to_text(),
            self.toolbar_autohide,
            self.reverse_horizontal,
            self.page_snap_scroll,
            self.memory_overlay,
            self.toolbar_icon_size.to_text(),
            self.render_threads,
        );
        // Written only once set, so a settings file from before the
        // density existed still counts as a first launch for it.
        if let Some(display_dpi) = self.display_dpi {
            text.push_str(&format!("display_dpi={display_dpi}\n"));
        }
        text.push_str(&format!(
            "double_tap_zoom_percent={}\n",
            self.double_tap_zoom_percent
        ));
        text.push_str(&format!(
            "always_show_scrollbar={}\n",
            self.always_show_scrollbar
        ));
        if let Some(prefetch_basis_percent) = self.prefetch_basis_percent {
            text.push_str(&format!(
                "prefetch_basis_percent={prefetch_basis_percent}\n"
            ));
        }
        text
    }

    #[cfg(test)]
    fn from_text(text: &str, memory_bytes: usize) -> Self {
        Self::parse(text, memory_bytes).clamped(memory_bytes)
    }

    /// Unknown or unparsable lines are skipped, so a corrupt file yields defaults.
    /// `memory_bytes` is only used to migrate the legacy percent-based compressed
    /// cache size to MB, at the same effective size on this device.
    fn parse(text: &str, memory_bytes: usize) -> Self {
        let mut legacy_percent: Option<f32> = None;
        let mut explicit_mb = false;
        let mut settings = Self {
            gpu_work_memory_mb: DEFAULT_GPU_WORK_MEMORY_MB,
            compressed_cache_mb: DEFAULT_COMPRESSED_CACHE_MB,
            theme: ThemePreference::System,
            force_lz4: false,
            language: Language::from_system(),
            toolbar_autohide: true,
            reverse_horizontal: false,
            page_snap_scroll: false,
            memory_overlay: false,
            toolbar_icon_size: ToolbarIconSize::Medium,
            render_threads: default_render_threads(),
            display_dpi: None,
            double_tap_zoom_percent: default_double_tap_zoom_percent(),
            always_show_scrollbar: false,
            prefetch_basis_percent: None,
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if key == "force_lz4" {
                settings.force_lz4 = value == "true";
                continue;
            }
            if key == "theme" {
                if let Some(theme) = theme_from_text(value) {
                    settings.theme = theme;
                }
                continue;
            }
            if key == "toolbar_autohide" {
                match value {
                    "true" => settings.toolbar_autohide = true,
                    "false" => settings.toolbar_autohide = false,
                    _ => {}
                }
                continue;
            }
            if key == "debug_mode" {
                match value {
                    "true" => settings.memory_overlay = true,
                    "false" => settings.memory_overlay = false,
                    _ => {}
                }
                continue;
            }
            if key == "toolbar_icon_size" {
                if let Some(size) = ToolbarIconSize::from_text(value) {
                    settings.toolbar_icon_size = size;
                }
                continue;
            }
            if key == "render_threads" {
                if let Ok(count) = value.parse::<usize>() {
                    settings.render_threads = count;
                } else if let Some(count) = legacy_render_threads(value) {
                    settings.render_threads = count;
                }
                continue;
            }
            if key == "reverse_horizontal" {
                settings.reverse_horizontal = value == "true";
                continue;
            }
            if key == "page_snap_scroll" {
                settings.page_snap_scroll = value == "true";
                continue;
            }
            if key == "always_show_scrollbar" {
                match value {
                    "true" => settings.always_show_scrollbar = true,
                    "false" => settings.always_show_scrollbar = false,
                    _ => {}
                }
                continue;
            }
            if key == "display_dpi" {
                if let Ok(value) = value.parse::<f32>()
                    && value.is_finite()
                {
                    settings.display_dpi = Some(value);
                }
                continue;
            }
            if key == "double_tap_zoom_percent" {
                if let Ok(value) = value.parse::<usize>() {
                    settings.double_tap_zoom_percent = value;
                }
                continue;
            }
            if key == "prefetch_basis_percent" {
                if let Ok(value) = value.parse::<usize>() {
                    settings.prefetch_basis_percent = Some(value);
                }
                continue;
            }
            if key == "language" {
                if let Some(language) = Language::from_text(value) {
                    settings.language = language;
                }
                continue;
            }
            if key == "compressed_cache_percent" {
                if let Ok(value) = value.parse::<f32>()
                    && value.is_finite()
                {
                    legacy_percent = Some(value);
                }
                continue;
            }
            let Ok(value) = value.parse::<usize>() else {
                continue;
            };
            match key {
                "gpu_work_memory_mb" => settings.gpu_work_memory_mb = value,
                // Legacy key names from before the stores were renamed to match the
                // settings dialog; existing settings files still carry them.
                "texture_cache_limit_mb" => settings.gpu_work_memory_mb = value,
                "compressed_cache_mb" => {
                    settings.compressed_cache_mb = value;
                    explicit_mb = true;
                }
                _ => {}
            }
        }
        // An explicit MB value wins over the legacy percent wherever it appears;
        // the percent only fills in when no MB value was saved.
        if !explicit_mb && let Some(percent) = legacy_percent {
            settings.compressed_cache_mb = compressed_mb(memory_bytes, percent);
        }
        settings
    }
}

fn theme_to_text(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    }
}

fn theme_from_text(text: &str) -> Option<ThemePreference> {
    match text {
        "system" => Some(ThemePreference::System),
        "light" => Some(ThemePreference::Light),
        "dark" => Some(ThemePreference::Dark),
        _ => None,
    }
}

#[cfg(target_os = "android")]
static ANDROID_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Must be called once at startup, before settings are loaded.
#[cfg(target_os = "android")]
pub(crate) fn set_android_data_dir(dir: PathBuf) {
    let _ = ANDROID_DATA_DIR.set(dir);
}

/// The Android app's internal data directory, once set at startup. `None` on other platforms.
pub(crate) fn android_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        ANDROID_DATA_DIR.get().cloned()
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

fn budget_mb(memory_bytes: usize) -> usize {
    memory_bytes / 2 / MB
}

/// The MB size a legacy percent setting stood for on this device (10 MB floor included).
/// Only used to migrate old settings files to `compressed_cache_mb`.
fn compressed_mb(memory_bytes: usize, percent: f32) -> usize {
    let bytes = (memory_bytes as f64 * percent as f64 / 100.0) as usize;
    bytes.max(MIN_COMPRESSED_CACHE_MB * MB) / MB
}

/// Largest GPU work memory (MB) that keeps both stores within budget.
pub(crate) fn gpu_work_memory_max_mb(memory_bytes: usize, compressed_mb: usize) -> usize {
    budget_mb(memory_bytes)
        .saturating_sub(compressed_mb)
        .min(max_gpu_work_memory_mb(memory_bytes))
        .max(MIN_GPU_WORK_MEMORY_MB)
}

/// Largest compressed cache (MB) that keeps both stores within budget for this GPU work memory size.
pub(crate) fn compressed_max_mb(memory_bytes: usize, gpu_mb: usize) -> usize {
    budget_mb(memory_bytes)
        .saturating_sub(gpu_mb)
        .max(MIN_COMPRESSED_CACHE_MB)
}

fn settings_path() -> Option<PathBuf> {
    base_dir().map(|dir| dir.join("rustning-pdf-reader").join("settings.txt"))
}

/// Where the reading session (`session` module) is stored: beside `settings.txt`.
pub(crate) fn session_path() -> Option<PathBuf> {
    base_dir().map(|dir| dir.join("rustning-pdf-reader").join("session.txt"))
}

#[cfg(target_os = "windows")]
fn base_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

#[cfg(target_os = "android")]
fn base_dir() -> Option<PathBuf> {
    ANDROID_DATA_DIR.get().cloned()
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn base_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
}

/// Never fails. Returns `true` as the second value when saved values did not fit this machine and defaults were used.
pub(crate) fn load(memory_bytes: usize) -> (AppSettings, bool) {
    let Some(text) = settings_path().and_then(|path| fs::read_to_string(path).ok()) else {
        return (AppSettings::defaults(memory_bytes), false);
    };
    let saved = AppSettings::parse(&text, memory_bytes);
    if saved.clamped(memory_bytes) == saved {
        (saved, false)
    } else {
        // Memory values are reset, but the theme and language are separate preferences and are kept.
        let defaults = AppSettings::defaults(memory_bytes);
        (
            AppSettings {
                theme: saved.theme,
                language: saved.language,
                toolbar_autohide: saved.toolbar_autohide,
                reverse_horizontal: saved.reverse_horizontal,
                page_snap_scroll: saved.page_snap_scroll,
                memory_overlay: saved.memory_overlay,
                toolbar_icon_size: saved.toolbar_icon_size,
                ..defaults
            },
            true,
        )
    }
}

pub(crate) fn save(settings: AppSettings) -> io::Result<()> {
    let Some(path) = settings_path() else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Write to a temp_path file first so an interrupted save cannot leave a truncated file.
    let temp_path = path.with_extension("txt.tmp");
    fs::write(&temp_path, settings.to_text())?;
    fs::rename(&temp_path, &path)
}

#[cfg(test)]
mod tests;
