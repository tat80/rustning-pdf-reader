#[cfg(target_os = "android")]
pub(crate) mod android_intent;
#[cfg(target_os = "android")]
pub(crate) mod android_picker;
#[cfg(any(target_os = "android", test))]
pub(crate) mod back_exit;
pub(crate) mod design;
pub(crate) mod display_dpi;
pub(crate) mod fonts;
pub(crate) mod icons;
pub(crate) mod print;
#[cfg(any(windows, test))]
#[cfg(windows)]
pub(crate) mod shortcut;
pub(crate) mod top_inset;
