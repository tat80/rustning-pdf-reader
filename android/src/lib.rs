#[unsafe(no_mangle)]
pub fn android_main(app: android_activity::AndroidApp) {
    rustning_pdf_reader_core::run_android(app);
}
