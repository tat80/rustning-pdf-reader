use super::*;

#[test]
fn values_are_clamped() {
    assert_eq!(clamp_points_per_inch(10.0), MIN_POINTS_PER_INCH);
    assert_eq!(clamp_points_per_inch(999.0), MAX_POINTS_PER_INCH);
    assert_eq!(clamp_points_per_inch(160.0), 160.0);
}

#[test]
fn implausible_device_values_are_ignored() {
    set_device_points_per_inch(0.0);
    set_device_points_per_inch(f32::NAN);
    set_device_points_per_inch(10_000.0);
    // Nothing plausible was ever stored in this test process.
    assert_eq!(device_points_per_inch(), None);
    assert_eq!(estimated_points_per_inch(), DEFAULT_POINTS_PER_INCH);
}
