use super::*;

#[test]
fn packed_wanted_range_contains_its_pages() {
    let packed = pack_wanted_range((3, 7));
    assert!(!range_contains(packed, 2));
    assert!(range_contains(packed, 3));
    assert!(range_contains(packed, 7));
    assert!(!range_contains(packed, 8));
    assert!(range_contains(pack_wanted_range((0, 0)), 0));
    assert!(!range_contains(pack_wanted_range((0, 0)), 1));
}
