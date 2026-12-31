mod app;
mod config;
mod debug_overlay;
mod password_dialog;
mod platform;
mod rendering;
mod scrolling;
mod session;
#[cfg(test)]
mod test_pdf;
mod text;
mod toolbar;
mod view;

pub use app::{PdfReaderApp, is_pdf_path};
pub use platform::fonts::configure_japanese_fonts;

/// Whether `run_android` has already run in this process. A second entry can never
/// work (see `run_android`), so it ends the process instead of starting.
#[cfg(target_os = "android")]
static ANDROID_ENTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "android")]
pub fn run_android(app: android_activity::AndroidApp) {
    // `android_main` is called once per activity, not once per process, and a
    // process routinely outlives its activity: Android keeps it cached after
    // `finish()`. A second entry in the same process cannot draw - winit keeps
    // the first entry's `AndroidApp` in a `OnceLock`, so the new entry's event
    // loop is built on the dead activity's handle and never gets a window or
    // events (the app comes up as the background colour only). End the process
    // instead, so the launch after this one starts from a fresh process.
    if ANDROID_ENTERED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        std::process::exit(0);
    }
    config::i18n::init_android_locale(&app);
    platform::android_picker::init(app.clone());
    let launch_pdf = app.internal_data_path().and_then(|dir| {
        config::settings::set_android_data_dir(dir.clone());
        platform::android_intent::copy_launch_pdf(&app, &dir)
    });
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([960.0, 720.0])
            .with_title("Rustning PDF Reader"),
        android_app: Some(app),
        ..Default::default()
    };

    let result = eframe::run_native(
        "Rustning PDF Reader",
        options,
        Box::new(move |cc| {
            configure_japanese_fonts(&cc.egui_ctx);
            let mut reader = PdfReaderApp::default();
            // Without a repaint context the render pool cannot start, so opening
            // the launch PDF here would fail; the desktop entry point does the same.
            reader.set_repaint_context(cc.egui_ctx.clone());
            platform::android_picker::set_repaint_context(cc.egui_ctx.clone());
            if let Some(path) = launch_pdf {
                reader.enable_session_tracking();
                reader.open_pdf(path);
            } else {
                // No file was handed to this launch: pick up where the last
                // session left off, in case the process was killed in the
                // background (see `session`).
                reader.restore_session();
            }
            Ok(Box::new(reader))
        }),
    );
    if let Err(error) = result {
        eprintln!("Rustning PDF Reader failed: {error}");
    }
    // The run only returns once the activity has been destroyed. End the
    // process with it: after `finish()` Android keeps the process cached,
    // and a second `android_main` in the same process comes up as a blank
    // window (background colour only, no text or icons), so the next launch
    // has to start from a fresh process. Exiting here is a normal death -
    // the activity is already finished - unlike killing the process
    // instead of finishing the activity, which Android reports as a crash.
    // This alone is not enough, though: winit's Android backend does not end
    // the event loop on the activity's Destroy event, so after a back-press
    // exit this return may never happen. The activity therefore ends the
    // process itself from its `onDestroy` callback (`PdfPickerActivity`),
    // and the `ANDROID_ENTERED` guard above covers any second entry that
    // still slips through.
    std::process::exit(0);
}
