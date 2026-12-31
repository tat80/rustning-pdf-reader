//! Bridge to the Java document picker in `PdfPickerActivity`.
//!
//! The toolbar asks [`launch_picker`] to show the system picker; the activity
//! copies the picked documents into internal storage and reports their paths back
//! through the `nativeOnPdfPicked` JNI callback below, one per file in selection
//! order, followed by `nativeOnPickerBatchEnd`. The app polls [`take_picked_batch`]
//! once per frame and opens whatever arrived. A VIEW intent also arrives through
//! `nativeOnPdfPicked`, but outside a picker batch, and is taken by [`take_picked_pdf`].

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use android_activity::AndroidApp;
use eframe::egui;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jfloat, jint};
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};

use crate::platform::back_exit::{self, PressAction};

type BoxError = Box<dyn std::error::Error>;

static APP: Mutex<Option<AndroidApp>> = Mutex::new(None);
static PICKED: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Whether the outstanding picker appends (`true`) or replaces (`false`); `None` while no
/// picker launched from the toolbar is outstanding.
static PICK_MODE: Mutex<Option<bool>> = Mutex::new(None);
/// Paths of the outstanding picker reported so far, in selection order.
static PICK_ACCUMULATOR: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// A finished picker batch: the picked paths in selection order, and whether they append.
static PICKED_BATCH: Mutex<Option<(Vec<PathBuf>, bool)>> = Mutex::new(None);
static REPAINT: Mutex<Option<egui::Context>> = Mutex::new(None);
/// When the first back press of the current exit window arrived; the app shows the exit hint while it is recent.
static BACK_PRESSED_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// Text and keys the soft keyboard sent through the activity's text input view, waiting for the next frame.
static IME_EVENTS: Mutex<Vec<egui::Event>> = Mutex::new(Vec::new());

/// `KeyEvent.KEYCODE_DEL` and `KEYCODE_ENTER`, the two keys the soft keyboard sends besides text.
const KEYCODE_ENTER: jint = 66;
const KEYCODE_DEL: jint = 67;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stores the app handle so the picker can be launched long after startup.
pub(crate) fn init(app: AndroidApp) {
    *lock(&APP) = Some(app);
}

/// Stores the egui context so a picked PDF can wake the app up for a repaint.
pub(crate) fn set_repaint_context(ctx: egui::Context) {
    *lock(&REPAINT) = Some(ctx);
}

/// Asks the activity to show the system document picker. `append` says what the picked
/// files do when they arrive: join the open set behind its pages, or replace it.
pub(crate) fn launch_picker(append: bool) {
    *lock(&PICK_MODE) = Some(append);
    lock(&PICK_ACCUMULATOR).clear();
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        env.call_method(&activity, jni_str!("openPdfPicker"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Failed to launch the PDF picker: {error}");
    }
}

/// Asks the activity to finish gracefully (`Activity.finish()`), so Android sees a normal exit.
fn finish_activity() -> Result<(), BoxError> {
    let app = lock(&APP)
        .clone()
        .ok_or("the Android app handle is not set")?;
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        env.call_method(&activity, jni_str!("finish"), jni_sig!("()V"), &[])?;
        Ok(())
    })
}

/// Puts `text` on the Android clipboard through `PdfPickerActivity.copyToClipboard`. egui's own clipboard has no
/// backend on Android, so `ctx.copy_text` would silently do nothing there.
pub(crate) fn copy_text_to_android_clipboard(text: &str) {
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        let java_text = env.new_string(text)?;
        env.call_method(
            &activity,
            jni_str!("copyToClipboard"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&java_text)],
        )?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Failed to copy to the Android clipboard: {error}");
    }
}

/// Opens an http, https or mailto URI with the app that handles it (`PdfPickerActivity.openUrl`, an ACTION_VIEW intent).
/// egui's `OpenUrl` does not reach the system on Android, so links go through here.
pub(crate) fn open_url_on_android(url: &str) {
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        let java_url = env.new_string(url)?;
        env.call_method(
            &activity,
            jni_str!("openUrl"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&java_url)],
        )?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Failed to open the link: {error}");
    }
}

/// Prints the PDF at `path` through Android's PrintManager
/// (`PdfPickerActivity.printPdf`), which shows the system
/// print dialog.
pub(crate) fn print_pdf_on_android(path: &str) {
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        let java_path = env.new_string(path)?;
        env.call_method(
            &activity,
            jni_str!("printPdf"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&java_path)],
        )?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Failed to print the PDF: {error}");
    }
}

/// Shares the PDF at `path` through Android's share sheet
/// (`PdfPickerActivity.sharePdf`).
pub(crate) fn share_pdf_on_android(path: &str) {
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        let java_path = env.new_string(path)?;
        env.call_method(
            &activity,
            jni_str!("sharePdf"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&java_path)],
        )?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Failed to share the PDF: {error}");
    }
}

/// Shows (`visible`) or hides the soft keyboard for the focused text field.
/// The activity does the work on the UI thread.
pub(crate) fn set_soft_input(visible: bool) {
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<(), BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        env.call_method(
            &activity,
            jni_str!("setSoftInputVisible"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(visible)],
        )?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Failed to change the soft keyboard: {error}");
    }
}

/// Input the soft keyboard produced since the last call, to be fed to egui as events.
pub(crate) fn take_ime_events() -> Vec<egui::Event> {
    std::mem::take(&mut *lock(&IME_EVENTS))
}

fn push_ime_event(event: egui::Event) {
    lock(&IME_EVENTS).push(event);
    if let Some(ctx) = lock(&REPAINT).as_ref() {
        ctx.request_repaint();
    }
}

/// Called by the activity's text input view when the soft keyboard commits text (for example a Japanese word).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnImeText<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    text: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        if !text.is_null() {
            let committed = text.try_to_string(env)?;
            push_ime_event(egui::Event::Ime(egui::ImeEvent::Commit(committed)));
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by the activity's text input view with the composing (uncommitted) text; empty clears it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnImeComposing<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    text: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        let composing = if text.is_null() {
            String::new()
        } else {
            text.try_to_string(env)?
        };
        push_ime_event(egui::Event::Ime(egui::ImeEvent::Preedit {
            text: composing,
            active_range_chars: None,
        }));
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by the activity's text input view when the keyboard deletes around the cursor.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnImeDelete<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    before_chars: jint,
    after_chars: jint,
) {
    let outcome = unowned_env.with_env(|_env| -> Result<(), jni::errors::Error> {
        push_ime_event(egui::Event::Ime(egui::ImeEvent::DeleteSurrounding {
            before_chars: before_chars.max(0) as usize,
            after_chars: after_chars.max(0) as usize,
        }));
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by the activity's text input view for the keys a soft keyboard sends itself (delete and enter).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnImeKey<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    key_code: jint,
) {
    let outcome = unowned_env.with_env(|_env| -> Result<(), jni::errors::Error> {
        let key = match key_code {
            KEYCODE_DEL => egui::Key::Backspace,
            KEYCODE_ENTER => egui::Key::Enter,
            _ => return Ok(()),
        };
        for pressed in [true, false] {
            push_ime_event(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// When the last first back press arrived, if any. Pass it to `back_exit::hint_visible`.
pub(crate) fn back_pressed_at() -> Option<Instant> {
    *lock(&BACK_PRESSED_AT)
}

/// Returns the PDF picked since the last call, if any.
pub(crate) fn take_picked_pdf() -> Option<PathBuf> {
    lock(&PICKED).take()
}

/// Returns the finished picker batch since the last call, if any: the picked paths in
/// selection order, and whether they append to the open set.
pub(crate) fn take_picked_batch() -> Option<(Vec<PathBuf>, bool)> {
    lock(&PICKED_BATCH).take()
}

/// Called by `PdfPickerActivity` for each document the picker copied, in selection order.
/// While a picker batch is outstanding the path joins the batch; otherwise it is a
/// single document to open.
/// A null path means that one document could not be copied; it is skipped.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnPdfPicked<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    path: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        if !path.is_null() {
            let picked = PathBuf::from(path.try_to_string(env)?);
            if lock(&PICK_MODE).is_some() {
                lock(&PICK_ACCUMULATOR).push(picked);
            } else {
                *lock(&PICKED) = Some(picked);
                if let Some(ctx) = lock(&REPAINT).as_ref() {
                    ctx.request_repaint();
                }
            }
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by `PdfPickerActivity` for the document of a VIEW intent that arrived while
/// the app was running. An intent is always a single document that replaces the open
/// set, even when a picker batch is outstanding (the activity closes the picker, and
/// the batch it flushes keeps its own mode), so the path never joins the batch.
/// A null path means the document could not be copied; it is skipped.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnIntentPdf<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    path: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        if !path.is_null() {
            *lock(&PICKED) = Some(PathBuf::from(path.try_to_string(env)?));
            if let Some(ctx) = lock(&REPAINT).as_ref() {
                ctx.request_repaint();
            }
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by `PdfPickerActivity` once the picker closes, after every picked document was
/// reported through `nativeOnPdfPicked`. An empty batch (the user cancelled, or nothing
/// could be copied) just clears the outstanding mode.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnPickerBatchEnd<
    'caller,
>(
    _unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    let append = lock(&PICK_MODE).take().unwrap_or(false);
    let picked = std::mem::take(&mut *lock(&PICK_ACCUMULATOR));
    if !picked.is_empty() {
        *lock(&PICKED_BATCH) = Some((picked, append));
        if let Some(ctx) = lock(&REPAINT).as_ref() {
            ctx.request_repaint();
        }
    }
}

/// Called by `PdfPickerActivity` with the display density in egui points
/// (dp) per physical inch, for true-size rendering. May run before the
/// egui context exists; the value is then picked up by the first frame.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnDisplayDpi<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    points_per_inch: jfloat,
) {
    let outcome = unowned_env.with_env(|_env| -> Result<(), jni::errors::Error> {
        crate::platform::display_dpi::set_device_points_per_inch(points_per_inch);
        if let Some(ctx) = lock(&REPAINT).as_ref() {
            ctx.request_repaint();
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by `PdfPickerActivity` whenever the window's top inset changes (physical pixels).
/// May run before the egui context exists; the value is then picked up by the first frame.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnStatusBarInset<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    top_px: jint,
) {
    let outcome = unowned_env.with_env(|_env| -> Result<(), jni::errors::Error> {
        crate::platform::top_inset::set_top_inset_px(top_px);
        if let Some(ctx) = lock(&REPAINT).as_ref() {
            ctx.request_repaint();
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Called by `PdfPickerActivity` for every back press it receives (`onBackPressed` and the
/// `OnBackInvokedCallback`). The decision lives in [`handle_back_press`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_tat80_rustningpdfreader_PdfPickerActivity_nativeOnBackPressed<
    'caller,
>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    let outcome = unowned_env.with_env(|_env| -> Result<(), jni::errors::Error> {
        handle_back_press();
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// The one place that decides what a back press means. Both Java entry points (`onBackPressed` and
/// `OnBackInvokedCallback`) reach it through `nativeOnBackPressed`.
///
/// The check and the update of `BACK_PRESSED_AT` happen under one lock, so two calls for the same
/// press cannot both count it: the second one sees the first press and is ignored as a duplicate.
fn handle_back_press() {
    let now = Instant::now();
    let mut last = lock(&BACK_PRESSED_AT);
    match back_exit::press_action(*last, now) {
        PressAction::IgnoreDuplicate => {}
        PressAction::Exit => {
            drop(last);
            // Explicit exit: no session restore next launch. Restore
            // is only for recovering from an OS process kill.
            crate::session::clear();
            // Settings are saved eagerly on change, so exiting abruptly loses nothing.
            // Finishing the activity is the normal exit; `process::exit` is only a fallback, because killing
            // the process without finishing the activity makes Android report a crash ("keeps stopping").
            // Nothing else to do here: `finish()` is the whole exit request.
            // The process itself is ended by the activity's `onDestroy`
            // (`PdfPickerActivity`), which fires when the activity is actually
            // gone. It has to be: `finish()` alone leaves the process cached
            // with a dead event loop (winit's Android backend does not end
            // `run_native` on Destroy, so the exit at the end of `run_android`
            // may never run), and the next launch then enters `android_main`
            // a second time in this process and comes up blank. A timed exit
            // was tried twice (1s, then 500ms plus an `onStop` hook) and a
            // relaunch inside the window was consumed by the second-entry
            // guard in `run_android`, making the user open the document twice;
            // the destroy callback has no such window.
            if let Err(error) = finish_activity() {
                eprintln!("Failed to finish the activity, exiting the process instead: {error}");
                std::process::exit(0);
            }
        }
        PressAction::ShowHint => {
            *last = Some(now);
            drop(last);
            if let Some(ctx) = lock(&REPAINT).as_ref() {
                ctx.request_repaint();
                // Wake the app again once the hint has expired so that it is taken down without further input.
                ctx.request_repaint_after(back_exit::EXIT_WINDOW);
            }
        }
    }
}
