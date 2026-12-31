//! Android touch selection: draggable handles at both ends of the selection, and the floating copy menu.
//!
//! The pure parts (handle geometry, which endpoint a press grabs, menu placement) are not Android-only, so the desktop
//! tests cover them. Everything that touches the screen or the pointer is Android-only, so desktop selection is unchanged.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use rustc_hash::FxHashMap as HashMap;

use eframe::egui;

use crate::app::PdfReaderApp;
use crate::scrolling::rotation::ViewRotation;
use crate::text::search::PageChar;
use crate::text::selection::{Endpoint, HandleGrab, TextPoint, TextSelection, char_index_at};
#[cfg(target_os = "android")]
use crate::text::selection::{page_at, pdf_point_in_view};

/// Radius of the drawn handle, in points. Its tip sits on the glyph, its disc hangs just below the line.
pub(crate) const HANDLE_RADIUS: f32 = 9.0;
/// A press within this distance of a handle's centre grabs it: a 24 pt target, large enough for a finger.
pub(crate) const HANDLE_HIT_RADIUS: f32 = 12.0;
/// Gap between the menu and the text it sits next to.
const MENU_GAP: f32 = 6.0;
/// Menu size assumed until it has been drawn once.
const MENU_ESTIMATE: egui::Vec2 = egui::vec2(180.0, 48.0);
const HANDLE_COLOR: egui::Color32 = egui::Color32::from_rgb(26, 115, 232);

/// One handle on screen: the glyph its endpoint sits on, and whether it is the start of the selection in reading order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HandleSpot {
    pub(crate) endpoint: Endpoint,
    pub(crate) is_start: bool,
    /// Screen rect of the glyph.
    pub(crate) glyph: egui::Rect,
}

impl HandleSpot {
    /// Where the handle touches the text: the glyph's outer edge at mid height (left edge for the start, right for the end).
    pub(crate) fn tip(&self) -> egui::Pos2 {
        let x = if self.is_start {
            self.glyph.min.x
        } else {
            self.glyph.max.x
        };
        egui::pos2(x, self.glyph.center().y)
    }

    /// Centre of the drawn disc, just below the line.
    pub(crate) fn centre(&self) -> egui::Pos2 {
        egui::pos2(self.tip().x, self.glyph.max.y + HANDLE_RADIUS)
    }
}

/// Whether the anchor comes first in reading order. Across pages the earlier page comes first. On one page the glyph
/// with the smaller index comes first, as `char_range` orders it; a tie keeps the anchor first.
pub(crate) fn anchor_is_first(
    anchor: TextPoint,
    focus: TextPoint,
    chars: Option<&[PageChar]>,
) -> bool {
    if anchor.page != focus.page {
        return anchor.page < focus.page;
    }
    let indices = chars.and_then(|chars| {
        Some((
            char_index_at(chars, anchor.point)?,
            char_index_at(chars, focus.point)?,
        ))
    });
    indices.is_none_or(|(anchor_index, focus_index)| anchor_index <= focus_index)
}

/// `handle_spots_in_view` for the unturned view.
#[cfg(test)]
pub(crate) fn handle_spots(
    selection: &TextSelection,
    page_rects: &HashMap<usize, egui::Rect>,
    page_sizes: &[(f32, f32)],
) -> Vec<HandleSpot> {
    handle_spots_in_view(selection, page_rects, page_sizes, ViewRotation::NONE)
}

/// The handles of `selection` that are on screen. `page_rects` and `page_sizes` are the drawn pages, and `rotation` is the
/// view turn they are drawn with; an endpoint whose page is not drawn, or whose glyph boxes have not arrived, has no handle.
pub(crate) fn handle_spots_in_view(
    selection: &TextSelection,
    page_rects: &HashMap<usize, egui::Rect>,
    page_sizes: &[(f32, f32)],
    rotation: ViewRotation,
) -> Vec<HandleSpot> {
    let anchor_chars = selection
        .pages
        .get(&selection.anchor.page)
        .map(|chars| &chars[..]);
    let anchor_first = anchor_is_first(selection.anchor, selection.focus, anchor_chars);
    [
        (Endpoint::Anchor, selection.anchor),
        (Endpoint::Focus, selection.focus),
    ]
    .into_iter()
    .filter_map(|(endpoint, point)| {
        let image_rect = *page_rects.get(&point.page)?;
        let (pdf_width, pdf_height) = *page_sizes.get(point.page)?;
        if pdf_width <= 0.0 || pdf_height <= 0.0 {
            return None;
        }
        let chars = selection.pages.get(&point.page)?;
        let glyph_pdf = chars[char_index_at(chars, point.point)?].rect?;
        let glyph = rotation.pdf_rect_to_screen(glyph_pdf, (pdf_width, pdf_height), image_rect);
        let is_start = match endpoint {
            Endpoint::Anchor => anchor_first,
            Endpoint::Focus => !anchor_first,
        };
        Some(HandleSpot {
            endpoint,
            is_start,
            glyph,
        })
    })
    .collect()
}

/// The handle a press lands on, and the endpoint it moves. Nearest disc within the hit radius wins; a tie keeps the
/// earlier spot.
pub(crate) fn grab_handle(spots: &[HandleSpot], press: egui::Pos2) -> Option<HandleGrab> {
    spots
        .iter()
        .filter_map(|spot| {
            let distance = spot.centre().distance(press);
            (distance <= HANDLE_HIT_RADIUS).then_some((spot, distance))
        })
        .reduce(|best, candidate| {
            if candidate.1 < best.1 {
                candidate
            } else {
                best
            }
        })
        .map(|(spot, _)| HandleGrab {
            endpoint: spot.endpoint,
            offset: press - spot.tip(),
        })
}

/// Top-left corner for the copy menu of `size`, or None when there is nothing to anchor it to.
/// Above the start glyph when that fits inside `bounds`; otherwise below the end glyph (or the start, if the end is
/// off screen), clear of the handle hanging there. Either way the menu is clamped inside `bounds`.
pub(crate) fn menu_top_left(
    bounds: egui::Rect,
    size: egui::Vec2,
    start: Option<egui::Rect>,
    end: Option<egui::Rect>,
) -> Option<egui::Pos2> {
    if let Some(start) = start {
        let top = start.min.y - MENU_GAP - size.y;
        if top >= bounds.min.y {
            return Some(clamp_inside(bounds, size, egui::pos2(start.min.x, top)));
        }
    }
    let below = end.or(start)?;
    let top = below.max.y + 2.0 * HANDLE_RADIUS + MENU_GAP;
    Some(clamp_inside(bounds, size, egui::pos2(below.min.x, top)))
}

/// Moves `pos` so a box of `size` lies inside `bounds`. If the box is larger than `bounds`, its top-left corner stays at
/// the bounds' top-left.
fn clamp_inside(bounds: egui::Rect, size: egui::Vec2, pos: egui::Pos2) -> egui::Pos2 {
    let max_x = (bounds.max.x - size.x).max(bounds.min.x);
    let max_y = (bounds.max.y - size.y).max(bounds.min.y);
    egui::pos2(
        pos.x.clamp(bounds.min.x, max_x),
        pos.y.clamp(bounds.min.y, max_y),
    )
}

#[cfg(target_os = "android")]
impl PdfReaderApp {
    /// Whether a touch at `pos` is on the selection chrome (handles or copy menu). Such a touch must not start a
    /// long-press or clear the selection.
    pub(crate) fn on_selection_chrome(&self, pos: egui::Pos2) -> bool {
        let Some(selection) = self.selection.as_ref() else {
            return false;
        };
        selection.menu_rect.is_some_and(|rect| rect.contains(pos))
            || grab_handle(&self.handle_spots(), pos).is_some()
    }
}

#[cfg(not(target_os = "android"))]
impl PdfReaderApp {
    /// Desktop has no selection handles or menu, so nothing is chrome.
    pub(crate) fn on_selection_chrome(&self, _pos: egui::Pos2) -> bool {
        false
    }
}

impl PdfReaderApp {
    /// True while a finger holds a selection handle. Page scrolling stays off until release.
    pub(crate) fn selection_handle_grabbed(&self) -> bool {
        self.selection
            .as_ref()
            .is_some_and(|selection| selection.handle_grab.is_some())
    }

    /// The handles of the current selection, as drawn this frame (or last frame, before the pages are drawn).
    #[cfg(target_os = "android")]
    pub(crate) fn handle_spots(&self) -> Vec<HandleSpot> {
        self.selection.as_ref().map_or_else(Vec::new, |selection| {
            handle_spots_in_view(
                selection,
                &self.page_rects,
                &self.page_sizes,
                self.view_rotation,
            )
        })
    }

    /// Starts a handle drag when a press lands on a handle. Runs in `logic`, before the pages scroll and read the
    /// pointer, so the press is already owned by the handle when the scroll reads it. Ends the drag on release.
    #[cfg(target_os = "android")]
    pub(crate) fn update_handle_grab(&mut self, ctx: &egui::Context) {
        let (pressed, held, multi, origin) = ctx.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.multi_touch().is_some(),
                input.pointer.press_origin(),
            )
        });
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.handle_grab.is_some())
        {
            if !held || multi {
                if let Some(selection) = self.selection.as_mut() {
                    selection.handle_grab = None;
                }
            }
            return;
        }
        if !pressed || multi {
            return;
        }
        let Some(origin) = origin else {
            return;
        };
        let Some(grab) = grab_handle(&self.handle_spots(), origin) else {
            return;
        };
        if let Some(selection) = self.selection.as_mut() {
            selection.handle_grab = Some(grab);
            selection.dragging = false;
            selection.menu_open = true;
            selection.menu_rect = None;
        }
    }

    /// Moves the grabbed endpoint to the character under the finger (same hit-testing as the selection drag, across
    /// pages). The endpoint is the one held, so it may pass the other end; the selection then flips by reading order.
    #[cfg(target_os = "android")]
    pub(crate) fn update_handle_drag(&mut self, ctx: &egui::Context) {
        let (held, multi, pos) = ctx.input(|input| {
            (
                input.pointer.primary_down(),
                input.multi_touch().is_some(),
                input.pointer.latest_pos(),
            )
        });
        let Some(grab) = self
            .selection
            .as_ref()
            .and_then(|selection| selection.handle_grab)
        else {
            return;
        };
        let Some(pos) = pos.filter(|_| held && !multi) else {
            return;
        };
        let target = pos - grab.offset;
        let Some(page) = page_at(&self.page_rects, target) else {
            return;
        };
        let (Some(&image_rect), Some(&page_size)) =
            (self.page_rects.get(&page), self.page_sizes.get(page))
        else {
            return;
        };
        if page_size.0 <= 0.0 || page_size.1 <= 0.0 {
            return;
        }
        let point = TextPoint {
            page,
            point: pdf_point_in_view(target, image_rect, page_size, self.view_rotation),
        };
        if let Some(selection) = self.selection.as_mut() {
            match grab.endpoint {
                Endpoint::Anchor => selection.anchor = point,
                Endpoint::Focus => selection.focus = point,
            }
        }
        self.request_selection_pages();
    }

    /// Draws the two handles. They sit on top of the page content, and touches on them belong to the handles.
    #[cfg(target_os = "android")]
    pub(crate) fn paint_selection_handles(&self, ui: &egui::Ui) {
        let painter = ui.painter();
        for spot in self.handle_spots() {
            let tip = spot.tip();
            let centre = spot.centre();
            painter.line_segment(
                [tip, egui::pos2(centre.x, centre.y - HANDLE_RADIUS)],
                egui::Stroke::new(2.0, HANDLE_COLOR),
            );
            painter.circle_filled(centre, HANDLE_RADIUS, HANDLE_COLOR);
        }
    }

    /// Shows the copy menu for a non-empty selection once no drag is in progress. Copy copies the text and closes the
    /// menu; 選択解除 clears the selection the same way a tap does. Runs after the toolbar, so its rect is current.
    #[cfg(target_os = "android")]
    pub(crate) fn show_selection_menu(&mut self, ctx: &egui::Context) {
        let open = self.selection.as_ref().is_some_and(|selection| {
            selection.menu_open && !selection.dragging && selection.handle_grab.is_none()
        });
        let has_text = open && self.selection_copy_text().is_some();
        let spots = if has_text {
            self.handle_spots()
        } else {
            Vec::new()
        };
        let start = spots
            .iter()
            .find(|spot| spot.is_start)
            .map(|spot| spot.glyph);
        let end = spots
            .iter()
            .find(|spot| !spot.is_start)
            .map(|spot| spot.glyph);
        let bounds = self.dialog_bounds(ctx);
        let size = self
            .selection
            .as_ref()
            .and_then(|selection| selection.menu_rect)
            .map_or(MENU_ESTIMATE, |rect| rect.size());
        let placed = has_text
            .then(|| menu_top_left(bounds, size, start, end))
            .flatten();
        let Some(pos) = placed else {
            if let Some(selection) = self.selection.as_mut() {
                selection.menu_rect = None;
            }
            return;
        };

        let language = self.language;
        let mut copy = false;
        let mut clear = false;
        let area = egui::Area::new(egui::Id::unique("selection-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .constrain_to(bounds)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        copy = ui.button(language.tr("コピー", "Copy")).clicked();
                        clear = ui
                            .button(language.tr("選択解除", "Clear selection"))
                            .clicked();
                    });
                });
            });
        if let Some(selection) = self.selection.as_mut() {
            selection.menu_rect = Some(area.response.rect);
        }
        if copy {
            self.copy_selection(ctx);
            if let Some(selection) = self.selection.as_mut() {
                selection.menu_open = false;
            }
        }
        if clear {
            self.selection = None;
            self.release_text_session_if_unused();
        }
    }
}

#[cfg(test)]
mod tests;
