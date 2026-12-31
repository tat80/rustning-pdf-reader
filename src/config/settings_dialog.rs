use eframe::egui;

use crate::app::{PdfReaderApp, ScrollMode};
use crate::config::i18n::Language;
use crate::config::settings::{self, AppSettings, ToolbarIconSize};
use crate::rendering::cache::{
    MIN_COMPRESSED_CACHE_MB, MIN_GPU_WORK_MEMORY_MB, compressed_cache_limit_for_mb,
};
use crate::scrolling::autohide::AutoHide;

/// Name of a toolbar icon size in the settings chooser.
fn icon_size_label(size: ToolbarIconSize, lang: Language) -> &'static str {
    match size {
        ToolbarIconSize::Small => lang.tr("小", "Small"),
        ToolbarIconSize::Medium => lang.tr("中", "Medium"),
        ToolbarIconSize::Large => lang.tr("大", "Large"),
        ToolbarIconSize::ExtraLarge => lang.tr("特大", "Extra large"),
    }
}

impl PdfReaderApp {
    /// Settings window (general, memory, and appearance), plus the one-time notice when saved settings were reset.
    pub(crate) fn settings_dialog(&mut self, ctx: &egui::Context) {
        let mut settings_open = self.settings_open;
        let lang = self.language;
        egui::Window::new(lang.tr("設定", "Settings"))
            .open(&mut settings_open)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .constrain_to(self.dialog_bounds(ctx))
            .show(ctx, |ui| {
                self.general_settings(ctx, ui);
                ui.separator();
                self.performance_settings(ui);
                ui.separator();
                if ui
                    .button(lang.tr("ライセンス表記", "License notices"))
                    .clicked()
                {
                    self.licenses_open = true;
                }
            });
        self.settings_open = settings_open;
        self.settings_notice_window(ctx);
        self.licenses_window(ctx);
    }

    /// Third-party license texts, embedded in the binary so every
    /// distributed exe/APK carries them (see
    /// scripts/generate-third-party-licenses.py).
    fn licenses_window(&mut self, ctx: &egui::Context) {
        if !self.licenses_open {
            return;
        }
        let lang = self.language;
        let mut open = self.licenses_open;
        egui::Window::new(lang.tr("ライセンス", "Licenses"))
            .open(&mut open)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .constrain_to(self.dialog_bounds(ctx))
            .default_size([560.0, 480.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(include_str!("../../THIRD_PARTY_LICENSES.txt"))
                            .monospace()
                            .size(11.0),
                    );
                });
            });
        self.licenses_open = open;
    }

    /// Theme, language, display density, scroll direction, the toolbar
    /// auto-hide checkbox, and the toolbar icon size.
    fn general_settings(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.strong(lang.tr("表示", "Appearance"));
        let theme_before = self.theme;
        ui.horizontal(|ui| {
            ui.label(lang.tr("テーマ", "Theme"));
            ui.selectable_value(
                &mut self.theme,
                egui::ThemePreference::System,
                lang.tr("システム", "System"),
            );
            ui.selectable_value(
                &mut self.theme,
                egui::ThemePreference::Light,
                lang.tr("ライト", "Light"),
            );
            ui.selectable_value(
                &mut self.theme,
                egui::ThemePreference::Dark,
                lang.tr("ダーク", "Dark"),
            );
        });
        if self.theme != theme_before {
            ctx.set_theme(self.theme);
            self.save_settings();
        }
        let language_before = self.language;
        ui.horizontal(|ui| {
            // Always "Language", so someone who switched by mistake can find their way back.
            ui.label("Language");
            ui.selectable_value(&mut self.language, Language::Japanese, "日本語");
            ui.selectable_value(&mut self.language, Language::English, "English");
        });
        if self.language != language_before {
            self.save_settings();
        }
        // Display density: what 100% zoom means physically, and the width
        // pages are rendered at. First launch stored the device estimate
        // as the value; the estimate stays beside it for reference.
        ui.horizontal(|ui| {
            ui.label(lang.tr("画面密度 (pt/インチ)", "Display density (pt/inch)"));
            let mut value = self.points_per_inch();
            let changed = ui
                .add(
                    egui::DragValue::new(&mut value)
                        .range(
                            crate::platform::display_dpi::MIN_POINTS_PER_INCH
                                ..=crate::platform::display_dpi::MAX_POINTS_PER_INCH,
                        )
                        .speed(1.0),
                )
                .changed();
            if changed {
                self.display_dpi = Some(value);
                self.save_settings();
            }
            ui.label(format!(
                "({} {:.0})",
                lang.tr("推定値", "estimate"),
                crate::platform::display_dpi::estimated_points_per_inch()
            ));
        });
        ui.horizontal(|ui| {
            ui.label(lang.tr("ダブルタップズーム", "Double-tap zoom"));
            let changed = ui
                .add(
                    egui::DragValue::new(&mut self.double_tap_zoom_percent)
                        .range(20..=500)
                        .speed(1.0)
                        .suffix("%"),
                )
                .changed();
            if changed {
                self.save_settings();
            }
        });
        let mut reverse = self.reverse_horizontal;
        if ui
            .checkbox(
                &mut reverse,
                lang.tr(
                    "左右スクロールの向きを反対にする",
                    "Reverse horizontal scroll direction",
                ),
            )
            .changed()
        {
            self.reverse_horizontal = reverse;
            self.rebuild_horizontal_order();
            // Vertical mode has no horizontal order, so only horizontal mode needs the scroll re-applied.
            if self.scroll_mode == ScrollMode::Horizontal {
                self.scroll.reapply();
            }
            self.save_settings();
        }
        let mut page_snap = self.page_snap_scroll;
        if ui
            .checkbox(
                &mut page_snap,
                lang.tr(
                    "スクロール方向に画面が収まっている時はページ単位でスクロール",
                    "Scroll by page when the page fits in the scroll direction",
                ),
            )
            .changed()
        {
            self.page_snap_scroll = page_snap;
            self.save_settings();
        }
        let mut always_scrollbar = self.always_show_scrollbar;
        if ui
            .checkbox(
                &mut always_scrollbar,
                lang.tr("スクロールバーを常時表示する", "Always show the scroll bar"),
            )
            .changed()
        {
            self.always_show_scrollbar = always_scrollbar;
            self.save_settings();
        }
        // Checked means the toolbar stays put. The stored setting is the auto-hide flag, so the box shows its negation.
        let mut autohide_off = !self.toolbar_autohide;
        if ui
            .checkbox(
                &mut autohide_off,
                lang.tr(
                    "スクロールした時にボタン類を非表示にしない",
                    "Keep buttons visible while scrolling",
                ),
            )
            .changed()
        {
            self.toolbar_autohide = !autohide_off;
            self.autohide = AutoHide::default();
            self.save_settings();
        }
        let size_before = self.toolbar_icon_size;
        ui.horizontal(|ui| {
            ui.label(lang.tr("ツールバーのアイコンサイズ", "Toolbar icon size"));
            for size in ToolbarIconSize::ALL {
                ui.selectable_value(
                    &mut self.toolbar_icon_size,
                    size,
                    icon_size_label(size, lang),
                );
            }
        });
        if self.toolbar_icon_size != size_before {
            self.save_settings();
        }
    }

    /// Performance: render thread count, GPU work memory and compressed cache limits,
    /// LZ4 forcing, the memory overlay, and the reset button.
    fn performance_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let gpu_work_memory_max_mb =
            settings::gpu_work_memory_max_mb(self.system_memory_bytes, self.compressed_cache_mb);
        let compressed_max =
            settings::compressed_max_mb(self.system_memory_bytes, self.gpu_work_memory_mb);
        ui.strong(lang.tr("パフォーマンス", "Performance"));
        ui.horizontal(|ui| {
            ui.label(lang.tr("ワークGPUメモリ", "GPU work memory"));
            let gpu_changed = ui
                .add(
                    egui::DragValue::new(&mut self.gpu_work_memory_mb)
                        .range(MIN_GPU_WORK_MEMORY_MB..=gpu_work_memory_max_mb)
                        .suffix(" MB"),
                )
                .changed();
            if gpu_changed {
                self.enforce_gpu_work_memory_limit();
                self.save_settings();
            }
        });
        ui.horizontal(|ui| {
            ui.label(lang.tr("圧縮キャッシュ", "Compressed cache"));
            let compressed_changed = ui
                .add(
                    egui::DragValue::new(&mut self.compressed_cache_mb)
                        .range(MIN_COMPRESSED_CACHE_MB..=compressed_max)
                        .suffix(" MB"),
                )
                .changed();
            if compressed_changed {
                self.compressed_cache_limit_bytes =
                    compressed_cache_limit_for_mb(self.compressed_cache_mb);
                self.enforce_compressed_cache_limit();
                self.save_settings();
            }
        });
        ui.horizontal(|ui| {
            ui.label(lang.tr("処理スレッド数", "Render threads"));
            let changed = ui
                .add(
                    egui::DragValue::new(&mut self.render_threads)
                        .range(2..=settings::MAX_RENDER_THREADS),
                )
                .changed();
            let recommended = match settings::recommended_render_threads() {
                Some(count) => count.to_string(),
                None => lang.tr("不明", "unknown").to_string(),
            };
            ui.label(format!(
                "{}: {}",
                lang.tr("推奨", "Recommended"),
                recommended
            ));
            if changed {
                self.save_settings();
                self.rebuild_render_pool();
            }
        });
        ui.horizontal(|ui| {
            ui.label(lang.tr("先読み基準倍率", "Prefetch basis"));
            let mut basis = self.prefetch_basis_percent();
            let changed = ui
                .add(egui::DragValue::new(&mut basis).range(5..=400).suffix("%"))
                .changed();
            ui.label(format!(
                "({}{}%)",
                lang.tr("推奨", "Recommended "),
                settings::recommended_prefetch_basis_percent()
            ));
            if changed {
                self.prefetch_basis_percent = Some(basis);
                // Cached pages are at the old basis width; drop them so
                // they re-render at the new one, visible pages first.
                self.clear_textures();
                self.save_settings();
            }
        });
        let force_changed = ui
            .checkbox(
                &mut self.force_lz4,
                lang.tr(
                    "圧縮キャッシュにLZ4を強制する",
                    "Force LZ4 for the compressed cache",
                ),
            )
            .changed();
        if force_changed {
            self.apply_force_lz4();
            self.save_settings();
        }
        let mut memory_overlay = self.memory_overlay;
        if ui
            .checkbox(
                &mut memory_overlay,
                lang.tr(
                    "メモリ情報をオーバーレイ表示",
                    "Show memory info as overlay",
                ),
            )
            .changed()
        {
            self.memory_overlay = memory_overlay;
            self.save_settings();
        }
        if ui
            .button(lang.tr("デフォルトに戻す", "Reset to defaults"))
            .clicked()
        {
            self.reset_memory_settings();
        }
    }

    /// Restores every performance setting to its default for this device
    /// and applies them at once: memory limits, LZ4 forcing, the render
    /// thread count and prefetch basis back to their recommendations,
    /// and the overlay off.
    fn reset_memory_settings(&mut self) {
        let defaults = AppSettings::defaults(self.system_memory_bytes);
        self.gpu_work_memory_mb = defaults.gpu_work_memory_mb;
        self.compressed_cache_mb = defaults.compressed_cache_mb;
        self.force_lz4 = defaults.force_lz4;
        self.memory_overlay = false;
        self.prefetch_basis_percent = Some(settings::recommended_prefetch_basis_percent());
        self.clear_textures();
        let threads_before = self.render_threads;
        self.render_threads =
            settings::recommended_render_threads().unwrap_or(defaults.render_threads);
        self.apply_force_lz4();
        self.compressed_cache_limit_bytes = compressed_cache_limit_for_mb(self.compressed_cache_mb);
        self.enforce_gpu_work_memory_limit();
        self.enforce_compressed_cache_limit();
        self.save_settings();
        if self.render_threads != threads_before {
            self.rebuild_render_pool();
        }
    }

    /// Small window shown once after saved settings were reset to defaults. Its OK button or close box dismisses it.
    fn settings_notice_window(&mut self, ctx: &egui::Context) {
        if !self.settings_notice {
            return;
        }
        let lang = self.language;
        let mut notice_open = true;
        let mut dismissed = false;
        egui::Window::new(lang.tr("設定の調整", "Settings adjusted"))
            .open(&mut notice_open)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .constrain_to(self.dialog_bounds(ctx))
            .show(ctx, |ui| {
                ui.label(lang.tr(
                    "保存されていた設定がこの端末のメモリ量に合わないため、デフォルト設定に戻しました。",
                    "The saved memory settings do not fit this device, so they were reset to defaults.",
                ));
                if ui.button("OK").clicked() {
                    dismissed = true;
                }
            });
        if dismissed || !notice_open {
            self.settings_notice = false;
        }
    }
}
