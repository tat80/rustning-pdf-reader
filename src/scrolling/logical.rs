//! Logical scroll space, decoupled from the layout on screen.
//!
//! The whole document along the scroll axis (page spans plus the
//! gaps between them) is normalized to `0.0..=1.0` in `f64`, and
//! each page head carries a virtual anchor in that space. Scroll
//! control decisions (which page a step starts from, where the
//! slider sits, which page a position names) are made here first;
//! the layout only converts the decided logical position to a
//! pixel offset for display, and converts a user-scrolled offset
//! back. Mixing the two is what made stepping skip or stall when
//! several pages fit on screen: the centre-labelled page and the
//! head-anchored position disagree by more than a page then.

/// Normalized anchors for `page_count` pages whose head offsets
/// are `starts` within a content span of `content_span`.
/// Anchors are clamped into `0.0..=1.0`; order follows the pages,
/// so in RTL horizontal mode they decrease.
pub(crate) fn page_anchors(
    page_count: usize,
    start: impl Fn(usize) -> f32,
    content_span: f32,
) -> Vec<f64> {
    if content_span <= 0.0 {
        return vec![0.0; page_count];
    }
    (0..page_count)
        .map(|page| (start(page) as f64 / content_span as f64).clamp(0.0, 1.0))
        .collect()
}

/// Logical position of a pixel offset within the content span.
pub(crate) fn logical_of_offset(offset: f32, content_span: f32) -> f64 {
    if content_span <= 0.0 {
        return 0.0;
    }
    (offset as f64 / content_span as f64).clamp(0.0, 1.0)
}

/// Page whose head anchor is nearest the logical position: the
/// page a step starts from, independent of how many pages fit
/// on screen or which page sits at the viewport centre.
pub(crate) fn nearest_anchor_page(anchors: &[f64], logical: f64) -> Option<usize> {
    anchors
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - logical).abs().total_cmp(&(*b - logical).abs()))
        .map(|(page, _)| page)
}

#[cfg(test)]
mod tests;
