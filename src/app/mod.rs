use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
pub(crate) use std::path::{Path, PathBuf};
pub(crate) use std::sync::atomic::AtomicU64;
pub(crate) use std::sync::{Arc, mpsc};
pub(crate) use std::time::{Duration, Instant};

pub(crate) use eframe::egui;

pub(crate) use crate::config::i18n::Language;
pub(crate) use crate::config::settings::{self, AppSettings, ToolbarIconSize};
pub(crate) use crate::rendering::cache::{compressed_cache_limit_for_mb, system_memory_bytes};
pub(crate) use crate::rendering::display::{DecodeCommand, DecodeResult};
pub(crate) use crate::rendering::load_progress::LoadProgress;
pub(crate) use crate::rendering::page::StageTimings;
pub(crate) use crate::rendering::page_codec::CompressedPage;
pub(crate) use crate::rendering::pool::RenderPool;
pub(crate) use crate::scrolling::autohide::{AutoHide, TapTracker};
pub(crate) use crate::scrolling::layout::PageLayout;
pub(crate) use crate::scrolling::long_press::LongPress;
pub(crate) use crate::scrolling::nav_history::NavHistory;
pub(crate) use crate::scrolling::rotation::ViewRotation;
pub(crate) use crate::scrolling::state::ScrollState;
pub(crate) use crate::text::links::PageLinks;
pub(crate) use crate::text::outline::TocEntry;
pub(crate) use crate::text::search::{SearchHit, SearchProgress, TextSession};
pub(crate) use crate::text::selection::TextSelection;

pub fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// Whether this frame's input needs an app-side follow-up frame.
///
/// Plain pointer movement does not: egui already repaints for every pointer event, and the hover
/// visuals it needs come from egui itself. Movement with a button held (drag), clicks, keys, wheel,
/// text and dropped files do count.
pub(crate) fn is_active_input(
    events: &[egui::Event],
    smooth_scroll_delta: egui::Vec2,
    dropped_files: bool,
    pointer_down: bool,
) -> bool {
    if smooth_scroll_delta != egui::Vec2::ZERO || dropped_files {
        return true;
    }
    let moves_only = events.iter().all(|event| {
        matches!(
            event,
            egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_)
        )
    });
    !events.is_empty() && (!moves_only || pointer_down)
}

/// The only repaint the app schedules for itself: one follow-up frame after active
/// input, so that the frame in which input has gone quiet can start prefetching.
/// Worker threads (render pool, display, search) request a repaint when they post a
/// result, so no periodic polling is needed to deliver results, and an idle app
/// schedules nothing.
/// How long the reading position must be stable before it is written to the
/// session file; document-set changes are written immediately instead.
const SESSION_SAVE_DELAY: Duration = Duration::from_secs(1);

pub(crate) fn repaint_delay(input_is_active: bool) -> Duration {
    if input_is_active {
        Duration::from_millis(16)
    } else {
        Duration::ZERO
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollMode {
    Vertical,
    Horizontal,
}

/// Outer safety bounds on the internal (fit-relative) zoom. Zoom changes are bounded by the true-size percent range
/// (`view::clamp_zoom_to_percent_range`), so these only matter for pages far outside the normal size range.
pub(crate) const ZOOM_MIN: f32 = 0.01;
pub(crate) const ZOOM_MAX: f32 = 50.0;
pub(crate) const ZOOM_STEP: f32 = 0.25;
pub(crate) const ZOOM_BUTTON_FACTOR: f32 = 1.22;

pub(crate) struct PasswordPrompt {
    /// The document of the set this prompt is for.
    pub(crate) doc_id: u64,
    pub(crate) input: String,
    pub(crate) wrong: bool,
}

/// One file of the open document set. The set's pages are the concatenation of its loaded
/// documents in list order, so a page's global index is its document's offset plus its
/// index inside the document (todo 68: append-load).
pub(crate) struct DocEntry {
    pub(crate) id: u64,
    pub(crate) path: PathBuf,
    pub(crate) password: Option<String>,
    pub(crate) state: DocState,
}

pub(crate) enum DocState {
    /// Waiting for the documents before it to resolve, so its page offset is final when it starts.
    Queued,
    /// Its open is in flight in the render pool.
    Loading,
    Loaded {
        sizes: Vec<(f32, f32)>,
        toc: Vec<TocEntry>,
    },
    /// Could not be opened (or had no pages). Contributes no pages; the rest of the set still reads.
    Failed,
}

/// Held previous frame during a zoom transition: origin,
/// scale, and the page textures with their rects.
pub(crate) type ZoomPreview = (egui::Pos2, f32, Vec<(egui::Rect, egui::TextureId)>);

pub struct PdfReaderApp {
    /// The files of the open document set, in reading order.
    pub(crate) documents: Vec<DocEntry>,
    /// Id source for `documents`; never reused within the app's life.
    pub(crate) next_doc_id: u64,
    /// The document whose open is in flight, if any. Opens are serialized so page offsets are
    /// final before a document starts loading.
    pub(crate) loading_doc: Option<u64>,
    /// A replace-open whose first document has not loaded yet; that load lands on page 1.
    pub(crate) replace_set_pending: bool,
    pub(crate) any_document_loaded: bool,
    pub(crate) generation: u64,
    pub(crate) page_sizes: Vec<(f32, f32)>,
    /// Bumped whenever `page_sizes` is rebuilt, so the layout knows its
    /// aspects are stale (see `rebuild_layout`).
    pub(crate) page_sizes_version: u64,
    pub(crate) layout: PageLayout,
    /// Bumped whenever `layout` changes geometry. See `ScrollState::synced_layout`.
    pub(crate) layout_generation: u64,
    /// Quarter turns the displayed document is turned by. Session state only, reset when a document opens. See `rotation`.
    pub(crate) view_rotation: ViewRotation,
    pub(crate) textures: HashMap<usize, egui::TextureHandle>,
    /// Last-use stamp per page texture, for LRU eviction. Stamps come from
    /// `gpu_lru_counter`; touching a texture is a hash insert, not a scan
    /// of an order list, because visible pages are touched every frame.
    pub(crate) texture_last_used: HashMap<usize, u64>,
    pub(crate) texture_bytes: HashMap<usize, usize>,
    /// Visible-region tile textures for zoom above 100%, by page (see `tile`).
    /// Counted in `gpu_work_memory_used_bytes` like page textures.
    pub(crate) tiles: HashMap<usize, crate::rendering::tile::TileTexture>,
    /// Last-use stamp per tile, like `texture_last_used`.
    pub(crate) tile_last_used: HashMap<usize, u64>,
    /// Stamp source for texture/tile LRU; never reused within the app's life.
    pub(crate) gpu_lru_counter: u64,
    /// Tile render in flight per page: its spec and request stamp.
    pub(crate) pending_tiles: HashMap<usize, (crate::rendering::tile::TileSpec, u64)>,
    /// Failed tile renders per page; tile requests stop at the render attempt cap.
    pub(crate) tile_failures: HashMap<usize, u32>,
    /// When the last tile request for a page was issued (request interval gate).
    pub(crate) tile_requested_at: HashMap<usize, Instant>,
    /// Stamp source for tile requests; never reused within the app's life.
    pub(crate) tile_stamp_counter: u64,
    pub(crate) gpu_work_memory_used_bytes: usize,
    pub(crate) compressed_pages: HashMap<usize, CompressedPage>,
    pub(crate) compressed_page_sizes: HashMap<usize, usize>,
    pub(crate) compressed_dimensions: HashMap<usize, (usize, usize)>,
    pub(crate) compressed_bytes_total: usize,
    /// Last measured render/compress/decode durations per page, for the memory overlay.
    pub(crate) page_timings: HashMap<usize, StageTimings>,
    pub(crate) compressed_cache_limit_bytes: usize,
    pub(crate) compressed_cache_mb: usize,
    /// The GPU work memory store (ワークGPUメモリ): cap on the GPU texture cache (MB).
    pub(crate) gpu_work_memory_mb: usize,
    pub(crate) force_lz4: bool,
    pub(crate) theme: egui::ThemePreference,
    pub(crate) language: Language,
    /// Whether the toolbar hides while reading forward. Off keeps it in the layout above the pages.
    pub(crate) toolbar_autohide: bool,
    /// Horizontal scrolling runs left to right instead of right to left. See `horizontal_rtl`.
    pub(crate) reverse_horizontal: bool,
    pub(crate) page_snap_scroll: bool,
    /// Size of the toolbar's icon buttons. See `ToolbarIconSize::scale`.
    pub(crate) toolbar_icon_size: ToolbarIconSize,
    /// The toolbar's scaled style, cached by (icon scale, dark mode) so a
    /// frame does not clone the whole egui style three times.
    pub(crate) toolbar_style_cache: Option<(u32, bool, Arc<egui::Style>)>,
    /// Display density setting; `None` until first launch stores the estimate.
    pub(crate) display_dpi: Option<f32>,
    pub(crate) double_tap_zoom_percent: usize,
    pub(crate) always_show_scrollbar: bool,
    pub(crate) prefetch_basis_percent: Option<usize>,
    /// Render thread count from the Performance settings.
    pub(crate) render_threads: usize,
    /// Developer overlay switch. Read only in `debug` builds; kept unconditionally so saving preserves it.
    pub(crate) memory_overlay: bool,
    /// Visibility of the overlay toolbar, when auto-hide is on.
    pub(crate) autohide: AutoHide,
    pub(crate) tap_tracker: TapTracker,
    /// Input time until which toolbar use holds the overlay visible,
    /// covering the scroll animation a toolbar action set going.
    pub(crate) toolbar_hold_until: f64,
    /// Screen rect of the overlay toolbar as drawn last frame. `None` when it is hidden or not an overlay.
    pub(crate) toolbar_rect: Option<egui::Rect>,
    /// Height of the overlay toolbar, used to slide it out of view.
    pub(crate) toolbar_height: f32,
    /// Bottom edge of the toolbar when it sits in the layout (auto-hide off), as drawn last frame.
    pub(crate) in_flow_toolbar_bottom: f32,
    /// State of the light-blue load bar under the toolbar. See `load_progress`.
    pub(crate) load_progress: LoadProgress,
    pub(crate) settings_open: bool,
    /// Print was requested while a password-protected PDF is loaded;
    /// the warning dialog waits for confirmation.
    pub(crate) print_password_warning: bool,
    pub(crate) licenses_open: bool,
    /// Extracted-text window (toolbar Text toggle): shows the text
    /// around the current page, reflowed to the window width.
    pub(crate) text_window_open: bool,
    /// Page texts already extracted for the text window.
    pub(crate) text_window_cache: HashMap<usize, String>,
    /// Centre page the text window last settled on, and when
    /// the centre page last changed (1 s debounce).
    pub(crate) text_window_page: Option<usize>,
    pub(crate) text_window_changed_at: f64,
    /// Measured page-block tops and heights inside the text
    /// window's scroll content, from the last draw: (page, top,
    /// height). The realtime follow maps the reading position
    /// through these.
    pub(crate) text_window_tops: Vec<(usize, f32, f32)>,
    /// Text window scroll viewport height last drawn.
    pub(crate) text_window_viewport_h: f32,
    /// Continuous reading position the text window last followed
    /// to; while it does not move, the reader may scroll the
    /// text window by hand.
    pub(crate) text_window_last_pos: Option<f32>,
    /// Follow on the next draw once block heights are measured
    /// (text just loaded, or the page range just changed).
    pub(crate) text_window_pending_follow: bool,
    /// (page, text length) signature of the shown range; a change
    /// means block heights are about to change.
    pub(crate) text_window_sig: Vec<(usize, usize)>,
    pub(crate) settings_notice: bool,
    pub(crate) system_memory_bytes: usize,
    pub(crate) render_pool: Option<RenderPool>,
    pub(crate) pending_renders: HashSet<usize>,
    /// Pages with a prefetch render or decode in flight; bounded so one render slot stays free.
    pub(crate) pending_prefetch: HashSet<usize>,
    /// Failed render attempts per page; reset when a document is opened.
    pub(crate) render_failures: HashMap<usize, u32>,
    /// Pages that failed too many times; they show a placeholder instead of being requested again.
    pub(crate) unrenderable_pages: HashSet<usize>,
    pub(crate) decode_tx: Option<mpsc::Sender<DecodeCommand>>,
    /// The wanted decode lane: pages the user is waiting for decode here, never behind prefetch.
    pub(crate) decode_wanted_tx: Option<mpsc::Sender<DecodeCommand>>,
    pub(crate) decode_rx: Option<mpsc::Receiver<DecodeResult>>,
    /// Bumped by every wanted decode so queued prefetch decodes are skipped (see `display`).
    pub(crate) decode_epoch: Option<Arc<AtomicU64>>,
    /// The wanted page range packed for the decode lanes, which skip decodes
    /// for pages that have scrolled away (see `display::spawn_decode_lanes`).
    pub(crate) decode_wanted_range: Option<Arc<AtomicU64>>,
    /// When each wanted page was first found missing its texture, for the overlay's request-to-display time.
    pub(crate) decode_wait_started: HashMap<usize, Instant>,
    /// Pages whose compressed copy was sent to the display thread and whose decoded image has not come back yet.
    pub(crate) pending_decodes: HashSet<usize>,
    /// Decoded page images waiting to be uploaded as textures (see the `cache` module doc).
    pub(crate) decoded_images: HashMap<usize, egui::ColorImage>,
    /// Prefetch-decoded pages ahead of the view, waiting for idle texture upload
    /// into the GPU work memory (see `prefetch_next_page`).
    pub(crate) prefetch_uploads: Vec<(usize, egui::ColorImage)>,
    /// Decoded pages held in work memory ahead of the visible range (see the cache module).
    /// When each drawn page first appeared on screen; drives the texture-upload dwell gate.
    pub(crate) page_shown_since: HashMap<usize, Instant>,
    /// Texture uploads started in the current frame (reset by each frame's decode poll).
    pub(crate) texture_uploads_this_frame: usize,
    pub(crate) scroll_mode: ScrollMode,
    pub(crate) current_page: usize,
    /// Page the last deliberate jump landed on, used as the base for the
    /// previous/next buttons instead of `current_page`. The label follows
    /// the viewport centre, so at low zoom it can name a neighbour of the
    /// page a step just landed on; stepping from the label would then
    /// skip or bounce. Cleared when the reader scrolls by hand (drag,
    /// wheel, flick, history), so stepping then resumes from the label.
    /// Set by every deliberate page jump (step buttons, arrow keys,
    /// page-number entry, TOC, search, links) and by the slider, to the
    /// page nearest its landing position.
    pub(crate) step_anchor: Option<usize>,
    /// Inclusive page range the view is drawing this frame, plus its margin.
    pub(crate) wanted_pages: (usize, usize),
    pub(crate) page_input: String,
    /// Whether the page number field had focus last frame; its text is not overwritten while editing.
    pub(crate) page_input_focused: bool,
    pub(crate) scroll: ScrollState,
    /// Whether this instance persists the reading session (entry points opt in;
    /// see `session`). Tests and embedded uses leave it off.
    pub(crate) session_tracking: bool,
    /// The session as last written to disk, or as loaded by `restore_session`.
    pub(crate) session_saved: Option<crate::session::SessionState>,
    /// A restored session whose view state is still waiting for its pages to load.
    pub(crate) session_pending: Option<crate::session::SessionState>,
    /// When the live state first diverged from `session_saved`. Position-only
    /// changes are written once they have been stable for a moment, so scrolling
    /// does not rewrite the file every frame.
    pub(crate) session_changed_at: Option<std::time::Instant>,
    pub(crate) last_page_width: f32,
    /// Width and height of the page view area measured in the last frame.
    pub(crate) last_view_size: (f32, f32),
    /// Window size last frame, for keeping the zoom percent
    /// steady across a window resize.
    pub(crate) last_screen_size: (f32, f32),
    /// The first document opens fitted to the window; cleared
    /// once that fit has been applied.
    pub(crate) initial_fit_pending: bool,
    pub(crate) zoom: f32,
    pub(crate) zoom_input: String,
    pub(crate) error: Option<String>,
    pub(crate) status: String,
    /// When `status` was set; a transient status fades out after a few
    /// seconds (see `status_banner`).
    pub(crate) status_shown_at: Option<Instant>,
    pub(crate) status_transient: bool,
    pub(crate) password_prompt: Option<PasswordPrompt>,
    pub(crate) toc: Vec<TocEntry>,
    pub(crate) toc_open: bool,
    pub(crate) search_open: bool,
    pub(crate) search_focus: bool,
    /// Last soft keyboard state sent to the OS (Android only). Only changes reach the OS.
    #[cfg(target_os = "android")]
    pub(crate) soft_input_shown: bool,
    pub(crate) search_query: String,
    pub(crate) search_query_dirty: bool,
    pub(crate) search_match_case: bool,
    pub(crate) search_hits: Vec<SearchHit>,
    pub(crate) search_current: usize,
    pub(crate) search_pending: bool,
    /// The committed search has completed (its `Finished` event arrived); cleared when a search is committed.
    pub(crate) search_finished: bool,
    /// Latest page report of the committed search; `None` until one arrives. Reset with every search change.
    pub(crate) search_progress: Option<SearchProgress>,
    pub(crate) search_id: u64,
    /// Text thread shared by search and selection; exists while either needs it.
    pub(crate) text_session: Option<TextSession>,
    /// Text selection across pages; it is kept across scrolling and zoom and cleared when a document opens.
    pub(crate) selection: Option<TextSelection>,
    /// Desktop text selection mode (toolbar toggle). Session state, not saved. While on, drags on pages select text.
    pub(crate) text_selection_mode: bool,
    /// Touch long-press state for starting a selection on touch screens.
    pub(crate) long_press: LongPress,
    /// Screen position of a double-click / double-tap on a page, waiting for the next
    /// frame's layout pass to turn it into a zoom (see `view::double_tap_zoom_step`).
    pub(crate) pending_double_tap: Option<egui::Pos2>,
    /// Scaled snapshot of the pages on screen before a one-shot
    /// zoom, painted during the one waiting frame instead of a
    /// blank: (anchor point, scale, page rects with textures).
    pub(crate) zoom_preview: Option<ZoomPreview>,
    /// Double-tap detector fed the raw pointer state every frame (see `double_tap`).
    pub(crate) double_tap: crate::scrolling::double_tap::DoubleTap,
    /// Screen rects of the pages drawn in the current frame, by page index. Used to find the page under the pointer.
    pub(crate) page_rects: HashMap<usize, egui::Rect>,
    /// Clickable links of the pages whose text the text thread has sent (see `links`).
    pub(crate) page_links: PageLinks,
    /// Jump points registered by deliberate jumps, for the toolbar's back and forward buttons. Cleared when a document opens.
    pub(crate) history: NavHistory,
    /// Origin of a deliberate jump about to happen, set by `record_jump_history`
    /// just before the jump and consumed when it lands, registering both
    /// points in `history`.
    pub(crate) pending_jump_origin: Option<f32>,
    pub(crate) repaint_ctx: Option<egui::Context>,
}

impl Default for PdfReaderApp {
    fn default() -> Self {
        let memory_bytes = system_memory_bytes();
        let (saved, settings_notice) = settings::load(memory_bytes);
        Self {
            documents: Vec::new(),
            next_doc_id: 1,
            loading_doc: None,
            replace_set_pending: false,
            any_document_loaded: false,
            generation: 0,
            page_sizes: Vec::new(),
            page_sizes_version: 0,
            layout: PageLayout::default(),
            layout_generation: 0,
            view_rotation: ViewRotation::NONE,
            textures: HashMap::default(),
            texture_last_used: HashMap::default(),
            texture_bytes: HashMap::default(),
            tiles: HashMap::default(),
            tile_last_used: HashMap::default(),
            gpu_lru_counter: 0,
            pending_tiles: HashMap::default(),
            tile_failures: HashMap::default(),
            tile_requested_at: HashMap::default(),
            tile_stamp_counter: 0,
            gpu_work_memory_used_bytes: 0,
            compressed_pages: HashMap::default(),
            page_timings: HashMap::default(),
            compressed_page_sizes: HashMap::default(),
            compressed_dimensions: HashMap::default(),
            compressed_bytes_total: 0,
            compressed_cache_limit_bytes: compressed_cache_limit_for_mb(saved.compressed_cache_mb),
            compressed_cache_mb: saved.compressed_cache_mb,
            gpu_work_memory_mb: saved.gpu_work_memory_mb,
            force_lz4: saved.force_lz4,
            theme: saved.theme,
            language: saved.language,
            toolbar_autohide: saved.toolbar_autohide,
            reverse_horizontal: saved.reverse_horizontal,
            page_snap_scroll: saved.page_snap_scroll,
            toolbar_icon_size: saved.toolbar_icon_size,
            toolbar_style_cache: None,
            display_dpi: saved.display_dpi,
            double_tap_zoom_percent: saved.double_tap_zoom_percent,
            always_show_scrollbar: saved.always_show_scrollbar,
            prefetch_basis_percent: saved.prefetch_basis_percent,
            render_threads: saved.render_threads,
            memory_overlay: saved.memory_overlay,
            autohide: AutoHide::default(),
            tap_tracker: TapTracker::default(),
            toolbar_hold_until: 0.0,
            toolbar_rect: None,
            toolbar_height: 0.0,
            in_flow_toolbar_bottom: 0.0,
            load_progress: LoadProgress::default(),
            settings_open: false,
            print_password_warning: false,
            licenses_open: false,
            text_window_open: false,
            text_window_cache: HashMap::default(),
            text_window_page: None,
            text_window_changed_at: 0.0,
            text_window_tops: Vec::new(),
            text_window_viewport_h: 0.0,
            text_window_last_pos: None,
            text_window_pending_follow: false,
            text_window_sig: Vec::new(),
            settings_notice,
            system_memory_bytes: memory_bytes,
            render_pool: None,
            pending_renders: HashSet::default(),
            pending_prefetch: HashSet::default(),
            render_failures: HashMap::default(),
            unrenderable_pages: HashSet::default(),
            decode_tx: None,
            decode_wanted_tx: None,
            decode_rx: None,
            decode_epoch: None,
            decode_wanted_range: None,
            decode_wait_started: HashMap::default(),
            pending_decodes: HashSet::default(),
            decoded_images: HashMap::default(),
            prefetch_uploads: Vec::new(),
            page_shown_since: HashMap::default(),
            texture_uploads_this_frame: 0,
            scroll_mode: ScrollMode::Vertical,
            current_page: 0,
            step_anchor: None,
            wanted_pages: (0, 0),
            page_input: String::new(),
            page_input_focused: false,
            scroll: ScrollState::default(),
            session_tracking: false,
            session_saved: None,
            session_pending: None,
            session_changed_at: None,
            last_page_width: 400.0,
            last_view_size: (0.0, 0.0),
            last_screen_size: (0.0, 0.0),
            initial_fit_pending: true,
            zoom: 1.0,
            zoom_input: String::new(),
            error: None,
            status: String::new(),
            status_shown_at: None,
            status_transient: false,
            password_prompt: None,
            toc: Vec::new(),
            toc_open: false,
            search_open: false,
            search_focus: false,
            #[cfg(target_os = "android")]
            soft_input_shown: false,
            search_query: String::new(),
            search_query_dirty: false,
            search_match_case: false,
            search_hits: Vec::new(),
            search_current: 0,
            search_pending: false,
            search_finished: false,
            search_progress: None,
            search_id: 0,
            text_session: None,
            selection: None,
            text_selection_mode: false,
            long_press: LongPress::default(),
            pending_double_tap: None,
            zoom_preview: None,
            double_tap: crate::scrolling::double_tap::DoubleTap::default(),
            page_rects: HashMap::default(),
            page_links: PageLinks::default(),
            history: NavHistory::default(),
            pending_jump_origin: None,
            repaint_ctx: None,
        }
    }
}

mod documents;
mod frame;

pub(crate) use documents::{entry_for_page, entry_offset};
#[cfg(test)]
pub(crate) use documents::{merged_page_sizes, merged_toc};

#[cfg(test)]
mod tests;
