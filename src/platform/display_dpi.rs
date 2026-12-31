//! Display density for true-size (100%) rendering: egui points per
//! physical inch.
//!
//! egui points already include the OS scale factor, so this is not the
//! panel's physical DPI: on Android a point is a dp, and the value is
//! `xdpi / density` (about 160); on Windows and Linux a point is a
//! logical pixel, nominally 96 per inch at 100% scaling. The Android
//! activity reports the device value through JNI; elsewhere, and until
//! it arrives, the 96 convention applies. The user can override the
//! value in settings; on first launch the estimate is stored as the
//! setting, so later launches keep whatever the user settled on.

use std::sync::atomic::{AtomicU32, Ordering};

/// Points per inch when nothing better is known: the Windows/Linux
/// logical-pixel convention.
pub(crate) const DEFAULT_POINTS_PER_INCH: f32 = 96.0;
pub(crate) const MIN_POINTS_PER_INCH: f32 = 40.0;
pub(crate) const MAX_POINTS_PER_INCH: f32 = 400.0;

/// Device-reported points per inch, as f32 bits; 0 means not reported.
static DEVICE_POINTS_PER_INCH: AtomicU32 = AtomicU32::new(0);

/// Stores the value reported by the Android activity. Implausible
/// values (a broken xdpi) are ignored.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn set_device_points_per_inch(value: f32) {
    if value.is_finite() && (MIN_POINTS_PER_INCH..=MAX_POINTS_PER_INCH).contains(&value) {
        DEVICE_POINTS_PER_INCH.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// The device-reported value, if the activity has sent one.
pub(crate) fn device_points_per_inch() -> Option<f32> {
    let bits = DEVICE_POINTS_PER_INCH.load(Ordering::Relaxed);
    (bits != 0).then(|| f32::from_bits(bits))
}

/// The estimated value for this device: the Android report when there
/// is one, the 96 convention elsewhere.
pub(crate) fn estimated_points_per_inch() -> f32 {
    device_points_per_inch().unwrap_or(DEFAULT_POINTS_PER_INCH)
}

/// Clamps a stored or edited value to the plausible range.
pub(crate) fn clamp_points_per_inch(value: f32) -> f32 {
    value.clamp(MIN_POINTS_PER_INCH, MAX_POINTS_PER_INCH)
}

#[cfg(test)]
mod tests;
