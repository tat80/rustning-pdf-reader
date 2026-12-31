//! 描画専用スレッドのプール。
//!
//! `hayro::RenderCache` と `Pdf` は `Send` ではないため、各スレッドが自分で文書とキャッシュを保持する。
//! ファイルのバイト列だけは `Arc` で全スレッドが共有し、読み込みは文書ごとに一度で済ませる。
//! 1つの世代（generation）は文書の集合で、複数の文書がページ番号を通しで共有する（追加読込）。
//! タスクは自分の文書を持ち、ページ番号は集合全体での通し番号。ワーカーは文書内のページ番号に直して描く。
//! 描画中の panic は `catch_unwind` で回収し、異常終了したスレッドは同じ受信口を使う新しいスレッドに置き換える。

pub(crate) use rustc_hash::FxHashMap as HashMap;
pub(crate) use std::collections::VecDeque;
pub(crate) use std::io::{self, Read};
pub(crate) use std::panic::{self, AssertUnwindSafe};
pub(crate) use std::path::PathBuf;
pub(crate) use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
pub(crate) use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
pub(crate) use std::thread;

pub(crate) use eframe::egui;
pub(crate) use hayro::RenderCache;
pub(crate) use hayro::hayro_syntax::{LoadPdfError, Pdf};

pub(crate) use crate::rendering::cache::is_wanted;
pub(crate) use crate::rendering::page::{RenderedPage, WorkerResult, render_page, render_tile};
pub(crate) use crate::rendering::page_codec::PageCodec;
pub(crate) use crate::rendering::tile::TileSpec;
pub(crate) use crate::text::outline::collect_toc;

/// Called on a render thread before each page is rendered. Production passes `None`; tests use it to inject panics.
pub(crate) type BeforeRender = Arc<dyn Fn(usize) + Send + Sync>;

pub(crate) struct Document {
    /// The document set this document belongs to. Results of older generations are dropped.
    generation: u64,
    /// Unique within the set (and across sets, so stale tasks can never match a new document).
    id: u64,
    /// Bumped every time the document is (re)registered, e.g. a password retry. Open
    /// tasks carrying an older stamp are skipped, so a superseded attempt never reports twice.
    stamp: u64,
    path: PathBuf,
    password: Option<String>,
    /// This document's first page index in the set's global page space.
    page_offset: usize,
}

pub(super) enum Task {
    Open(Arc<Document>),
    Render {
        document: Arc<Document>,
        page_index: usize,
        target_width: usize,
        prefetch: bool,
    },
    /// Visible-region tile at zoom above 100% (see `tile`). `stamp` identifies
    /// the newest request for the page; older queued tiles are skipped.
    RenderTile {
        document: Arc<Document>,
        page_index: usize,
        spec: TileSpec,
        stamp: u64,
    },
}

/// Queue lanes, served from the first to the last. Each lane is FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lane {
    /// Opening a document.
    First = 0,
    /// Pages asked for by the view.
    Visible = 1,
    /// Idle read-ahead.
    Prefetch = 2,
}

const LANE_COUNT: usize = 3;

/// The lane a render task waits in. There is no special boost for a document's first
/// pages: the view asks for the pages around the current position first, and those
/// requests already carry the Visible lane's priority.
pub(super) fn lane_for(_page_index: usize, prefetch: bool) -> Lane {
    if prefetch {
        Lane::Prefetch
    } else {
        Lane::Visible
    }
}

/// Tasks waiting for a render slot. Blocks in [`TaskQueue::pop`] until a task arrives or the queue is closed.
pub(super) struct TaskQueue {
    lanes: Mutex<Lanes>,
    ready: Condvar,
}

#[derive(Default)]
pub(super) struct Lanes {
    queues: [VecDeque<Task>; LANE_COUNT],
    closed: bool,
}

impl TaskQueue {
    fn new() -> Self {
        Self {
            lanes: Mutex::new(Lanes::default()),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Lanes> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `task` at the end of `lane`. Returns false once the queue is closed.
    fn push(&self, lane: Lane, task: Task) -> bool {
        let mut lanes = self.lock();
        if lanes.closed {
            return false;
        }
        lanes.queues[lane as usize].push_back(task);
        drop(lanes);
        self.ready.notify_one();
        true
    }

    /// The first task of the highest non-empty lane. Waits while every lane is empty, and returns `None` once closed.
    fn pop(&self) -> Option<Task> {
        let mut lanes = self.lock();
        loop {
            if lanes.closed {
                return None;
            }
            if let Some(task) = lanes.queues.iter_mut().find_map(VecDeque::pop_front) {
                return Some(task);
            }
            lanes = self
                .ready
                .wait(lanes)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Like `pop`, but gives up after `timeout` (`None` task, still
    /// open) so an idle slot can drop its render cache. The outer
    /// `None` means closed.
    fn pop_timeout(&self, timeout: std::time::Duration) -> Option<Option<Task>> {
        let mut lanes = self.lock();
        loop {
            if lanes.closed {
                return None;
            }
            if let Some(task) = lanes.queues.iter_mut().find_map(VecDeque::pop_front) {
                return Some(Some(task));
            }
            let (guard, result) = self
                .ready
                .wait_timeout(lanes, timeout)
                .unwrap_or_else(PoisonError::into_inner);
            lanes = guard;
            if result.timed_out() {
                return Some(None);
            }
        }
    }

    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }
}

/// Sends results to the UI thread and wakes egui, which may otherwise sleep until the next input.
pub(super) struct ResultSender {
    tx: mpsc::Sender<WorkerResult>,
    repaint: egui::Context,
}

impl ResultSender {
    fn send(&self, result: WorkerResult) {
        let _ = self.tx.send(result);
        self.repaint.request_repaint();
    }
}

/// Size of each read while opening. Every chunk is one progress report at most.
pub(crate) const READ_CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// Marks a render slot with no job in [`Shared::slots`].
const IDLE_SLOT: usize = usize::MAX;

pub(super) struct Shared {
    tasks: TaskQueue,
    results: ResultSender,
    latest_generation: AtomicU64,
    /// When set, pages are always stored as LZ4 and no codec pin is recorded.
    force_lz4: AtomicBool,
    /// Per-page compression codec decided for the current document set, by global page index. Cleared per set.
    codec_pins: Mutex<HashMap<usize, PageCodec>>,
    wanted: Mutex<(usize, usize)>,
    /// Newest tile request stamp per page; queued tiles with an older stamp are skipped.
    tile_stamps: Mutex<HashMap<usize, u64>>,
    /// File bytes per document id, read once and shared by every slot. Cleared per set.
    bytes: Mutex<HashMap<u64, Arc<Vec<u8>>>>,
    /// Newest registration stamp per document id (see `Document::stamp`). Cleared per set.
    stamps: Mutex<HashMap<u64, u64>>,
    before_render: Option<BeforeRender>,
    /// Page index each render slot is working on, or `IDLE_SLOT`. Written by the slot's own thread, read by the debug overlay.
    slots: Vec<AtomicUsize>,
}

/// The job a render thread is working on, read back when it panics.
#[derive(Clone, Copy, Default)]
pub(super) struct Current {
    slot: usize,
    generation: u64,
    page_index: Option<usize>,
}

pub(crate) struct RenderPool {
    results: mpsc::Receiver<WorkerResult>,
    shared: Arc<Shared>,
    /// The current set's documents by id.
    documents: HashMap<u64, Arc<Document>>,
    /// Registration stamp source for `open_document`.
    stamp_counter: u64,
}

impl Drop for RenderPool {
    fn drop(&mut self) {
        self.shared.tasks.close();
    }
}

impl RenderPool {
    pub(crate) fn new(
        repaint: egui::Context,
        threads: usize,
        before_render: Option<BeforeRender>,
    ) -> Self {
        let (result_tx, result_rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            tasks: TaskQueue::new(),
            results: ResultSender {
                tx: result_tx,
                repaint,
            },
            latest_generation: AtomicU64::new(0),
            force_lz4: AtomicBool::new(false),
            codec_pins: Mutex::new(HashMap::default()),
            wanted: Mutex::new((0, 0)),
            tile_stamps: Mutex::new(HashMap::default()),
            bytes: Mutex::new(HashMap::default()),
            stamps: Mutex::new(HashMap::default()),
            before_render,
            slots: (0..threads.max(1))
                .map(|_| AtomicUsize::new(IDLE_SLOT))
                .collect(),
        });
        for slot in 0..threads.max(1) {
            spawn_slot(Arc::clone(&shared), slot);
        }
        Self {
            results: result_rx,
            shared,
            documents: HashMap::default(),
            stamp_counter: 0,
        }
    }

    /// Starts a new document set under `generation`. Tasks and results of earlier generations are
    /// dropped from now on, and the per-set state (file bytes, codec pins, the document registry)
    /// is cleared.
    pub(crate) fn begin_set(&mut self, generation: u64) {
        // Hold the pins lock across the generation bump and the clear, so a worker
        // finishing an old-generation render cannot insert a stale pin afterwards.
        let mut pins = self
            .shared
            .codec_pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.shared
            .latest_generation
            .store(generation, Ordering::SeqCst);
        pins.clear();
        drop(pins);
        self.shared
            .bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.shared
            .stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.shared
            .tile_stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.documents.clear();
    }

    /// Adds one document to the current set and queues its opening, plus warm-up parses on the
    /// other slots. `page_offset` is the document's first page in the set's global page space.
    /// Calling this again with the same `id` (a password retry) replaces the registered document.
    pub(crate) fn open_document(
        &mut self,
        generation: u64,
        id: u64,
        path: PathBuf,
        password: Option<String>,
        page_offset: usize,
    ) -> bool {
        self.stamp_counter = self.stamp_counter.wrapping_add(1);
        let document = Arc::new(Document {
            generation,
            id,
            stamp: self.stamp_counter,
            path,
            password,
            page_offset,
        });
        self.shared
            .stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, document.stamp);
        self.documents.insert(id, Arc::clone(&document));
        self.shared
            .tasks
            .push(Lane::First, Task::Open(Arc::clone(&document)))
    }

    /// Applies the "force LZ4" setting to renders from now on. Pages already cached
    /// keep the form they were stored in.
    pub(crate) fn set_force_lz4(&self, force: bool) {
        self.shared.force_lz4.store(force, Ordering::SeqCst);
    }

    /// Queues a render of the global page `page_index`, which belongs to the document `id`.
    pub(crate) fn request_render(
        &mut self,
        id: u64,
        page_index: usize,
        target_width: usize,
        wanted: (usize, usize),
    ) -> bool {
        let Some(document) = self.documents.get(&id).cloned() else {
            return false;
        };
        *self
            .shared
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = wanted;
        let local = page_index.saturating_sub(document.page_offset);
        self.shared.tasks.push(
            lane_for(local, false),
            Task::Render {
                document,
                page_index,
                target_width,
                prefetch: false,
            },
        )
    }

    /// Queues a page outside the visible range. Prefetched pages are not dropped by the visible-range check.
    pub(crate) fn request_prefetch(
        &mut self,
        id: u64,
        page_index: usize,
        target_width: usize,
    ) -> bool {
        let Some(document) = self.documents.get(&id).cloned() else {
            return false;
        };
        let local = page_index.saturating_sub(document.page_offset);
        self.shared.tasks.push(
            lane_for(local, true),
            Task::Render {
                document,
                page_index,
                target_width,
                prefetch: true,
            },
        )
    }

    /// Queues a visible-region tile render in the Visible lane. Recording the
    /// stamp supersedes any older queued tile for the same page.
    pub(crate) fn request_tile(
        &mut self,
        id: u64,
        page_index: usize,
        spec: TileSpec,
        stamp: u64,
        wanted: (usize, usize),
    ) -> bool {
        let Some(document) = self.documents.get(&id).cloned() else {
            return false;
        };
        *self
            .shared
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = wanted;
        self.shared
            .tile_stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(page_index, stamp);
        self.shared.tasks.push(
            Lane::Visible,
            Task::RenderTile {
                document,
                page_index,
                spec,
                stamp,
            },
        )
    }

    pub(crate) fn try_results(&self) -> Vec<WorkerResult> {
        self.results.try_iter().collect()
    }

    /// Number of render threads in the pool.
    pub(crate) fn thread_count(&self) -> usize {
        self.shared.slots.len()
    }

    /// Page index each render slot is rendering right now (`None` = idle). Lock-free; for the debug overlay.
    pub(crate) fn slot_snapshot(&self) -> Vec<Option<usize>> {
        self.shared
            .slots
            .iter()
            .map(|slot| match slot.load(Ordering::Relaxed) {
                IDLE_SLOT => None,
                page => Some(page),
            })
            .collect()
    }

    /// The codec decided for `page_index` in the current document, if a render has pinned one.
    pub(crate) fn pinned_codec(&self, page_index: usize) -> Option<PageCodec> {
        self.shared
            .codec_pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&page_index)
            .copied()
    }
}

mod worker;

#[cfg(test)]
use worker::read_in_chunks;
use worker::spawn_slot;

#[cfg(test)]
mod tests;
