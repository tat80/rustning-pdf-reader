use crate::scrolling::layout::PageSpacing;

/// Visual spacing for pages. Changing these values restyles the viewer
/// without touching the page geometry in `layout`.
pub(crate) const PAGE_SPACING: PageSpacing = PageSpacing {
    vertical_top: 24.0,
    label_row: 24.0,
    vertical_bottom: 12.0,
    horizontal_margin: 24.0,
};
