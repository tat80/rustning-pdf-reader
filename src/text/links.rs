//! Clickable links on a page. A `/Link` annotation whose `/A` action is a `/URI` opens that URI (http, https or
//! mailto only). One with a destination (`/Dest`, or a `/GoTo` action) jumps to it, landing the way a TOC entry does.
//!
//! The text thread extracts a page's links together with its glyph boxes (`search::send_page_chars`), so a page has
//! links exactly when its text data has been sent. Rects use the same space as `PageChar::rect`: PDF points, origin at
//! the top-left corner of the displayed page.

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::sync::Arc;

use eframe::egui;
use hayro::hayro_interpret::TransformExt;
use hayro::hayro_syntax::object::{Array, Dict, Object};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, Point};

use crate::app::PdfReaderApp;
use crate::text::outline::{Destination, OutlineContext, decode_pdf_text, destination_of};
use crate::text::search::TextRequest;
use crate::text::selection::pdf_point_unclamped;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LinkTarget {
    /// An http, https or mailto URI, handed to the system.
    Uri(String),
    /// A position inside this document.
    Dest(Destination),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageLink {
    /// Left, top, right, bottom in PDF points with the origin at the page's top-left corner.
    pub(crate) rect: [f32; 4],
    pub(crate) target: LinkTarget,
}

/// Links of each page whose text the text thread has sent, plus which pages were asked for.
#[derive(Default)]
pub(crate) struct PageLinks {
    by_page: HashMap<usize, Arc<[PageLink]>>,
    /// Pages already asked of the current text session, so each page is asked once per session.
    requested: HashSet<usize>,
    /// The text thread failed (the document could not be read, or it died). Stays set until the next document opens.
    unavailable: bool,
}

impl PageLinks {
    pub(crate) fn get(&self, page_index: usize) -> Option<&Arc<[PageLink]>> {
        self.by_page.get(&page_index)
    }

    pub(crate) fn insert(&mut self, page_index: usize, links: Arc<[PageLink]>) {
        self.by_page.insert(page_index, links);
    }

    /// A new text session asks again, since the old one's answers are gone with it.
    pub(crate) fn forget_requests(&mut self) {
        self.requested.clear();
    }
}

/// Links of one page, in `/Annots` order. Malformed annotations are skipped, never an error.
pub(crate) fn extract_page_links<'a>(
    page: &Page<'a>,
    context: &OutlineContext<'a>,
) -> Vec<PageLink> {
    let Some(annots) = page.raw().get::<Array<'a>>("Annots") else {
        return Vec::new();
    };
    let transform = page.initial_transform(true).to_kurbo();
    annots
        .iter::<Object<'a>>()
        .filter_map(|object| match object {
            Object::Dict(annot) => link_from_annotation(annot, transform, context),
            _ => None,
        })
        .collect()
}

fn link_from_annotation<'a>(
    annot: Dict<'a>,
    transform: Affine,
    context: &OutlineContext<'a>,
) -> Option<PageLink> {
    if !is_name(annot.get::<Object<'a>>("Subtype"), b"Link") {
        return None;
    }
    let pdf_rect = pdf_rect(annot.get::<Array<'a>>("Rect")?)?;
    let target = link_target(annot, context)?;
    Some(PageLink {
        rect: page_rect(pdf_rect, transform)?,
        target,
    })
}

/// A `/URI` action (openable schemes only) or else a destination. A `/URI` action that is not openable skips the link.
fn link_target<'a>(annot: Dict<'a>, context: &OutlineContext<'a>) -> Option<LinkTarget> {
    if let Some(action) = annot.get::<Dict<'a>>("A")
        && is_name(action.get::<Object<'a>>("S"), b"URI")
    {
        let uri = action.get::<hayro::hayro_syntax::object::String<'a>>("URI")?;
        return openable_uri(&decode_pdf_text(uri.as_bytes())).map(LinkTarget::Uri);
    }
    destination_of(annot, context).map(LinkTarget::Dest)
}

fn is_name(object: Option<Object<'_>>, name: &[u8]) -> bool {
    matches!(object, Some(Object::Name(found)) if found.as_ref() == name)
}

/// The four numbers of a PDF rectangle, normalized to left <= right and bottom <= top (PDF user space).
fn pdf_rect(array: Array<'_>) -> Option<[f32; 4]> {
    let items: Vec<Object<'_>> = array.iter::<Object<'_>>().collect();
    let [a, b, c, d] = items.as_slice() else {
        return None;
    };
    let (x0, y0, x1, y1) = (number(a)?, number(b)?, number(c)?, number(d)?);
    Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
}

fn number(object: &Object<'_>) -> Option<f32> {
    match object {
        Object::Number(number) => Some(number.as_f32()).filter(|value| value.is_finite()),
        _ => None,
    }
}

/// Maps a PDF rectangle into the displayed page's space with the page's initial transform (which flips the y axis,
/// so the origin is at the top-left). All four corners are mapped, so rotation and flips keep the rectangle right.
/// `None` when the result is empty or not finite.
pub(crate) fn page_rect(pdf_rect: [f32; 4], transform: Affine) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = pdf_rect.map(f64::from);
    let corners =
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| transform * Point::new(x, y));
    let mut rect = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for corner in corners {
        rect[0] = rect[0].min(corner.x);
        rect[1] = rect[1].min(corner.y);
        rect[2] = rect[2].max(corner.x);
        rect[3] = rect[3].max(corner.y);
    }
    let rect = rect.map(|value| value as f32);
    (rect[2] > rect[0] && rect[3] > rect[1]).then_some(rect)
}

/// The URI as given (trimmed) when it is http, https or mailto with something after the scheme. Other schemes and
/// URIs with control characters give `None`.
pub(crate) fn openable_uri(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.chars().any(char::is_control) {
        return None;
    }
    let lower = uri.to_ascii_lowercase();
    let body = ["https://", "http://", "mailto:"]
        .iter()
        .find_map(|scheme| lower.strip_prefix(scheme))?;
    (!body.is_empty()).then(|| uri.to_string())
}

/// The link under `point` (PDF points, top-left origin). Links later in `/Annots` are drawn on top, so the last one
/// containing the point wins. Edges count as inside.
pub(crate) fn link_at(links: &[PageLink], point: [f32; 2]) -> Option<&PageLink> {
    links.iter().rev().find(|link| {
        let [left, top, right, bottom] = link.rect;
        (left..=right).contains(&point[0]) && (top..=bottom).contains(&point[1])
    })
}

impl PdfReaderApp {
    /// Asks the text thread for the pages in view (and the margin around them) whose links are not known yet.
    /// The answers arrive in `poll_search`. Each page is asked once per text session. Failures are not retried,
    /// because a thread that cannot read the document would otherwise be respawned every frame.
    pub(crate) fn request_page_links(&mut self) {
        if !self.any_document_loaded || self.page_links.unavailable || self.page_sizes.is_empty() {
            return;
        }
        let first = self.wanted_pages.0;
        let last = self.wanted_pages.1.min(self.page_sizes.len() - 1);
        if first > last {
            return;
        }
        if (first..=last).all(|page| self.page_links.requested.contains(&page)) {
            return;
        }
        // Ensuring the session may start a new one, which clears the requested set, so the missing pages come after it.
        self.ensure_text_session();
        let missing: Vec<usize> = (first..=last)
            .filter(|page| !self.page_links.requested.contains(page))
            .collect();
        let Some(session) = self.text_session.as_ref() else {
            self.page_links.unavailable = true;
            return;
        };
        let mut failed = false;
        for page in missing {
            failed |= session.requests.send(TextRequest::Page(page)).is_err();
            self.page_links.requested.insert(page);
        }
        if failed {
            self.text_session = None;
            self.page_links.unavailable = true;
        }
    }

    /// Paints clickable links hyperlink-style: a translucent
    /// blue wash over the link area with a solid blue
    /// underline. The page texture itself cannot be recoloured,
    /// so the wash tints the text blue. No visited state.
    pub(crate) fn paint_links(&self, ui: &egui::Ui, page_index: usize, image_rect: egui::Rect) {
        let Some(links) = self.page_links.get(page_index) else {
            return;
        };
        let Some(&page_size) = self.page_sizes.get(page_index) else {
            return;
        };
        if page_size.0 <= 0.0 || page_size.1 <= 0.0 {
            return;
        }
        let blue = egui::Color32::from_rgb(0x1a, 0x5f, 0xd6);
        for link in links.iter() {
            let rect = self
                .view_rotation
                .pdf_rect_to_screen(link.rect, page_size, image_rect);
            ui.painter()
                .rect_filled(rect, 0.0, blue.gamma_multiply(0.18));
            let underline_y = rect.bottom() - 1.0;
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left(), underline_y),
                    egui::pos2(rect.right(), underline_y),
                ],
                egui::Stroke::new(1.5, blue),
            );
        }
    }

    /// Hover cursor and click activation for the links on one page image. Runs after the page's selection gesture.
    /// A click activates the link under the pointer. A drag never reaches here as a click, so it still scrolls.
    /// The release of a touch long-press (which selects text) and multi-touch (pinch) never activate a link.
    pub(crate) fn handle_link_gesture(
        &mut self,
        ctx: &egui::Context,
        page_index: usize,
        image_rect: egui::Rect,
        response: &egui::Response,
    ) {
        let Some(links) = self.page_links.get(page_index).cloned() else {
            return;
        };
        let Some(&page_size) = self.page_sizes.get(page_index) else {
            return;
        };
        if links.is_empty() || page_size.0 <= 0.0 || page_size.1 <= 0.0 {
            return;
        }
        let rotation = self.view_rotation;
        let to_page = |pos: egui::Pos2| pdf_point_unclamped(pos, image_rect, page_size, rotation);
        if response.hovered()
            && let Some(pos) = ctx.input(|input| input.pointer.hover_pos())
            && link_at(&links, to_page(pos)).is_some()
        {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if !response.clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let pinching = ctx.input(|input| input.multi_touch().is_some());
        if pinching || self.long_press.is_fired() || self.selection_handle_grabbed() {
            return;
        }
        let Some(pos) = response.interact_pointer_pos() else {
            return;
        };
        let Some(link) = link_at(&links, to_page(pos)) else {
            return;
        };
        match &link.target {
            LinkTarget::Uri(url) => open_uri(ctx, url),
            LinkTarget::Dest(dest) => {
                self.go_to_destination(dest.page_index, dest.left, dest.top);
            }
        }
    }
}

/// Opens an http, https or mailto URI outside the app. Desktop goes through egui. Android's egui backend drops
/// `OpenUrl` (see `android_picker::open_url_on_android`), so it asks the activity directly.
fn open_uri(ctx: &egui::Context, url: &str) {
    #[cfg(target_os = "android")]
    {
        let _ = ctx;
        crate::platform::android_picker::open_url_on_android(url);
    }
    #[cfg(not(target_os = "android"))]
    ctx.open_url(egui::OpenUrl::new_tab(url));
}

#[cfg(test)]
mod tests;
