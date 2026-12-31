/// UI language. Each UI string is written at its call site as a Japanese/English pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Language {
    Japanese,
    English,
}

impl Language {
    /// Japanese when the OS locale is Japanese, English otherwise.
    pub(crate) fn from_system() -> Self {
        match system_locale_name() {
            Some(name) if name.to_ascii_lowercase().starts_with("ja") => Self::Japanese,
            _ => Self::English,
        }
    }

    pub(crate) fn tr(self, japanese: &'static str, english: &'static str) -> &'static str {
        match self {
            Self::Japanese => japanese,
            Self::English => english,
        }
    }

    pub(crate) fn to_text(self) -> &'static str {
        match self {
            Self::Japanese => "ja",
            Self::English => "en",
        }
    }

    pub(crate) fn from_text(text: &str) -> Option<Self> {
        match text {
            "ja" => Some(Self::Japanese),
            "en" => Some(Self::English),
            _ => None,
        }
    }
}

#[cfg(windows)]
fn system_locale_name() -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(buffer: *mut u16, length: i32) -> i32;
    }
    let mut buffer = [0u16; 85];
    // SAFETY: the buffer is valid for `buffer.len()` UTF-16 units, as passed to the API.
    let written = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if written <= 0 {
        return None;
    }
    // The returned length includes the terminating NUL.
    Some(String::from_utf16_lossy(&buffer[..written as usize - 1]))
}

#[cfg(not(windows))]
fn system_locale_name() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
}

#[cfg(test)]
mod tests;

/// Android has no locale environment variables, so the Java default locale is
/// read once at startup and mirrored into the variables
/// [`system_locale_name`] checks, giving Android the same system default as
/// other platforms.
#[cfg(target_os = "android")]
pub(crate) fn init_android_locale(app: &android_activity::AndroidApp) {
    use jni::objects::JString;
    use jni::{JavaVM, jni_sig, jni_str};

    type BoxError = Box<dyn std::error::Error>;
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let result = vm.attach_current_thread(|env| -> Result<String, BoxError> {
        let locale_class = env.find_class(jni_str!("java/util/Locale"))?;
        let locale = env
            .call_static_method(
                &locale_class,
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/Locale;"),
                &[],
            )?
            .l()?;
        let tag = env
            .call_method(
                &locale,
                jni_str!("toLanguageTag"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let tag = env.cast_local::<JString<'_>>(tag)?;
        Ok(tag.try_to_string(env)?)
    });
    if let Ok(tag) = result
        && !tag.is_empty()
    {
        // SAFETY: called once from `run_android`, before eframe starts and
        // before any other thread is spawned.
        unsafe {
            std::env::set_var("LC_ALL", &tag);
            std::env::set_var("LANG", &tag);
        }
    }
}
