use super::*;

/// Starts one render thread. If it panics, the panic is reported as [`WorkerResult::Crashed`] and the thread
/// is replaced by a new one that receives from the same queue, so the other threads keep running.
pub(super) fn spawn_slot(shared: Arc<Shared>, slot: usize) {
    thread::spawn(move || {
        let current = Mutex::new(Current {
            slot,
            ..Current::default()
        });
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| run_slot(&shared, &current)));
        if let Err(payload) = outcome {
            let current = *current.lock().unwrap_or_else(PoisonError::into_inner);
            publish_slot(&shared, slot, None);
            shared.results.send(WorkerResult::Crashed {
                generation: current.generation,
                page_index: current.page_index,
                message: panic_message(payload.as_ref()),
            });
            spawn_slot(shared, slot);
        }
    });
}

impl Task {
    pub(super) fn document(&self) -> &Arc<Document> {
        match self {
            Task::Open(document) => document,
            Task::Render { document, .. } => document,
            Task::RenderTile { document, .. } => document,
        }
    }

    pub(super) fn page_index(&self) -> Option<usize> {
        match self {
            Task::Open(_) => None,
            Task::Render { page_index, .. } => Some(*page_index),
            Task::RenderTile { page_index, .. } => Some(*page_index),
        }
    }
}

pub(super) fn run_slot(shared: &Shared, current: &Mutex<Current>) {
    let mut next: Option<Task> = None;
    loop {
        let task = match next.take() {
            Some(task) => task,
            None => {
                clear_current(shared, current);
                match shared.tasks.pop() {
                    Some(task) => task,
                    None => return,
                }
            }
        };
        let document = Arc::clone(task.document());
        if document.generation != shared.latest_generation.load(Ordering::SeqCst) {
            continue;
        }
        // A superseded registration (a password retry replaced this document) never loads or
        // reports; its replacement is queued behind it.
        if !matches!(task, Task::Render { .. }) && !stamp_is_current(shared, &document) {
            continue;
        }
        set_current(shared, current, document.generation, task.page_index());
        match load(shared, &document) {
            Ok(pdf) => {
                if let Task::Open(_) = task {
                    let page_sizes = pdf
                        .pages()
                        .iter()
                        .map(|page| page.render_dimensions())
                        .collect::<Vec<_>>();
                    let toc = collect_toc(&pdf);
                    shared.results.send(WorkerResult::Opened {
                        generation: document.generation,
                        id: document.id,
                        page_sizes,
                        toc,
                    });
                }
                // Only a render is handed to serve. Open leaves the document loaded on this thread.
                let pending = if matches!(task, Task::Render { .. } | Task::RenderTile { .. }) {
                    Some(task)
                } else {
                    None
                };
                let mut cache = RenderCache::new();
                let Some(task) = serve(shared, current, &document, &pdf, &mut cache, pending)
                else {
                    return;
                };
                next = Some(task);
            }
            Err(error) => {
                clear_current(shared, current);
                shared
                    .results
                    .send(error.into_result(&document, task.page_index()));
            }
        }
    }
}

/// Renders tasks for `document` with the given `pdf` and `cache`, both owned by the caller.
/// Returns the first task that belongs to another document, or `None` when the queue is closed.
/// Renders one slot serves before its hayro cache is thrown away.
/// The cache has no size limit and no clear API (hayro TODO), and it
/// accumulates decoded objects for every page rendered: prefetching
/// hundreds of image-heavy pages otherwise grows each slot's cache
/// without bound and holds it while idle. Recreating it costs
/// re-decoding shared fonts/objects, so it is not done per page.
const CACHE_ROTATE_RENDERS: usize = 16;

/// Idle time after which a slot drops its render cache.
const CACHE_IDLE_DROP: std::time::Duration = std::time::Duration::from_secs(2);

pub(super) fn serve<'a>(
    shared: &Shared,
    current: &Mutex<Current>,
    document: &Arc<Document>,
    pdf: &'a Pdf,
    cache: &mut RenderCache<'a>,
    mut pending: Option<Task>,
) -> Option<Task> {
    let mut renders_since_rotate = 0usize;
    loop {
        if renders_since_rotate >= CACHE_ROTATE_RENDERS {
            *cache = RenderCache::new();
            renders_since_rotate = 0;
        }
        let task = match pending.take() {
            Some(task) => task,
            None => {
                clear_current(shared, current);
                match shared.tasks.pop_timeout(CACHE_IDLE_DROP)? {
                    Some(task) => task,
                    None => {
                        // Idle: drop the accumulated cache instead of
                        // holding decoded objects indefinitely.
                        *cache = RenderCache::new();
                        renders_since_rotate = 0;
                        continue;
                    }
                }
            }
        };
        if task.document().id != document.id {
            return Some(task);
        }
        if let Task::RenderTile {
            page_index,
            spec,
            stamp,
            ..
        } = task
        {
            serve_tile(
                shared, current, document, pdf, cache, page_index, spec, stamp,
            );
            renders_since_rotate += 1;
            continue;
        }
        let Task::Render {
            page_index,
            target_width,
            prefetch,
            ..
        } = task
        else {
            // Open of this document: this thread already has it, so the task is not needed.
            continue;
        };
        if document.generation != shared.latest_generation.load(Ordering::SeqCst) {
            continue;
        }
        let wanted = *shared.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        // ビューから外れたページは描かない。UI 側では pending から外すだけでよい。
        if !prefetch && !is_wanted(page_index, wanted) {
            shared.results.send(WorkerResult::Skipped {
                generation: document.generation,
                page_index,
            });
            continue;
        }
        set_current(shared, current, document.generation, Some(page_index));
        if let Some(hook) = &shared.before_render {
            hook(page_index);
        }
        let pinned = if shared.force_lz4.load(Ordering::SeqCst) {
            Some(PageCodec::Lz4)
        } else {
            shared
                .codec_pins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&page_index)
                .copied()
        };
        // Tasks carry the set-wide page index; the document renders its own pages.
        let local_page = page_index.saturating_sub(document.page_offset);
        renders_since_rotate += 1;
        let result = match render_page(pdf, cache, local_page, target_width, pinned) {
            Ok((width, height, compressed, render_ms, compress_ms)) => {
                if pinned.is_none() {
                    let mut pins = shared
                        .codec_pins
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if document.generation == shared.latest_generation.load(Ordering::SeqCst) {
                        pins.entry(page_index).or_insert_with(|| compressed.codec());
                    }
                }
                WorkerResult::Rendered(RenderedPage {
                    generation: document.generation,
                    page_index,
                    width,
                    height,
                    compressed,
                    render_ms,
                    compress_ms,
                })
            }
            Err(message) => WorkerResult::Error {
                generation: document.generation,
                page_index: Some(page_index),
                message,
            },
        };
        clear_current(shared, current);
        shared.results.send(result);
    }
}

/// Renders one tile job, or reports it skipped when superseded or off screen.
#[allow(clippy::too_many_arguments)]
pub(super) fn serve_tile<'a>(
    shared: &Shared,
    current: &Mutex<Current>,
    document: &Arc<Document>,
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    page_index: usize,
    spec: TileSpec,
    stamp: u64,
) {
    if document.generation != shared.latest_generation.load(Ordering::SeqCst) {
        return;
    }
    let wanted = *shared.wanted.lock().unwrap_or_else(PoisonError::into_inner);
    let newest = shared
        .tile_stamps
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&page_index)
        .copied();
    if newest != Some(stamp) || !is_wanted(page_index, wanted) {
        shared.results.send(WorkerResult::TileSkipped {
            generation: document.generation,
            page_index,
            stamp,
        });
        return;
    }
    set_current(shared, current, document.generation, Some(page_index));
    if let Some(hook) = &shared.before_render {
        hook(page_index);
    }
    let local_page = page_index.saturating_sub(document.page_offset);
    let result = match render_tile(pdf, cache, local_page, spec) {
        Ok((rgba, render_ms)) => WorkerResult::RenderedTile {
            generation: document.generation,
            page_index,
            spec,
            stamp,
            rgba,
            render_ms,
        },
        Err(_) => WorkerResult::TileFailed {
            generation: document.generation,
            page_index,
            stamp,
        },
    };
    clear_current(shared, current);
    shared.results.send(result);
}

/// Whether `document` is the newest registration of its id (see `Document::stamp`).
pub(super) fn stamp_is_current(shared: &Shared, document: &Document) -> bool {
    shared
        .stamps
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&document.id)
        == Some(&document.stamp)
}

pub(super) fn set_current(
    shared: &Shared,
    current: &Mutex<Current>,
    generation: u64,
    page_index: Option<usize>,
) {
    let slot = {
        let mut current = current.lock().unwrap_or_else(PoisonError::into_inner);
        *current = Current {
            slot: current.slot,
            generation,
            page_index,
        };
        current.slot
    };
    publish_slot(shared, slot, page_index);
}

/// Marks the thread as having no job, both for panic reporting and for the debug overlay.
pub(super) fn clear_current(shared: &Shared, current: &Mutex<Current>) {
    let slot = {
        let mut current = current.lock().unwrap_or_else(PoisonError::into_inner);
        current.page_index = None;
        current.slot
    };
    publish_slot(shared, slot, None);
}

pub(super) fn publish_slot(shared: &Shared, slot: usize, page_index: Option<usize>) {
    if let Some(cell) = shared.slots.get(slot) {
        cell.store(page_index.unwrap_or(IDLE_SLOT), Ordering::Relaxed);
    }
}

pub(super) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "原因不明".to_string())
}

pub(super) enum LoadError {
    Read(String),
    PasswordRequired,
    Invalid,
}

impl LoadError {
    fn into_result(self, document: &Document, page_index: Option<usize>) -> WorkerResult {
        let generation = document.generation;
        let message = match self {
            LoadError::PasswordRequired if page_index.is_none() => {
                return WorkerResult::PasswordRequired {
                    generation,
                    id: document.id,
                };
            }
            LoadError::PasswordRequired => "パスワードが必要です".to_string(),
            LoadError::Read(error) => format!("ファイルを読み込めませんでした: {error}"),
            LoadError::Invalid => "開けませんでした: PDFとして解釈できません".to_string(),
        };
        WorkerResult::Error {
            generation,
            page_index,
            message,
        }
    }
}

pub(super) fn load(shared: &Shared, document: &Document) -> Result<Pdf, LoadError> {
    let bytes = document_bytes(shared, document)?;
    Pdf::new_with_password(bytes, document.password.as_deref().unwrap_or("")).map_err(|error| {
        match error {
            LoadPdfError::Decryption(_) => LoadError::PasswordRequired,
            _ => LoadError::Invalid,
        }
    })
}

/// Reads the file once per document; the lock is held during the read so other threads wait for the same bytes.
pub(super) fn document_bytes(
    shared: &Shared,
    document: &Document,
) -> Result<Arc<Vec<u8>>, LoadError> {
    let mut cached = shared.bytes.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(bytes) = cached.get(&document.id) {
        return Ok(Arc::clone(bytes));
    }
    let bytes = Arc::new(
        read_document(shared, document).map_err(|error| LoadError::Read(error.to_string()))?,
    );
    cached.insert(document.id, Arc::clone(&bytes));
    Ok(bytes)
}

/// Reads the whole file in chunks and reports progress to the UI. If the size is unknown, the file is read in one go
/// without reports, so the load bar falls back to its time-based fill.
pub(super) fn read_document(shared: &Shared, document: &Document) -> io::Result<Vec<u8>> {
    let Ok(file_size) = std::fs::metadata(&document.path).map(|meta| meta.len()) else {
        return std::fs::read(&document.path);
    };
    let file = std::fs::File::open(&document.path)?;
    read_in_chunks(file, file_size, READ_CHUNK_BYTES, |bytes_read, complete| {
        shared.results.send(WorkerResult::ReadProgress {
            generation: document.generation,
            id: document.id,
            bytes_read,
            file_size,
            complete,
        });
    })
}

/// Reads `reader` to the end, `chunk_size` bytes at a time, appending into one buffer.
/// `report(bytes_read, complete)` is called first with 0, then after a chunk that moved the total by at least 1% of
/// `file_size`, and last with `complete = true` once the reader is exhausted. Intermediate reports are never `complete`.
pub(super) fn read_in_chunks<R: Read>(
    mut reader: R,
    file_size: u64,
    chunk_size: usize,
    mut report: impl FnMut(u64, bool),
) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(usize::try_from(file_size).unwrap_or(0));
    let step = (file_size / 100).max(1);
    let mut reported = 0u64;
    report(0, false);
    loop {
        let read = (&mut reader)
            .take(chunk_size as u64)
            .read_to_end(&mut bytes)?;
        if read == 0 {
            break;
        }
        let total = bytes.len() as u64;
        if total < file_size && total - reported >= step {
            report(total, false);
            reported = total;
        }
    }
    report(bytes.len() as u64, true);
    Ok(bytes)
}
