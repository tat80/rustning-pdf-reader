use std::fs::File;
use std::io;
use std::os::fd::FromRawFd;
use std::path::{Path, PathBuf};

use android_activity::AndroidApp;
use jni::objects::{JObject, JString, JValue};
use jni::{JavaVM, jni_sig, jni_str};

type BoxError = Box<dyn std::error::Error>;

/// Copies the PDF in the launching intent's data URI into `dir` and returns the copied path.
pub(crate) fn copy_launch_pdf(app: &AndroidApp, dir: &Path) -> Option<PathBuf> {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr().cast();
    let result = vm.attach_current_thread(|env| -> Result<Option<PathBuf>, BoxError> {
        let activity = unsafe { JObject::from_raw(env, activity_ptr) };
        let intent = env
            .call_method(
                &activity,
                jni_str!("getIntent"),
                jni_sig!("()Landroid/content/Intent;"),
                &[],
            )?
            .l()?;
        let uri = env
            .call_method(
                &intent,
                jni_str!("getData"),
                jni_sig!("()Landroid/net/Uri;"),
                &[],
            )?
            .l()?;
        if uri.is_null() {
            return Ok(None);
        }
        // Keep the original file name, so sharing and print
        // jobs show it instead of a generated name.
        let name = env
            .call_method(
                &activity,
                jni_str!("displayName"),
                jni_sig!("(Landroid/net/Uri;)Ljava/lang/String;"),
                &[JValue::Object(&uri)],
            )?
            .l()?;
        let name: String = if name.is_null() {
            "document.pdf".to_string()
        } else {
            env.get_string(&env.cast_local::<JString>(name)?)?.into()
        };
        let dest = dir.join(name);

        let resolver = env
            .call_method(
                &activity,
                jni_str!("getContentResolver"),
                jni_sig!("()Landroid/content/ContentResolver;"),
                &[],
            )?
            .l()?;
        let mode = env.new_string("r")?;
        let descriptor = env
            .call_method(
                &resolver,
                jni_str!("openFileDescriptor"),
                jni_sig!("(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;"),
                &[JValue::Object(&uri), JValue::Object(&mode)],
            )?
            .l()?;
        if descriptor.is_null() {
            return Ok(None);
        }

        // detachFd transfers ownership of the descriptor to the returned File.
        let fd = env
            .call_method(&descriptor, jni_str!("detachFd"), jni_sig!("()I"), &[])?
            .i()?;
        if fd < 0 {
            return Ok(None);
        }
        let mut input = unsafe { File::from_raw_fd(fd) };
        let mut output = File::create(&dest)?;
        io::copy(&mut input, &mut output)?;
        Ok(Some(dest))
    });

    match result {
        Ok(path) => path,
        Err(error) => {
            eprintln!("Failed to read the PDF from the launch intent: {error}");
            None
        }
    }
}
