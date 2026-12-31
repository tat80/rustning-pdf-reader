use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
pub(crate) use std::ops::Range;
pub(crate) use std::sync::Arc;

pub(crate) use eframe::egui;

pub(crate) use crate::app::PdfReaderApp;
pub(crate) use crate::scrolling::long_press::LongPressEvent;
pub(crate) use crate::scrolling::rotation::ViewRotation;
pub(crate) use crate::text::search::{PageChar, TextRequest, merge_line_rects};

const SELECTION_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(14, 39, 81, 90);

/// A point on one page, in PDF points with the origin at the page's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextPoint {
    pub(crate) page: usize,
    pub(crate) point: [f32; 2],
}

/// Which end of the selection a point is: the anchor (where it started) or the focus (where it is now).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Endpoint {
    Anchor,
    Focus,
}

/// A touch on a selection handle (Android). The endpoint it moves is the one held, not whichever comes first in reading order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HandleGrab {
    pub(crate) endpoint: Endpoint,
    /// Press position minus the handle's tip at the press, so the tip keeps its distance from the finger.
    pub(crate) offset: egui::Vec2,
}

/// Text selection that may span several pages.
/// Points are PDF points, so the selection survives zoom changes and scrolling; only the drawing scale changes.
pub(crate) struct TextSelection {
    pub(crate) anchor: TextPoint,
    pub(crate) focus: TextPoint,
    /// The primary button is held after a drag that started on the anchor page.
    pub(crate) dragging: bool,
    /// Screen position of the pointer during the drag. It is mapped to a page once this frame's page rects are known.
    pub(crate) pointer: Option<egui::Pos2>,
    /// Glyph boxes by page index, filled in as the text thread answers.
    pub(crate) pages: HashMap<usize, Arc<[PageChar]>>,
    /// Pages already asked of the text thread, so a failing thread is not asked again every frame.
    pub(crate) requested: HashSet<usize>,
    /// A finger holds one of the handles (Android). The endpoint follows the finger until release.
    pub(crate) handle_grab: Option<HandleGrab>,
    /// The floating copy menu is open (Android). Copy closes it; a new selection or a handle drag opens it again.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) menu_open: bool,
    /// Last drawn rect of the copy menu (Android). Touches on it do not start or clear a selection.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) menu_rect: Option<egui::Rect>,
    /// A select-all is waiting for the glyph boxes of its first and last pages. Then the endpoints move onto their first and last glyphs.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub(crate) snap_to_glyphs: bool,
}

impl TextSelection {
    pub(crate) fn new(anchor: TextPoint) -> Self {
        Self {
            anchor,
            focus: anchor,
            dragging: false,
            pointer: None,
            pages: HashMap::default(),
            requested: HashSet::default(),
            handle_grab: None,
            menu_open: true,
            menu_rect: None,
            snap_to_glyphs: false,
        }
    }
}

/// Index of the glyph under `point` (PDF points). If no glyph contains it, the nearest glyph wins.
/// Virtual spaces have no box and are never returned.
pub(crate) fn char_index_at(chars: &[PageChar], point: [f32; 2]) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (index, page_char) in chars.iter().enumerate() {
        let Some([left, top, right, bottom]) = page_char.rect else {
            continue;
        };
        let dx = (left - point[0]).max(point[0] - right).max(0.0);
        let dy = (top - point[1]).max(point[1] - bottom).max(0.0);
        let distance = dx * dx + dy * dy;
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((index, distance));
        }
    }
    best.map(|(index, _)| index)
}

/// Character range from the glyph under `anchor` through the glyph under `focus`, in either order.
pub(crate) fn char_range(
    chars: &[PageChar],
    anchor: [f32; 2],
    focus: [f32; 2],
) -> Option<Range<usize>> {
    let start = char_index_at(chars, anchor)?;
    let end = char_index_at(chars, focus)?;
    Some(start.min(end)..start.max(end) + 1)
}

/// Anchor and focus in reading order: the point on the earlier page comes first.
/// Within one page the order is settled by glyph index in `char_range`.
pub(crate) fn ordered_points(anchor: TextPoint, focus: TextPoint) -> (TextPoint, TextPoint) {
    if focus.page < anchor.page {
        (focus, anchor)
    } else {
        (anchor, focus)
    }
}

/// Glyph range of `page` covered by the selection from `first` to `last` (in reading order).
/// The first page runs from its start point to its end, the last page from its start to the end point,
/// and pages in between are selected in full. None when the page is outside the selection or has no glyph box there.
pub(crate) fn span_on_page(
    first: TextPoint,
    last: TextPoint,
    page: usize,
    chars: &[PageChar],
) -> Option<Range<usize>> {
    if page < first.page || page > last.page {
        return None;
    }
    if first.page == last.page {
        return char_range(chars, first.point, last.point);
    }
    if page == first.page {
        let start = char_index_at(chars, first.point)?;
        return Some(start..chars.len());
    }
    if page == last.page {
        let end = char_index_at(chars, last.point)?;
        return Some(0..end + 1);
    }
    Some(0..chars.len())
}

/// Glyph ranges of the selected pages that have their glyph boxes, in reading order.
/// Pages whose boxes have not arrived yet are left out.
pub(crate) fn selected_spans(
    first: TextPoint,
    last: TextPoint,
    pages: &HashMap<usize, Arc<[PageChar]>>,
) -> Vec<(usize, Range<usize>)> {
    (first.page..=last.page)
        .filter_map(|page| {
            let chars = pages.get(&page)?;
            Some((page, span_on_page(first, last, page, chars)?))
        })
        .collect()
}

/// Text of all spans in order, one line per page. Pages with no selected text add no line.
pub(crate) fn selected_text_across(
    spans: &[(usize, Range<usize>)],
    pages: &HashMap<usize, Arc<[PageChar]>>,
) -> String {
    spans
        .iter()
        .filter_map(|(page, range)| {
            let chars = pages.get(page)?;
            let text = selected_text(chars, range.clone());
            (!text.is_empty()).then_some(text)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Text inside `range`, keeping virtual spaces between glyphs and trimming them at both ends.
pub(crate) fn selected_text(chars: &[PageChar], range: Range<usize>) -> String {
    let (start, end) = clamp_range(chars.len(), range);
    chars[start..end]
        .iter()
        .map(|page_char| page_char.ch)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Highlight boxes for the glyphs in `range`, merged per line.
pub(crate) fn selection_rects(chars: &[PageChar], range: Range<usize>) -> Vec<[f32; 4]> {
    let (start, end) = clamp_range(chars.len(), range);
    merge_line_rects(
        chars[start..end]
            .iter()
            .filter_map(|page_char| page_char.rect)
            .collect(),
    )
}

/// Centre of the first glyph with a box, in reading order. Virtual spaces have no box and are skipped.
#[cfg(not(target_os = "android"))]
pub(super) fn first_glyph_point(chars: &[PageChar]) -> Option<[f32; 2]> {
    chars.iter().find_map(|page_char| {
        let [left, top, right, bottom] = page_char.rect?;
        Some([(left + right) * 0.5, (top + bottom) * 0.5])
    })
}

/// Centre of the last glyph with a box, in reading order.
#[cfg(not(target_os = "android"))]
pub(super) fn last_glyph_point(chars: &[PageChar]) -> Option<[f32; 2]> {
    chars.iter().rev().find_map(|page_char| {
        let [left, top, right, bottom] = page_char.rect?;
        Some([(left + right) * 0.5, (top + bottom) * 0.5])
    })
}

/// Anchor and focus that cover all text from the first glyph of the anchor's page through the last glyph of the focus's page.
/// `first_chars` are the glyphs of the anchor's page and `last_chars` those of the focus's page. A page with no glyph boxes keeps its point.
#[cfg(not(target_os = "android"))]
pub(crate) fn whole_text_points(
    anchor: TextPoint,
    focus: TextPoint,
    first_chars: &[PageChar],
    last_chars: &[PageChar],
) -> (TextPoint, TextPoint) {
    let anchor = TextPoint {
        point: first_glyph_point(first_chars).unwrap_or(anchor.point),
        ..anchor
    };
    let focus = TextPoint {
        point: last_glyph_point(last_chars).unwrap_or(focus.point),
        ..focus
    };
    (anchor, focus)
}

pub(super) fn clamp_range(len: usize, range: Range<usize>) -> (usize, usize) {
    let end = range.end.min(len);
    (range.start.min(end), end)
}

/// Page whose drawn rect contains `pos`. Otherwise the nearest drawn page, so a pointer in the gap
/// between pages, or beyond the first and last page, still maps to a page. Ties go to the lower index.
pub(crate) fn page_at(rects: &HashMap<usize, egui::Rect>, pos: egui::Pos2) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (&page, rect) in rects {
        let dx = (rect.min.x - pos.x).max(pos.x - rect.max.x).max(0.0);
        let dy = (rect.min.y - pos.y).max(pos.y - rect.max.y).max(0.0);
        let distance = dx * dx + dy * dy;
        let better = match best {
            None => true,
            Some((best_page, best_distance)) => {
                distance < best_distance || (distance == best_distance && page < best_page)
            }
        };
        if better {
            best = Some((page, distance));
        }
    }
    best.map(|(page, _)| page)
}

/// Maps a pointer position on the displayed page image to PDF points, clamped to the page. `rotation` is the view turn
/// the image was drawn with.
pub(crate) fn pdf_point_in_view(
    pos: egui::Pos2,
    image_rect: egui::Rect,
    (pdf_width, pdf_height): (f32, f32),
    rotation: ViewRotation,
) -> [f32; 2] {
    let [x, y] = pdf_point_unclamped(pos, image_rect, (pdf_width, pdf_height), rotation);
    [x.clamp(0.0, pdf_width), y.clamp(0.0, pdf_height)]
}

/// `pdf_point_in_view` for the unturned view.
#[cfg(test)]
pub(crate) fn pdf_point(pos: egui::Pos2, image_rect: egui::Rect, pdf_size: (f32, f32)) -> [f32; 2] {
    pdf_point_in_view(pos, image_rect, pdf_size, ViewRotation::NONE)
}

/// `pdf_point_in_view` without the clamp, so a position outside the page keeps coordinates outside the page. Link hit-tests use it.
pub(crate) fn pdf_point_unclamped(
    pos: egui::Pos2,
    image_rect: egui::Rect,
    pdf_size: (f32, f32),
    rotation: ViewRotation,
) -> [f32; 2] {
    rotation.screen_to_pdf_unclamped(pos, image_rect, pdf_size)
}

/// Whether a selection gesture owns a drag, so it must not scroll the view.
/// Desktop selection mode owns drags that start on a page. A fired touch long-press owns its whole gesture,
/// and so does a press on a selection handle (Android). Every other drag scrolls.
pub(crate) fn selection_owns_drag(
    mode_on: bool,
    long_press_fired: bool,
    handle_grabbed: bool,
    origin_on_page: bool,
) -> bool {
    long_press_fired || handle_grabbed || (mode_on && origin_on_page)
}

/// The page whose drawn rect contains `pos`, if any.
pub(crate) fn page_containing(
    rects: &HashMap<usize, egui::Rect>,
    pos: egui::Pos2,
) -> Option<usize> {
    rects
        .iter()
        .find(|(_, rect)| rect.contains(pos))
        .map(|(&page, _)| page)
}

/// Whether this frame's events ask for a copy of the page selection. A focused text field keeps its own copy, so it wins.
pub(crate) fn selection_copy_requested(events: &[egui::Event], text_focused: bool) -> bool {
    !text_focused
        && events
            .iter()
            .any(|event| matches!(event, egui::Event::Copy))
}

/// Takes keyboard focus from a text field. egui only takes focus away on a click, so a page drag would leave the
/// search field focused, and Ctrl+C would then go to the field instead of the page selection.
pub(super) fn surrender_text_focus(ctx: &egui::Context) {
    if !ctx.text_edit_focused() {
        return;
    }
    ctx.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
}

/// Puts `text` on the system clipboard. Android has no egui clipboard backend, so it goes through the activity there;
/// everywhere else it is egui's own copy.
pub(super) fn copy_to_clipboard(ctx: &egui::Context, text: String) {
    #[cfg(target_os = "android")]
    {
        let _ = ctx;
        crate::platform::android_picker::copy_text_to_android_clipboard(&text);
    }
    #[cfg(not(target_os = "android"))]
    ctx.copy_text(text);
}

mod gesture;

#[cfg(test)]
mod tests;
