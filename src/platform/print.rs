//! Printing through the operating system, with no added
//! dependencies: the PDF file itself is handed to the OS
//! print path (the associated app's print verb on Windows,
//! CUPS `lp` on Linux and macOS, `PrintManager` on Android),
//! so the print dialog and paper settings are the system's.

use std::path::Path;

/// Prints one PDF file through the OS. Returns the failure
/// message so the caller can show it; a print verb missing
/// from the PDF association (for example when this app is
/// the associated app) is the common Windows failure.
pub(crate) fn print_pdf(path: &Path) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        if let Some(path) = path.to_str() {
            crate::platform::android_picker::print_pdf_on_android(path);
        }
        Ok(None)
    }
    #[cfg(windows)]
    {
        // Start-Process -Verb Print uses the PDF association's
        // print verb, the same as Explorer's Print command.
        // Hidden and captured, so a failure is reported in the
        // app instead of flashing a console window.
        let quoted = format!("'{}'", path.display().to_string().replace('\'', "''"));
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!("Start-Process -FilePath {quoted} -Verb Print"),
            ])
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            return Ok(None);
        }
        // No print verb on the association (for example this
        // app is the default PDF app): hand the file to Edge,
        // whose PDF viewer prints with Ctrl+P.
        let edge = [
            std::env::var_os("ProgramFiles(x86)"),
            std::env::var_os("ProgramFiles"),
            std::env::var_os("LOCALAPPDATA"),
        ]
        .into_iter()
        .flatten()
        .map(|base| std::path::PathBuf::from(base).join("Microsoft/Edge/Application/msedge.exe"))
        .find(|candidate| candidate.is_file());
        if let Some(edge) = edge
            && std::process::Command::new(edge)
                .arg("--new-window")
                .arg(path)
                .spawn()
                .is_ok()
        {
            return Ok(Some(
                "印刷動詞が無いためEdgeで開きました。Ctrl+Pで印刷してください。".to_string(),
            ));
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr.trim();
        Err(if message.is_empty() {
            format!("印刷を開始できませんでした ({})", output.status)
        } else {
            message.to_string()
        })
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let output = std::process::Command::new("lp")
            .arg(path)
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(None)
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }
    #[cfg(not(any(
        target_os = "android",
        windows,
        target_os = "linux",
        target_os = "macos"
    )))]
    {
        let _ = path;
        Ok(None)
    }
}
