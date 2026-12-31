//! The reading session: which documents are open and where the reader left off.
//!
//! Android kills backgrounded processes under memory pressure, and this app keeps no
//! other state across a cold start, so without a saved session the reader would come
//! back empty (or at page 1). The session is written to `session.txt` next to
//! `settings.txt` whenever the document set changes, and whenever the reading
//! position has been stable for a moment. Passwords are never stored; a protected
//! document in a restored set simply asks again.

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::config::settings;

/// A snapshot of the reading state, in the order the documents were opened.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SessionState {
    pub(crate) paths: Vec<PathBuf>,
    /// Scroll position in page units (see `ScrollState::position`): the integer part
    /// is the page, the fraction is the progress through it. Zoom-independent.
    pub(crate) position: f32,
    pub(crate) zoom: f32,
    pub(crate) rotation_quarters: u8,
    pub(crate) horizontal: bool,
}

impl SessionState {
    pub(crate) fn to_text(&self) -> String {
        let mut text = String::new();
        text.push_str(&format!("position={}\n", self.position));
        text.push_str(&format!("zoom={}\n", self.zoom));
        text.push_str(&format!("rotation={}\n", self.rotation_quarters % 4));
        text.push_str(&format!("horizontal={}\n", u8::from(self.horizontal)));
        for path in &self.paths {
            text.push_str(&format!("path={}\n", path.to_string_lossy()));
        }
        text
    }

    /// Parses a session file. Unknown or malformed lines are skipped; a file with no
    /// document paths is not a session.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut state = Self {
            paths: Vec::new(),
            position: 0.0,
            zoom: 1.0,
            rotation_quarters: 0,
            horizontal: false,
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "position" => {
                    if let Ok(position) = value.parse::<f32>()
                        && position.is_finite()
                        && position >= 0.0
                    {
                        state.position = position;
                    }
                }
                "zoom" => {
                    if let Ok(zoom) = value.parse::<f32>()
                        && zoom.is_finite()
                        && zoom > 0.0
                    {
                        state.zoom = zoom;
                    }
                }
                "rotation" => {
                    if let Ok(turns) = value.parse::<u8>() {
                        state.rotation_quarters = turns % 4;
                    }
                }
                "horizontal" => state.horizontal = value == "1",
                "path" if !value.is_empty() => {
                    state.paths.push(PathBuf::from(value));
                }
                _ => {}
            }
        }
        if state.paths.is_empty() {
            None
        } else {
            Some(state)
        }
    }
}

/// Reads the saved session, if any.
pub(crate) fn load() -> Option<SessionState> {
    let text = std::fs::read_to_string(settings::session_path()?).ok()?;
    SessionState::parse(&text)
}

/// Writes the session, via a temp_path file so an interrupted save cannot truncate it.
pub(crate) fn save(state: &SessionState) -> io::Result<()> {
    let Some(path) = settings::session_path() else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp_path = path.with_extension("txt.tmp");
    fs::write(&temp_path, state.to_text())?;
    fs::rename(&temp_path, &path)
}

/// Removes the saved session, if one exists.
pub(crate) fn clear() {
    if let Some(path) = settings::session_path() {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests;
