//! Minimal Windows `.lnk` (shell link) target extraction, enough
//! for dropping a shortcut to a PDF onto the window. No library:
//! the format's LinkInfo block carries the local base path and
//! common suffix as plain strings.

use std::path::{Path, PathBuf};

/// Resolves a `.lnk` file to its target path; other paths pass
/// through unchanged.
pub(crate) fn resolve_shortcut(path: &Path) -> PathBuf {
    let is_lnk = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
    if !is_lnk {
        return path.to_path_buf();
    }
    let Ok(bytes) = std::fs::read(path) else {
        return path.to_path_buf();
    };
    lnk_target(&bytes).unwrap_or_else(|| path.to_path_buf())
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *bytes.get(at)?,
        *bytes.get(at + 1)?,
        *bytes.get(at + 2)?,
        *bytes.get(at + 3)?,
    ]))
}

fn ansi_at(bytes: &[u8], at: usize) -> Option<String> {
    let slice = bytes.get(at..)?;
    let end = slice.iter().position(|&byte| byte == 0)?;
    Some(String::from_utf8_lossy(&slice[..end]).into_owned())
}

fn utf16_at(bytes: &[u8], at: usize) -> Option<String> {
    let mut units = Vec::new();
    let mut cursor = at;
    loop {
        let unit = u16_at(bytes, cursor)?;
        if unit == 0 {
            break;
        }
        units.push(unit);
        cursor += 2;
    }
    Some(String::from_utf16_lossy(&units))
}

fn lnk_target(bytes: &[u8]) -> Option<PathBuf> {
    // ShellLinkHeader: 76 bytes, LinkFlags at offset 20.
    if bytes.len() < 76 || u32_at(bytes, 0)? != 0x4C {
        return None;
    }
    let flags = u32_at(bytes, 20)?;
    let mut cursor = 76;
    if flags & 0x1 != 0 {
        // LinkTargetIDList: u16 size, then that many bytes.
        cursor += 2 + u16_at(bytes, cursor)? as usize;
    }
    if flags & 0x2 == 0 {
        return None;
    }
    // LinkInfo.
    let info = cursor;
    let header_size = u32_at(bytes, info + 4)? as usize;
    let local_base = u32_at(bytes, info + 16)? as usize;
    let suffix = u32_at(bytes, info + 24)? as usize;
    let (base, suffix) = if header_size >= 0x24 {
        let local_base_unicode = u32_at(bytes, info + 28)? as usize;
        let suffix_unicode = u32_at(bytes, info + 32)? as usize;
        let base = if local_base_unicode != 0 {
            utf16_at(bytes, info + local_base_unicode)
        } else {
            ansi_at(bytes, info + local_base)
        };
        let suffix = if suffix_unicode != 0 {
            utf16_at(bytes, info + suffix_unicode)
        } else {
            ansi_at(bytes, info + suffix)
        };
        (base, suffix)
    } else {
        (
            ansi_at(bytes, info + local_base),
            ansi_at(bytes, info + suffix),
        )
    };
    let base = base.filter(|base| !base.is_empty())?;
    let target = match suffix.filter(|suffix| !suffix.is_empty()) {
        Some(suffix) if !base.ends_with(&suffix) => {
            let mut joined = base;
            if !joined.ends_with('\\') {
                joined.push('\\');
            }
            joined.push_str(&suffix);
            joined
        }
        _ => base,
    };
    Some(PathBuf::from(target))
}
