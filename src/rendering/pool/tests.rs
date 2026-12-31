use super::*;
use crate::test_pdf::{page_objects, pdf_from_objects};
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

fn render_task(page_index: usize, prefetch: bool) -> Task {
    Task::Render {
        document: Arc::new(Document {
            generation: 1,
            id: 1,
            stamp: 1,
            path: PathBuf::from("unused.pdf"),
            password: None,
            page_offset: 0,
        }),
        page_index,
        target_width: 120,
        prefetch,
    }
}

fn popped_page(queue: &TaskQueue) -> Option<usize> {
    queue.pop().and_then(|task| task.page_index())
}

#[test]
fn renders_take_the_visible_or_prefetch_lane_regardless_of_page() {
    // No first-page boost: the view's own requests provide the priority.
    assert_eq!(lane_for(0, false), Lane::Visible);
    assert_eq!(lane_for(0, true), Lane::Prefetch);
    assert_eq!(lane_for(10, false), Lane::Visible);
    assert_eq!(lane_for(10, true), Lane::Prefetch);
}

#[test]
fn queue_serves_visible_before_prefetch_in_fifo_order() {
    let queue = TaskQueue::new();
    // Queued in the worst order: read-ahead first, then the view's pages.
    assert!(queue.push(lane_for(10, true), render_task(10, true)));
    assert!(queue.push(lane_for(5, false), render_task(5, false)));
    assert!(queue.push(lane_for(1, true), render_task(1, true)));
    assert!(queue.push(lane_for(0, false), render_task(0, false)));
    assert!(queue.push(lane_for(2, false), render_task(2, false)));
    assert_eq!(popped_page(&queue), Some(5));
    assert_eq!(popped_page(&queue), Some(0));
    assert_eq!(popped_page(&queue), Some(2));
    assert_eq!(popped_page(&queue), Some(10));
    assert_eq!(popped_page(&queue), Some(1));
}

#[test]
fn open_tasks_wait_in_the_front_lane() {
    let queue = TaskQueue::new();
    let document = Arc::new(Document {
        generation: 1,
        id: 1,
        stamp: 1,
        path: PathBuf::from("unused.pdf"),
        password: None,
        page_offset: 0,
    });
    assert!(queue.push(lane_for(3, false), render_task(3, false)));
    assert!(queue.push(Lane::First, Task::Open(Arc::clone(&document))));
    assert!(matches!(queue.pop(), Some(Task::Open(_))));
    assert_eq!(popped_page(&queue), Some(3));
}

#[test]
fn closed_queue_stops_pop_and_refuses_new_tasks() {
    let queue = TaskQueue::new();
    assert!(queue.push(Lane::Visible, render_task(7, false)));
    queue.close();
    assert!(queue.pop().is_none());
    assert!(!queue.push(Lane::First, render_task(0, false)));
}

/// A blank PDF with `page_count` 200x300 pages and a valid cross-reference table.
fn minimal_pdf(page_count: usize) -> Vec<u8> {
    pdf_from_objects(&page_objects(page_count))
}

struct TempPdf(PathBuf);

impl TempPdf {
    fn new(name: &str, page_count: usize) -> Self {
        let path =
            std::env::temp_dir().join(format!("tat-pdf-reader-{name}-{}.pdf", std::process::id()));
        std::fs::write(&path, minimal_pdf(page_count)).expect("temp PDF should be written");
        Self(path)
    }
}

impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The next result that is not a read report (those are checked separately).
fn next_result(pool: &RenderPool) -> WorkerResult {
    loop {
        let result = pool
            .results
            .recv_timeout(Duration::from_secs(10))
            .expect("render pool should answer");
        if !matches!(result, WorkerResult::ReadProgress { .. }) {
            return result;
        }
    }
}

/// Every result up to and including `Opened`, as (bytes_read, complete) for the read reports of a file of `file_size`.
fn reads_until_opened(pool: &RenderPool, expected_size: u64) -> Vec<(u64, bool)> {
    let mut reads = Vec::new();
    loop {
        let result = pool
            .results
            .recv_timeout(Duration::from_secs(10))
            .expect("render pool should answer");
        match result {
            WorkerResult::ReadProgress {
                generation,
                id,
                bytes_read,
                file_size,
                complete,
            } => {
                assert_eq!(generation, 1);
                assert_eq!(id, 1);
                assert_eq!(file_size, expected_size);
                reads.push((bytes_read, complete));
            }
            WorkerResult::Opened { .. } => return reads,
            _ => panic!("unexpected result before Opened"),
        }
    }
}

#[test]
fn chunked_read_returns_the_whole_file_and_reports_each_chunk() {
    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let mut reports = Vec::new();
    let read = read_in_chunks(&data[..], data.len() as u64, 1_000, |bytes, complete| {
        reports.push((bytes, complete));
    })
    .expect("in-memory read should succeed");
    assert_eq!(read, data);
    // 0 first, then every 1% (100 bytes) step, then the completed report at the full size.
    assert_eq!(reports.first(), Some(&(0, false)));
    assert_eq!(reports.last(), Some(&(10_000, true)));
    assert_eq!(reports.iter().filter(|(_, complete)| *complete).count(), 1);
    assert!(reports.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert!(
        reports
            .iter()
            .all(|(bytes, complete)| *complete || *bytes < 10_000)
    );
}

#[test]
fn chunked_read_skips_reports_that_move_less_than_one_percent() {
    // 100 000 bytes in 4-byte chunks: only every 1000 bytes (1%) is reported, not every chunk.
    let data = vec![7u8; 100_000];
    let mut intermediate = 0;
    read_in_chunks(&data[..], data.len() as u64, 4, |_, complete| {
        if !complete {
            intermediate += 1;
        }
    })
    .expect("in-memory read should succeed");
    assert_eq!(intermediate, 100);
}

#[test]
fn chunked_read_handles_empty_files() {
    let mut reports = Vec::new();
    let read = read_in_chunks(&b""[..], 0, 4, |bytes, complete| {
        reports.push((bytes, complete))
    })
    .expect("empty read should succeed");
    assert!(read.is_empty());
    assert_eq!(reports, vec![(0, false), (0, true)]);
}

#[test]
fn open_reports_read_progress_for_its_generation_before_opening() {
    let file = TempPdf::new("read-progress", 2);
    let mut pool = RenderPool::new(egui::Context::default(), 1, None);
    pool.begin_set(1);
    assert!(pool.open_document(1, 1, file.0.clone(), None, 0));
    let size = minimal_pdf(2).len() as u64;
    let reads = reads_until_opened(&pool, size);
    assert_eq!(reads.first(), Some(&(0, false)));
    assert_eq!(reads.last(), Some(&(size, true)));
    assert_eq!(reads.iter().filter(|(_, complete)| *complete).count(), 1);
}

/// Panics on the first `panics` renders of `page`, then renders normally.
fn panic_first_times(page: usize, panics: usize) -> BeforeRender {
    let calls = AtomicUsize::new(0);
    Arc::new(move |index| {
        if index == page && calls.fetch_add(1, Ordering::SeqCst) < panics {
            panic!("intentional render panic for test");
        }
    })
}

#[test]
fn thread_recovers_after_panic_and_renders_again() {
    let file = TempPdf::new("recover", 2);
    let mut pool = RenderPool::new(egui::Context::default(), 1, Some(panic_first_times(0, 2)));
    pool.begin_set(1);
    assert!(pool.open_document(1, 1, file.0.clone(), None, 0));
    assert!(pool.request_render(1, 1, 120, (0, 1)));
    assert!(pool.request_render(1, 0, 120, (0, 1)));

    let mut crashes = 0;
    let mut rendered = Vec::new();
    while rendered.len() < 2 {
        match next_result(&pool) {
            WorkerResult::Opened { .. } => {}
            WorkerResult::Crashed {
                page_index: Some(0),
                ..
            } => {
                crashes += 1;
                assert!(pool.request_render(1, 0, 120, (0, 1)));
            }
            WorkerResult::Rendered(page) => rendered.push(page.page_index),
            _ => panic!("unexpected render result"),
        }
    }
    assert_eq!(crashes, 2);
    rendered.sort_unstable();
    assert_eq!(rendered, vec![0, 1]);
}

#[test]
fn other_pages_still_render_when_one_page_always_panics() {
    let file = TempPdf::new("always-panic", 2);
    let always_panic: BeforeRender = Arc::new(|index| {
        if index == 0 {
            panic!("page 0 always panics");
        }
    });
    let mut pool = RenderPool::new(egui::Context::default(), 1, Some(always_panic));
    pool.begin_set(1);
    assert!(pool.open_document(1, 1, file.0.clone(), None, 0));
    assert!(matches!(next_result(&pool), WorkerResult::Opened { .. }));
    for _ in 0..3 {
        assert!(pool.request_render(1, 0, 120, (0, 1)));
        assert!(matches!(
            next_result(&pool),
            WorkerResult::Crashed {
                page_index: Some(0),
                ..
            }
        ));
    }
    assert!(pool.request_render(1, 1, 120, (0, 1)));
    assert!(matches!(next_result(&pool), WorkerResult::Rendered(page) if page.page_index == 1));
}

#[test]
fn slots_are_idle_between_jobs_and_after_panics() {
    let file = TempPdf::new("slots", 2);
    let panic_on_zero: BeforeRender = Arc::new(|index| {
        if index == 0 {
            panic!("page 0 panics");
        }
    });
    let mut pool = RenderPool::new(egui::Context::default(), 2, Some(panic_on_zero));
    assert_eq!(pool.slot_snapshot(), vec![None, None]);
    pool.begin_set(1);
    assert!(pool.open_document(1, 1, file.0.clone(), None, 0));
    assert!(matches!(next_result(&pool), WorkerResult::Opened { .. }));

    assert!(pool.request_render(1, 1, 120, (0, 1)));
    assert!(matches!(next_result(&pool), WorkerResult::Rendered(page) if page.page_index == 1));
    assert_eq!(pool.slot_snapshot(), vec![None, None]);
    assert_eq!(pool.pinned_codec(1), Some(PageCodec::Lz4));

    assert!(pool.request_render(1, 0, 120, (0, 1)));
    assert!(matches!(
        next_result(&pool),
        WorkerResult::Crashed {
            page_index: Some(0),
            ..
        }
    ));
    assert_eq!(pool.slot_snapshot(), vec![None, None]);
}
/// Builds a PDF whose pages are `width` x `height`, for telling documents apart by size.
fn sized_pdf(page_count: usize, width: u32, height: u32) -> Vec<u8> {
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", index + 3))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>"),
    ];
    objects.extend(
        (0..page_count)
            .map(|_| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] >>")),
    );
    pdf_from_objects(&objects)
}

#[test]
fn two_documents_share_one_page_space() {
    let dir = std::env::temp_dir();
    let path_a = dir.join(format!("tat-pdf-reader-set-a-{}.pdf", std::process::id()));
    let path_b = dir.join(format!("tat-pdf-reader-set-b-{}.pdf", std::process::id()));
    std::fs::write(&path_a, sized_pdf(2, 200, 300)).expect("temp PDF A written");
    std::fs::write(&path_b, sized_pdf(3, 400, 100)).expect("temp PDF B written");

    let mut pool = RenderPool::new(egui::Context::default(), 2, None);
    pool.begin_set(1);
    assert!(pool.open_document(1, 1, path_a.clone(), None, 0));
    assert!(pool.open_document(1, 2, path_b.clone(), None, 2));

    // Both documents report their own page sizes under their own ids.
    let mut opened: HashMap<u64, Vec<(f32, f32)>> = HashMap::default();
    while opened.len() < 2 {
        match next_result(&pool) {
            WorkerResult::Opened { id, page_sizes, .. } => {
                opened.insert(id, page_sizes);
            }
            _ => panic!("unexpected result before both documents opened"),
        }
    }
    assert_eq!(opened[&1], vec![(200.0, 300.0); 2]);
    assert_eq!(opened[&2], vec![(400.0, 100.0); 3]);

    // Global pages 0..2 are document A (120x180 at width 120), 2..5 document B (120x30).
    for page in [0usize, 2, 4] {
        let id = if page < 2 { 1 } else { 2 };
        assert!(pool.request_render(id, page, 120, (0, 4)));
    }
    let mut rendered: Vec<(usize, usize, usize)> = Vec::new();
    while rendered.len() < 3 {
        match next_result(&pool) {
            WorkerResult::Rendered(page) => {
                rendered.push((page.page_index, page.width, page.height));
            }
            _ => panic!("unexpected result while rendering the set"),
        }
    }
    rendered.sort_unstable();
    assert_eq!(rendered, vec![(0, 120, 180), (2, 120, 30), (4, 120, 30)]);

    let _ = std::fs::remove_file(&path_a);
    let _ = std::fs::remove_file(&path_b);
}
