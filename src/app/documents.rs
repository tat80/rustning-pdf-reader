use super::*;

impl PdfReaderApp {
    pub fn set_repaint_context(&mut self, ctx: egui::Context) {
        self.repaint_ctx = Some(ctx);
    }

    pub fn open_pdf(&mut self, path: PathBuf) {
        self.open_set(vec![path], false);
    }

    /// Opens `paths` as a document set. With `append` and a set already open, the files are
    /// added behind the current pages and everything on screen stays as it is; otherwise the
    /// set replaces what is open. Files load one at a time in list order, so a later file's
    /// page offset is final before it starts (todo 68).
    pub fn open_set(&mut self, paths: Vec<PathBuf>, append: bool) {
        if paths.is_empty() {
            return;
        }
        // A deliberate open replaces whatever a session restore was heading for.
        // (`restore_from_state` sets its pending state only after this returns.)
        self.session_pending = None;
        if append && !self.documents.is_empty() {
            self.append_entries(paths);
        } else {
            self.replace_entries(paths);
        }
    }

    /// Entry-point hook for launches that were not handed a file: reopen the
    /// documents the previous session was reading, at the position it left off.
    /// This is what makes the app come back intact after Android killed its
    /// process in the background.
    /// Android only: track the session so an OS process kill can be
    /// recovered from, even when this launch was handed a file.
    pub fn enable_session_tracking(&mut self) {
        self.session_tracking = true;
    }

    pub fn restore_session(&mut self) {
        self.session_tracking = true;
        if let Some(state) = crate::session::load() {
            self.restore_from_state(state);
        }
    }

    pub(crate) fn restore_from_state(&mut self, state: crate::session::SessionState) {
        self.session_tracking = true;
        let paths: Vec<PathBuf> = state
            .paths
            .iter()
            .filter(|path| path.is_file())
            .cloned()
            .collect();
        if paths.is_empty() {
            // Nothing it read still exists; do not retry on every launch.
            crate::session::clear();
            self.session_saved = None;
            return;
        }
        let mut state = state;
        state.paths = paths.clone();
        self.session_saved = Some(state.clone());
        self.open_set(paths, false);
        self.session_pending = Some(state);
    }

    /// Applies a restored session's view state once the page it points at exists
    /// (or once every document has resolved, in which case it clamps to the end).
    pub(crate) fn apply_pending_session(&mut self) {
        let Some(pending) = &self.session_pending else {
            return;
        };
        let target = pending.position.floor().max(0.0) as usize;
        let all_resolved = self.loading_doc.is_none()
            && self
                .documents
                .iter()
                .all(|doc| matches!(doc.state, DocState::Loaded { .. } | DocState::Failed));
        if target >= self.page_sizes.len() && !all_resolved {
            return;
        }
        let pending = self.session_pending.take().expect("checked above");
        if self.page_sizes.is_empty() {
            return;
        }
        self.zoom = self.clamp_zoom(pending.zoom);
        self.view_rotation = ViewRotation::from_quarter_turns(pending.rotation_quarters);
        self.scroll_mode = if pending.horizontal {
            ScrollMode::Horizontal
        } else {
            ScrollMode::Vertical
        };
        self.rebuild_layout(self.last_page_width);
        self.zoom_input = format!("{:.0}%", self.zoom_percent());
        let max_position = (self.page_sizes.len() - 1) as f32 + 0.999;
        self.scroll
            .jump_to(pending.position.clamp(0.0, max_position));
    }

    fn current_session_state(&self) -> Option<crate::session::SessionState> {
        if self.documents.is_empty() {
            return None;
        }
        Some(crate::session::SessionState {
            paths: self.documents.iter().map(|doc| doc.path.clone()).collect(),
            position: self.scroll.position,
            zoom: self.zoom,
            rotation_quarters: self.view_rotation.quarter_turns(),
            horizontal: matches!(self.scroll_mode, ScrollMode::Horizontal),
        })
    }

    /// Keeps the saved session in step with what is open: set changes are written
    /// at once, position changes once they settle (see `session_changed_at`).
    pub(crate) fn track_session(&mut self) {
        if !self.session_tracking || self.session_pending.is_some() {
            return;
        }
        let current = self.current_session_state();
        if current == self.session_saved {
            self.session_changed_at = None;
            return;
        }
        let Some(current) = current else {
            crate::session::clear();
            self.session_saved = None;
            self.session_changed_at = None;
            return;
        };
        let paths_changed = self
            .session_saved
            .as_ref()
            .map(|saved| saved.paths != current.paths)
            .unwrap_or(true);
        let settled = self
            .session_changed_at
            .is_some_and(|since| since.elapsed() >= SESSION_SAVE_DELAY);
        if paths_changed || settled {
            let _ = crate::session::save(&current);
            self.session_saved = Some(current);
            self.session_changed_at = None;
        } else if self.session_changed_at.is_none() {
            self.session_changed_at = Some(std::time::Instant::now());
        }
    }

    fn fresh_entry(&mut self, path: PathBuf) -> DocEntry {
        let id = self.next_doc_id;
        self.next_doc_id = self.next_doc_id.wrapping_add(1);
        DocEntry {
            id,
            path,
            password: None,
            state: DocState::Queued,
        }
    }

    /// Replaces the open set with `paths` and starts loading the first file.
    fn replace_entries(&mut self, paths: Vec<PathBuf>) {
        // The outgoing set's picked copies (Android internal storage) are ours to remove;
        // user files elsewhere are never touched.
        let old_paths: Vec<PathBuf> = self
            .documents
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        for path in old_paths {
            remove_picked_copy(&path);
        }
        self.generation = self.generation.wrapping_add(1);
        self.documents = paths
            .into_iter()
            .map(|path| self.fresh_entry(path))
            .collect();
        self.loading_doc = None;
        self.replace_set_pending = true;
        self.any_document_loaded = false;
        self.load_progress = LoadProgress::default();
        self.page_sizes.clear();
        self.toc.clear();
        self.search_hits.clear();
        self.search_current = 0;
        self.search_pending = false;
        self.search_finished = false;
        self.search_progress = None;
        self.search_id = self.search_id.wrapping_add(1);
        self.password_prompt = None;
        self.text_session = None;
        self.page_links = PageLinks::default();
        self.history.clear();
        self.pending_jump_origin = None;
        self.selection = None;
        self.text_window_cache.clear();
        self.text_window_page = None;
        self.text_window_tops.clear();
        self.text_window_last_pos = None;
        self.text_window_pending_follow = true;
        self.text_window_sig.clear();
        self.long_press = LongPress::default();
        self.pending_double_tap = None;
        self.double_tap = crate::scrolling::double_tap::DoubleTap::default();
        self.page_rects.clear();
        self.render_failures.clear();
        self.unrenderable_pages.clear();
        self.current_page = 0;
        self.step_anchor = None;
        // The previous set's visible range means nothing here; the view sets the real one next frame.
        self.wanted_pages = (0, 0);
        self.publish_wanted_range();
        self.page_input = "1".to_string();
        self.error = None;
        self.set_status(
            self.language.tr("読み込み中...", "Loading...").to_string(),
            false,
        );
        self.scroll.jump_to(0.0);
        // Land at the very top (offset 0), not at the first
        // page's head below the label row.
        self.scroll.jump_offset = Some(0.0);
        self.autohide = AutoHide::default();
        self.page_timings.clear();
        self.decode_wait_started.clear();
        self.clear_textures();
        // A turn belongs to the document being shown, so the next document opens unturned.
        self.view_rotation = ViewRotation::NONE;
        self.rebuild_layout(self.last_page_width);

        if self.ensure_render_pool() {
            let generation = self.generation;
            if let Some(pool) = self.render_pool.as_mut() {
                pool.begin_set(generation);
            }
            self.open_next_entry();
        } else {
            self.error = Some(
                self.language
                    .tr(
                        "描画ワーカーに接続できませんでした",
                        "Could not connect to the render worker",
                    )
                    .to_string(),
            );
        }
    }

    /// Adds `paths` behind the open set. Existing pages keep their indices, so the caches,
    /// the selection, the search results and the jump history all stay valid.
    fn append_entries(&mut self, paths: Vec<PathBuf>) {
        // A new attempt supersedes a blocking error of the previous set.
        self.error = None;
        // The global page space is about to grow; the text session would not know the new pages.
        self.invalidate_text_session();
        let entries: Vec<DocEntry> = paths
            .into_iter()
            .map(|path| self.fresh_entry(path))
            .collect();
        self.documents.extend(entries);
        self.set_status(
            self.language.tr("読み込み中...", "Loading...").to_string(),
            false,
        );
        self.open_next_entry();
    }

    /// Starts the first queued document's open, unless one is already in flight. Documents
    /// open one at a time so the page offset passed to the pool is already final.
    pub(crate) fn open_next_entry(&mut self) {
        if self.loading_doc.is_some() {
            return;
        }
        let Some(index) = self
            .documents
            .iter()
            .position(|entry| matches!(entry.state, DocState::Queued))
        else {
            return;
        };
        let offset = entry_offset(&self.documents, index);
        let (id, path, password) = {
            let entry = &self.documents[index];
            (entry.id, entry.path.clone(), entry.password.clone())
        };
        self.documents[index].state = DocState::Loading;
        self.loading_doc = Some(id);
        let generation = self.generation;
        let opened = self.ensure_render_pool()
            && self
                .render_pool
                .as_mut()
                .is_some_and(|pool| pool.open_document(generation, id, path, password, offset));
        if !opened {
            let message = self
                .language
                .tr(
                    "描画ワーカーに接続できませんでした",
                    "Could not connect to the render worker",
                )
                .to_string();
            self.entry_failed(id, message);
        }
    }

    /// Retries the loading document with a typed password, under the same id and offset.
    pub(crate) fn submit_password(&mut self, doc_id: u64, input: String) {
        let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id) else {
            return;
        };
        self.documents[index].password = Some(input);
        let offset = entry_offset(&self.documents, index);
        let (path, password) = {
            let entry = &self.documents[index];
            (entry.path.clone(), entry.password.clone())
        };
        let generation = self.generation;
        let _ = self.ensure_render_pool()
            && self
                .render_pool
                .as_mut()
                .is_some_and(|pool| pool.open_document(generation, doc_id, path, password, offset));
    }

    /// Rebuilds the flat page list and the merged table of contents from the loaded documents.
    pub(crate) fn rebuild_page_sizes(&mut self) {
        self.page_sizes = merged_page_sizes(&self.documents);
        self.page_sizes_version = self.page_sizes_version.wrapping_add(1);
        self.toc = merged_toc(&self.documents);
    }

    /// Drops the text session and forgets which pages were asked of it. The session covers a
    /// fixed document set, so any change to the set (replace, append, a finished load) ends it;
    /// it is recreated on demand with the documents loaded by then.
    pub(crate) fn invalidate_text_session(&mut self) {
        self.text_session = None;
        self.page_links.forget_requests();
    }
}

/// The document a global page belongs to, as its entry id. Only loaded entries have pages.
pub(crate) fn entry_for_page(entries: &[DocEntry], page: usize) -> Option<u64> {
    let mut offset = 0;
    for entry in entries {
        if let DocState::Loaded { sizes, .. } = &entry.state {
            if page < offset + sizes.len() {
                return Some(entry.id);
            }
            offset += sizes.len();
        }
    }
    None
}

/// The global page index of entry `index`'s first page: the page counts of the loaded
/// entries before it. Entries before a queued or loading one are always resolved (loaded
/// or failed), so this offset never moves afterwards.
pub(crate) fn entry_offset(entries: &[DocEntry], index: usize) -> usize {
    entries[..index]
        .iter()
        .map(|entry| match &entry.state {
            DocState::Loaded { sizes, .. } => sizes.len(),
            _ => 0,
        })
        .sum()
}

/// The loaded entries' page sizes, concatenated in set order.
pub(crate) fn merged_page_sizes(entries: &[DocEntry]) -> Vec<(f32, f32)> {
    entries
        .iter()
        .flat_map(|entry| match &entry.state {
            DocState::Loaded { sizes, .. } => sizes.clone(),
            _ => Vec::new(),
        })
        .collect()
}

/// The loaded entries' outlines, concatenated with page indices shifted by each entry's offset.
pub(crate) fn merged_toc(entries: &[DocEntry]) -> Vec<TocEntry> {
    let mut toc = Vec::new();
    let mut offset = 0;
    for entry in entries {
        if let DocState::Loaded { sizes, toc: items } = &entry.state {
            for item in items {
                let mut toc_entry = item.clone();
                if let Some(page) = toc_entry.page_index {
                    toc_entry.page_index = Some(page + offset);
                }
                toc.push(toc_entry);
            }
            offset += sizes.len();
        }
    }
    toc
}

/// Removes a file the Android picker copied into the app's internal storage (its name starts
/// with `picked`). Anything outside that directory, and any other name, is left alone.
fn remove_picked_copy(path: &Path) {
    let Some(dir) = settings::android_data_dir() else {
        return;
    };
    let is_picked = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("picked"));
    if path.starts_with(&dir) && is_picked {
        let _ = std::fs::remove_file(path);
    }
}
