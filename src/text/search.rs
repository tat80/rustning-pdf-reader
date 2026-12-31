use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;

use eframe::egui;

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect};

use crate::text::links::{LinkTarget, PageLink, extract_page_links};
use crate::text::outline::OutlineContext;

pub(crate) struct SearchHit {
    pub(crate) page_index: usize,
    /// Left, top, right, bottom in PDF points with the origin at the page's top-left corner.
    pub(crate) rects: Vec<[f32; 4]>,
}

pub(crate) struct SearchRequest {
    pub(crate) search_id: u64,
    pub(crate) query: String,
    pub(crate) match_case: bool,
}

/// Requests for the text thread. Search and text selection share its document and per-page glyph cache.
pub(crate) enum TextRequest {
    Search(SearchRequest),
    /// Glyph boxes of one page, for text selection.
    Page(usize),
}

/// Where a search is in the document. `page_index` is the page being scanned, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SearchProgress {
    pub(crate) page_index: usize,
    pub(crate) total_pages: usize,
}

pub(crate) enum SearchEvent {
    /// Sent once when the scanned page changes, before that page's hits. Hits still arrive only in `Finished`.
    Progress {
        search_id: u64,
        progress: SearchProgress,
    },
    Finished {
        search_id: u64,
        hits: Vec<SearchHit>,
    },
    /// The glyph boxes of a page and its links. Both come from the same request, so links exist for a page exactly
    /// when its text does.
    PageChars {
        page_index: usize,
        chars: Arc<[PageChar]>,
        links: Arc<[PageLink]>,
    },
    Unavailable,
}

/// Sends search events to the UI thread and wakes egui, which may otherwise sleep until the
/// next input. Mirrors the render pool's result sender: every producer thread holds the
/// repaint context and requests a repaint when it posts a result, so the UI never has to
/// poll a timer to notice search results.
#[derive(Clone)]
struct EventSender {
    tx: mpsc::Sender<SearchEvent>,
    repaint: egui::Context,
}

impl EventSender {
    fn send(&self, event: SearchEvent) -> Result<(), mpsc::SendError<SearchEvent>> {
        let result = self.tx.send(event);
        self.repaint.request_repaint();
        result
    }
}

/// App-side handle; dropping it closes the request channel, which ends the text thread.
pub(crate) struct TextSession {
    pub(crate) requests: mpsc::Sender<TextRequest>,
    pub(crate) events: mpsc::Receiver<SearchEvent>,
}

/// Starts a text thread that owns its own copies of the document set, independent of the
/// render thread. It exits when the session is dropped, and reports `Unavailable` if any
/// document cannot be loaded or the thread panics.
pub(crate) fn open_session(
    documents: Vec<(PathBuf, Option<String>)>,
    repaint: egui::Context,
) -> TextSession {
    let (requests, request_rx) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    let sender = EventSender {
        tx: event_tx,
        repaint,
    };
    thread::spawn(move || {
        let outcome =
            panic::catch_unwind(AssertUnwindSafe(|| run(documents, &request_rx, &sender)));
        if outcome.is_err() {
            let _ = sender.send(SearchEvent::Unavailable);
        }
    });
    TextSession { requests, events }
}

enum Aborted {
    Superseded,
    Closed,
}

/// One document of the set on the text thread, with the glyph boxes of its pages and the
/// global index of its first page.
struct DocText {
    pdf: Pdf,
    base: usize,
    /// ページごとの文字列は初回の検索や選択で作り、以降は再利用する。
    page_chars: Vec<Option<Arc<[PageChar]>>>,
}

/// Loads every document of the set. If any fails, the session reports `Unavailable` and ends,
/// like a single unreadable document always has.
fn load_documents(
    documents: &[(PathBuf, Option<String>)],
    events: &EventSender,
) -> Option<Vec<DocText>> {
    let mut docs = Vec::new();
    let mut base = 0;
    for (path, password) in documents {
        let document = std::fs::read(path).ok().and_then(|bytes| {
            Pdf::new_with_password(bytes, password.as_deref().unwrap_or("")).ok()
        });
        let Some(document) = document else {
            let _ = events.send(SearchEvent::Unavailable);
            return None;
        };
        let count = document.pages().len();
        docs.push(DocText {
            page_chars: (0..count).map(|_| None).collect(),
            pdf: document,
            base,
        });
        base += count;
    }
    if docs.is_empty() {
        let _ = events.send(SearchEvent::Unavailable);
        return None;
    }
    Some(docs)
}

fn run(
    documents: Vec<(PathBuf, Option<String>)>,
    requests: &mpsc::Receiver<TextRequest>,
    events: &EventSender,
) {
    let Some(mut docs) = load_documents(&documents, events) else {
        return;
    };
    let mut next: Option<TextRequest> = None;
    loop {
        let request = match next.take() {
            Some(request) => request,
            None => match requests.recv() {
                Ok(request) => request,
                Err(_) => return,
            },
        };
        let request = match request {
            TextRequest::Search(request) => request,
            TextRequest::Page(page_index) => {
                if !answer_page(&mut docs, page_index, events) {
                    return;
                }
                continue;
            }
        };
        match search_all(
            &mut docs,
            request.search_id,
            &request.query,
            request.match_case,
            requests,
            events,
            &mut next,
        ) {
            Ok(hits) => {
                if events
                    .send(SearchEvent::Finished {
                        search_id: request.search_id,
                        hits,
                    })
                    .is_err()
                {
                    return;
                }
            }
            Err(Aborted::Superseded) => continue,
            Err(Aborted::Closed) => return,
        }
    }
}

/// Which document a global page belongs to, and its index inside that document.
fn locate(docs: &[DocText], global: usize) -> Option<(usize, usize)> {
    docs.iter()
        .position(|doc| global >= doc.base && global < doc.base + doc.page_chars.len())
        .map(|index| (index, global - docs[index].base))
}

/// Answers a glyph-box request for a global page. Returns false when the app side has gone.
fn answer_page(docs: &mut [DocText], global: usize, events: &EventSender) -> bool {
    let Some((index, local)) = locate(docs, global) else {
        return true;
    };
    let doc = &mut docs[index];
    let base = doc.base;
    send_page_chars(&doc.pdf, &mut doc.page_chars, local, global, base, events)
}

/// Searches every document of the set in order. Page indices in progress reports and hits
/// are global (the document's base plus the page's index inside it).
fn search_all(
    docs: &mut [DocText],
    search_id: u64,
    query: &str,
    match_case: bool,
    requests: &mpsc::Receiver<TextRequest>,
    events: &EventSender,
    next: &mut Option<TextRequest>,
) -> Result<Vec<SearchHit>, Aborted> {
    let needle = needle_for(query, match_case);
    let total_pages: usize = docs.iter().map(|doc| doc.page_chars.len()).sum();
    let mut hits = Vec::new();
    for index in 0..docs.len() {
        let base = docs[index].base;
        for local in 0..docs[index].page_chars.len() {
            match requests.try_recv() {
                // Page requests are answered in between so that selection does not wait for the whole search.
                Ok(TextRequest::Page(page)) => {
                    if !answer_page(docs, page, events) {
                        return Err(Aborted::Closed);
                    }
                }
                Ok(request @ TextRequest::Search(_)) => {
                    *next = Some(request);
                    return Err(Aborted::Superseded);
                }
                Err(mpsc::TryRecvError::Disconnected) => return Err(Aborted::Closed),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            let progress = SearchProgress {
                page_index: base + local,
                total_pages,
            };
            if events
                .send(SearchEvent::Progress {
                    search_id,
                    progress,
                })
                .is_err()
            {
                return Err(Aborted::Closed);
            }
            let doc = &mut docs[index];
            let Some(chars) = page_chars_cached(&doc.pdf, &mut doc.page_chars, local) else {
                continue;
            };
            for rects in find_matches(&chars, &needle, match_case) {
                hits.push(SearchHit {
                    page_index: base + local,
                    rects,
                });
            }
        }
    }
    Ok(hits)
}

/// The characters to search for. Without `match_case` both sides go through `fold_char`, so
/// the query is folded per character exactly like the page text (see `fold_char`).
fn needle_for(query: &str, match_case: bool) -> Vec<char> {
    if match_case {
        query.chars().collect()
    } else {
        query.chars().flat_map(fold_char).collect()
    }
}

/// Case-insensitive form of one character. Lowercases per character, then maps final sigma
/// to sigma: `str::to_lowercase` would turn a word-final Σ into ς while the page text gives σ,
/// so a query like "ΟΔΟΣ" would otherwise miss its own text.
fn fold_char(ch: char) -> impl Iterator<Item = char> {
    ch.to_lowercase()
        .map(|lower| if lower == 'ς' { 'σ' } else { lower })
}

/// Sends the glyph boxes of one page. `local_index` addresses the page inside `document`;
/// the event and the link destinations are reported in global page indices (`base` is the
/// document's first global page). Returns false when the app side has gone.
fn send_page_chars(
    document: &Pdf,
    page_chars: &mut [Option<Arc<[PageChar]>>],
    local_index: usize,
    global_index: usize,
    base: usize,
    events: &EventSender,
) -> bool {
    let Some(chars) = page_chars_cached(document, page_chars, local_index) else {
        return true;
    };
    let mut links = page_links(document, local_index);
    for link in &mut links {
        if let LinkTarget::Dest(destination) = &mut link.target {
            destination.page_index += base;
        }
    }
    let links: Arc<[PageLink]> = links.into();
    events
        .send(SearchEvent::PageChars {
            page_index: global_index,
            chars,
            links,
        })
        .is_ok()
}

/// Links of one page. They are read from the document on each request, which is cheap next to the glyph extraction
/// that the same request may need, so they are not cached.
fn page_links(document: &Pdf, page_index: usize) -> Vec<PageLink> {
    let Some(context) = OutlineContext::new(document) else {
        return Vec::new();
    };
    let pages = document.pages();
    let Some(page) = pages.get(page_index) else {
        return Vec::new();
    };
    extract_page_links(page, &context)
}

/// Glyph boxes of one page, extracted on first use and kept in `page_chars`.
fn page_chars_cached(
    document: &Pdf,
    page_chars: &mut [Option<Arc<[PageChar]>>],
    page_index: usize,
) -> Option<Arc<[PageChar]>> {
    let slot = page_chars.get_mut(page_index)?;
    if slot.is_none() {
        let pages = document.pages();
        let page = pages.get(page_index)?;
        *slot = Some(extract_page_chars(page).into());
    }
    slot.clone()
}

#[derive(Clone)]
pub(crate) struct PageChar {
    pub(crate) ch: char,
    /// `None` for virtual spaces inserted between glyphs, which have no position.
    /// Otherwise left, top, right, bottom in PDF points with the origin at the page's top-left corner.
    pub(crate) rect: Option<[f32; 4]>,
}

fn extract_page_chars(page: &Page<'_>) -> Vec<PageChar> {
    let cache = InterpreterCache::new();
    let mut collector = TextCollector { chars: Vec::new() };
    let crop = page.intersected_crop_box();
    let bbox = Rect::new(crop.x0, crop.y0, crop.x1, crop.y1);
    let mut context = Context::new(
        page.initial_transform(true).to_kurbo(),
        bbox,
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    interpret_page(page, &mut context, &mut collector);
    insert_virtual_spaces(collector.chars)
}

/// Collects glyphs drawn as fill or invisible text (OCR layers) and ignores everything else.
struct TextCollector {
    chars: Vec<PageChar>,
}

impl<'a> Device<'a> for TextCollector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(
        &mut self,
        run: &GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        draw_mode: &DrawMode,
    ) {
        if matches!(draw_mode, DrawMode::Stroke(_)) {
            return;
        }
        for positioned in run.glyphs() {
            let Some(unicode) = positioned.as_unicode() else {
                continue;
            };
            let advance = match &**positioned {
                Glyph::Outline(glyph) => glyph.advance_width(),
                Glyph::Type3(glyph) => glyph.advance_width(),
            }
            .unwrap_or(500.0);
            // グリフ空間（1000単位）の枠をデバイス座標へ変換して、ページ上の矩形を求める。
            let transform: Affine = props.transform * positioned.transform();
            let corners = [
                Point::new(0.0, -200.0),
                Point::new(f64::from(advance), -200.0),
                Point::new(f64::from(advance), 800.0),
                Point::new(0.0, 800.0),
            ]
            .map(|corner| transform * corner);
            let rect = corners.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[left, top, right, bottom], point| {
                    [
                        left.min(point.x as f32),
                        top.min(point.y as f32),
                        right.max(point.x as f32),
                        bottom.max(point.y as f32),
                    ]
                },
            );
            let text = match unicode {
                BfString::Char(ch) => ch.to_string(),
                BfString::String(text) => text,
            };
            for ch in text.chars() {
                self.chars.push(PageChar {
                    ch,
                    rect: Some(rect),
                });
            }
        }
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Adds a virtual space at line breaks and large horizontal gaps so that queries spanning
/// words still match. Spaces are not added next to existing whitespace.
fn insert_virtual_spaces(chars: Vec<PageChar>) -> Vec<PageChar> {
    let mut out: Vec<PageChar> = Vec::with_capacity(chars.len());
    let mut previous: Option<[f32; 4]> = None;
    for page_char in chars {
        if let (Some(prev), Some(rect)) = (previous, page_char.rect) {
            let height = (prev[3] - prev[1]).max(rect[3] - rect[1]).max(1.0);
            let center_shift = ((prev[1] + prev[3]) - (rect[1] + rect[3])).abs() / 2.0;
            let same_line = center_shift < height * 0.5;
            let gap = rect[0] - prev[2];
            let next_to_space = page_char.ch.is_whitespace()
                || out.last().is_some_and(|last| last.ch.is_whitespace());
            if !next_to_space && (!same_line || gap > height * 0.25) {
                out.push(PageChar {
                    ch: ' ',
                    rect: None,
                });
            }
        }
        if page_char.rect.is_some() {
            previous = page_char.rect;
        }
        out.push(page_char);
    }
    out
}

/// Finds non-overlapping matches and returns one rect list per match.
/// Without `match_case`, both the page text and `needle` are compared after `fold_char`.
fn find_matches(chars: &[PageChar], needle: &[char], match_case: bool) -> Vec<Vec<[f32; 4]>> {
    let mut haystack = Vec::new();
    let mut owner = Vec::new();
    for (index, page_char) in chars.iter().enumerate() {
        if match_case {
            haystack.push(page_char.ch);
            owner.push(index);
        } else {
            for folded in fold_char(page_char.ch) {
                haystack.push(folded);
                owner.push(index);
            }
        }
    }
    let mut matches = Vec::new();
    if needle.is_empty() || haystack.len() < needle.len() {
        return matches;
    }
    let mut start = 0;
    while start + needle.len() <= haystack.len() {
        let end = start + needle.len();
        if haystack[start..end] == *needle {
            let mut rects = Vec::new();
            let mut last_index = None;
            for &index in &owner[start..end] {
                if last_index != Some(index) {
                    if let Some(rect) = chars[index].rect {
                        rects.push(rect);
                    }
                    last_index = Some(index);
                }
            }
            matches.push(merge_line_rects(rects));
            start = end;
        } else {
            start += 1;
        }
    }
    matches
}

/// Unions consecutive rects that sit on the same line into one box per line segment.
pub(crate) fn merge_line_rects(rects: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    let mut merged: Vec<[f32; 4]> = Vec::new();
    for rect in rects {
        if let Some(last) = merged.last_mut() {
            let height = (last[3] - last[1]).min(rect[3] - rect[1]);
            let vertical_overlap = last[3].min(rect[3]) - last[1].max(rect[1]);
            let horizontal_gap = (rect[0] - last[2]).max(last[0] - rect[2]);
            if height > 0.0 && vertical_overlap > height * 0.5 && horizontal_gap < height {
                last[0] = last[0].min(rect[0]);
                last[1] = last[1].min(rect[1]);
                last[2] = last[2].max(rect[2]);
                last[3] = last[3].max(rect[3]);
                continue;
            }
        }
        merged.push(rect);
    }
    merged
}

#[cfg(test)]
mod tests;
