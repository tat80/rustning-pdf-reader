//! Embeds the Windows version resource that gives the exe its display name.
//!
//! Without a VERSIONINFO resource, Windows shows the raw file name in the
//! "Open with" menu and other app lists. With it, the FileDescription below
//! is shown instead. No-op on every other platform.

fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("FileDescription", "Rustning PDF Reader");
        res.set("ProductName", "Rustning PDF Reader");
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("OriginalFilename", "rustning-pdf-reader.exe");
        res.set_icon(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app_icon.ico"));
        res.compile()
            .expect("failed to compile the Windows version resource");
    }
}
