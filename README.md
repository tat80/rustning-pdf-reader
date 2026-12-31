# Rustning PDF Reader

![Startup screen (English / Japanese)](docs/images/startup.png)

[English](#english) | [日本語](#japanese)

<a id="english"></a>
## English

> This English section is a translation of the Japanese section below. If there are any differences, the Japanese section takes precedence.

A PDF reader specialized for viewing, written in Rust and using the Rust library [hayro](https://github.com/LaurenzV/hayro) for PDF parsing and rendering. Pages are prefetched in parallel on multiple threads, and the UI thread renders them with the GPU. Pages that have been loaded once are kept in a compressed cache, so showing them again is fast while memory use stays in check. It does not aim to be feature-rich — no editing, no annotation tools — and puts the comfort of reading (opening, scrolling, and jumping between pages) first.
This project is mostly vibe-coded, but it was built through accumulated human debugging and dialogue.

## Why it's fast

- **Rust rendering core**: Page parsing and rasterization are done in parallel on multiple threads with the Rust library hayro.
- **CPU/GPU split**: Rasterization runs on the CPU, and the GPU renders the finished page textures.
- **Compressed cache instead of re-rendering**: Rendered pages are stored compressed, just before they would become textures (the compressed cache). The default is the very fast LZ4; for pages that compress poorly — presumably image-heavy — JPEG is also tried (quality 95, where the loss on photos is practically imperceptible) and the smaller result wins. If lossy compression bothers you, turn on "Force LZ4 for the compressed cache" in settings and JPEG will not be used for pages loaded after that.
- **Page prefetching**: While you are not interacting, pages ahead of the visible range are prefetched, until either the whole document has been scanned or the caches fill up. Keeping the cache at zoomed-in resolution would use too much memory, so prefetching happens at a lower scale (governed by the prefetch basis setting). For detail when zoomed in, that scale would be blurry as-is, so just that region is drawn as a tile at full display resolution.
- **Texture cache**: Display textures for GPU rendering are cached too (the GPU work memory). Anything in this cache needs no re-rendering, so it is very fast. When the cache fills, the oldest entries are evicted. Pages on screen are never evicted, so usage can exceed the setting.

## Features

- Open PDFs
  - Desktop: "Open" button (OS file picker), a PDF path as a launch argument, drag & drop, file association
  - Select several files at once and they are shown as one continuous document, in selection order.
  - "Append" adds more PDFs behind the open one as a continuation. Page numbers of pages already open do not move.
- Password-protected PDFs are supported.
- Table of contents: shows the table of contents and jumps to the selected entry.
- Text display: the "Text" button in the toolbar shows the document text in a separate wrapping window, so it can be read by scrolling in one direction only. The text follows the reading position as you scroll.
- In-PDF links: clicking/tapping a link opens URLs in the browser and jumps to internal destinations.
- Search
  - Case sensitivity can be toggled (Aa button).
  - Progress (how many pages have been searched) is shown while searching.
- Text selection and copy
  - Desktop: turn on the text-selection button in the toolbar, then select with the mouse. A right-click menu (Copy / Select all / Select all on this page) is also available.
  - Android: long-press to select, adjust with the handles at both ends, and copy from the popup.
- Viewing
  - Move in all directions by mouse drag / flick.
  - The wheel scrolls toward the previous/next page. In horizontal layout, when a whole page fits, scrolling the wheel down moves toward the next page; when it does not fit, Shift+wheel scrolls horizontally.
  - Vertical or horizontal scrolling can be switched (the horizontal direction can also be set).
  - A button rotates the view in 90-degree steps.
- Navigation
  - Previous/next buttons, drag the slider, page-number input (Enter)
  - Jumps from the table of contents, links, search, and so on are kept in a history you can walk with the back/forward buttons or Alt+Left / Alt+Right.
  - Common keyboard shortcuts are supported (arrow keys, PageUp/PageDown, Space, Home/End, plus/minus keys to zoom, Ctrl/Cmd+0 for 100%, Ctrl+F for search, Esc to close search, Ctrl+T for contents).
  - Fullscreen (desktop only): F11 or the toolbar button toggles fullscreen, Esc leaves it.
- Zoom
  - + / - buttons and a percent field (20%-500% of true size), fit to width (fit to height while scrolling horizontally), actual size (100%)
  - Pinch in and out to zoom.
  - Double-tap zoom: double-click / double-tap zooms in or out to the configured percent in one step.
- Japanese display is supported (the Noto Sans JP font is bundled).

## Settings

![Settings dialog](docs/images/settings-en.png)

- Theme: system / light / dark. Default is system
- Language: Japanese / English. Default is the system language
- Display density (pt/inch): what 100% zoom means physically, and the basis for the width pages are rendered at. On first launch the device estimate goes in (Android: physical DPI divided by the density scale, about 160; Windows and Linux: 96).
- Double-tap zoom: the zoom percent for a double-click / double-tap. 20%-500% of true size; default 150% on desktop, 100% on Android
- Reverse horizontal scroll direction: by default, the document moves to the right, as if you grab it and drag it right
- Scroll by page when the page fits in the scroll direction (default off): scrolls page by page. When the page does not fit, normal scrolling is used
- Always show the scroll bar (default off): the main-axis bar is always shown
- Keep buttons visible while scrolling (default off): scrolling forward hides the toolbar, and scrolling back brings it back. Clicking/tapping the page toggles it. Turn this on and it stays visible
- Toolbar icon size: small / medium / large / extra large. Default is medium

For the Performance section, see Memory management below.

The License notices button shows the full third-party license texts.

### Memory management

There are two stores: the GPU work memory, which holds display textures, and the compressed cache, which holds rendered pages compressed. Both can be changed in the Performance section of the settings dialog, and changes take effect immediately.

- GPU work memory: the display texture cache. 100 MB by default on Android, 200 MB on desktop; configurable from 64 MB up (the cap is 1/4 of physical memory, and both stores together stay within 1/2). Evicted oldest-first, but pages on screen are never evicted, so the limit can be exceeded
- Compressed cache: an LZ4/JPEG hybrid. 100 MB by default, configurable from a 10 MB floor
  - Keeping rendered pages compressed means evicting a GPU texture does not require re-rendering
  - Lossless LZ4 by default; for pages where LZ4 compresses poorly (ratio under 3x), lossy JPEG (quality 95) is also tried and the smaller result wins. The chosen format is kept per page while the document is open
  - When space runs out, pages far from the visible range are evicted first
- Render threads: the number of threads rendering pages in parallel. The default and recommendation are half the physical core count (minimum 2), and the recommendation is shown in settings. Each thread holds its own render cache, so more threads also use more resources
- Prefetch basis: the zoom percent at which prefetching renders (shown as "Prefetch basis: n% (Recommended m%)"). It is an area ratio for the base image: at 100% the base is exactly true size; at 25% it is half the width and a quarter of the pixels, so the response is faster but the image is a bit soft until the tile layer covers it. On desktop the default and recommendation are 100%. On Android, true size follows the display density (about 160), so the default and recommendation scale the area back to the 96 convention, (96 / density)^2 (density 192 gives 25%); if the density cannot be estimated, 30%. Changing it drops the cached pages so they re-render at the new basis. For a faster response still, try lowering it by about 40% from the recommendation (for example 36% to about 22%)
- Force LZ4 for the compressed cache (default off): stops the switch to JPEG for pages where LZ4 compresses poorly, storing everything as lossless LZ4. Memory use grows, but operation should be slightly faster. Pages already cached stay as they are
- The defaults are modest about memory use. If comfort matters more, raise them to suit your machine's headroom. If you are unsure how much is enough, turn on "Show memory info as overlay" and look at the actual usage
- Show memory info as overlay (default off): the bottom-left overlay shows each store as usage / limit, under the same names as in the settings dialog ("GPU work memory", "Compressed cache"), followed by each store's page count
- Reset to defaults: returns the Performance settings to their defaults and drops the cached pages
- If saved settings do not fit this device's memory, the memory settings are reset to defaults (the theme is kept)

#### Where the settings file lives

The settings file is in `key=value` format, stored at:

- Windows: `%APPDATA%\rustning-pdf-reader\settings.txt`
- Android: the app's private data directory
- Other: `~/.config/rustning-pdf-reader/settings.txt`

## Not implemented yet

- Bookmarks

## Architecture

```mermaid
flowchart LR
    User[User input]
    Desktop["desktop/src/main.rs<br/>eframe entry point (desktop)"]
    Android["android/src/lib.rs<br/>android_main → run_android"]
    App["app/<br/>PdfReaderApp<br/>state management, UI events"]
    View["view/<br/>scrolling view, page operations"]
    Layout["scrolling/layout.rs<br/>page layout, scroll position"]
    Design["platform/design.rs<br/>page spacing"]
    Cache["rendering/cache.rs<br/>texture and compressed-image caches"]
    Render["rendering/pool/<br/>render threads (catch_unwind, restartable)"]
    Hayro["hayro<br/>PDF loading and page rendering (pure Rust)"]
    Display["rendering/display.rs<br/>decode workers (2 lanes)"]
    Search["text/search.rs<br/>dedicated search thread"]
    Settings["config/settings.rs<br/>settings load/save"]
    Egui["egui (glow / OpenGL)<br/>image textures, screen output"]
    PDF[(PDF files)]

    User --> App
    Desktop --> App
    Android --> App
    App <-->|settings| Settings
    App --> View
    View --> Layout
    Design --> Layout
    View --> Cache
    Cache -->|render requests| Render
    Render --> Hayro
    PDF --> Hayro
    Hayro -->|compress RGBA image (LZ4/JPEG)| Render
    Render -->|render results| Cache
    App -->|search requests| Search
    Search -->|search results| App
    Cache -->|display requests| Display
    Display -->|decode, RGBA image| Cache
    Cache -->|egui textures| Egui
    Egui --> View
```

`PdfReaderApp` manages the screen state and talks to the render pool. PDFs are parsed and pages are rasterized in parallel by dedicated threads (half the physical core count by default), each holding its own `Pdf` and `RenderCache`. Compressed pages are decoded on two background lanes (wanted pages first, prefetch behind them), and only pages in the visible range become egui textures.

## Third-party licenses

The project's own code is available under either [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE). That does not replace the licenses of bundled third-party fonts and libraries. The full third-party license texts are collected in [THIRD_PARTY_LICENSES.txt](./THIRD_PARTY_LICENSES.txt) (regenerate with `scripts/generate-third-party-licenses.py` after dependency updates), embedded in the binary, and viewable from Settings > License notices:

- **Noto Sans JP** (`fonts/NotoSansJP-VF.ttf`) is embedded in the executable and provided under the SIL Open Font License 1.1; the license text is in [fonts/OFL.txt](./fonts/OFL.txt) and must accompany redistributed binaries.
- **Material Symbols** (`fonts/MaterialSymbolsRounded_Filled-Regular.ttf`) is embedded likewise and provided under Apache-2.0.
- **eframe's default fonts** (the `default_fonts` feature) come from `epaint_default_fonts` under OFL-1.1 and the Ubuntu Font Licence; include the third-party notices of the dependency crates when redistributing.
- **hayro** is a pure-Rust crate family; include the licenses of `hayro`, `hayro-interpret`, and the rest (MIT OR Apache-2.0) with the dependency notices.
- **jpeg-encoder** is MIT OR Apache-2.0 and additionally carries the IJG (Independent JPEG Group) notice terms; keep that notice with the dependency notices.
- All other dependencies are permissively licensed (MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, Zlib, BSD, ISC, BSL-1.0, Unlicense, 0BSD, Unicode-3.0). `self_cell` is dual-licensed under Apache-2.0 OR GPL-2.0-only, and this project relies on the permissive Apache-2.0 option.
- The dependency set differs slightly by platform: the Android build's extra crates (android-activity, jni, the ndk family) are all MIT / Apache-2.0, while the desktop builds additionally pull in Unicode-3.0 (the ICU crates, via URL handling) and Apache-2.0 WITH LLVM-exception (rustix). Both are notice-only obligations.

## Running the binary (system requirements)

- **Windows 10 or later**: the Microsoft Visual C++ 2015-2022 Redistributable (x64) is required. An OpenGL 2.0-or-later capable graphics driver is also required (the usual Windows Update / GPU-vendor driver satisfies this).
- **Linux**: a Wayland or X11 graphical session and the usual GUI system libraries, which a normal desktop installation already provides. The binary directly links only glibc (`libc`/`libm`/`libgcc_s`); the Wayland/X11, xkbcommon, EGL/OpenGL, and D-Bus libraries are loaded at runtime. On a minimal Ubuntu/Debian system (including WSL without GUI libraries), install for example: `sudo apt install libwayland-client0 libwayland-egl1 libxkbcommon0 libxkbcommon-x11-0 libegl1 libgl1 libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libxrender1 libdbus-1-3`. The "Open" file dialog additionally needs `xdg-desktop-portal` with a GTK/GNOME/KDE backend, or `zenity` as a fallback.
- **macOS**: nothing extra to install.
- **Android**: arm64-v8a, Android 7.0 (API 24) or later. No additional runtime is needed.

The code is written with multiple platforms in mind, but not every environment is guaranteed to work: development and testing happen mainly on Windows and Android, and macOS is untested (no development machine available).

The executable accepts a PDF as a launch argument:

```powershell
rustning-pdf-reader.exe sample.pdf
```

## Building from source

### Desktop

The default package is the desktop app (`desktop/`). You can build with:

```powershell
cargo build --release
```

The executable is written to `target/release/rustning-pdf-reader.exe`.

To build on Linux / Mac with the binary named `rnpdf`, use this script. It creates `target/release/rnpdf`. The executable works standalone, so it can be moved to any directory (plain `cargo build --release` is also fine if you don't need the shorter name).

```sh
sh scripts/build-desktop-unix.sh
```

#### Build-time packages on Linux (Ubuntu / WSL)

Building the desktop app on Linux needs GUI system libraries. On Ubuntu (including WSL), install them with:

```sh
sudo apt update && sudo apt install -y pkg-config libwayland-dev libxkbcommon-dev libegl-dev libgl-dev libfontconfig-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libxinerama-dev
```

Note: a binary built against a newer glibc does not run on a distribution with an older glibc, so build on the target distribution (or an older one) when distributing.

The tests target the library (`src/`). Since the default package is the desktop app, name the library package explicitly:

```powershell
cargo test -p rustning-pdf-reader
```

### Android APK

The Android build currently targets `arm64-v8a`. It requires the Android SDK/NDK, a JDK, and `cargo-apk2` (a fork with Java compilation support, needed because the app includes a Java activity). PDF rendering is pure Rust (hayro), so no native libraries need to be fetched or placed by hand. The Android package is in [android/](./android/), and `cargo-apk2` is run from that folder.

`cargo-apk2` finds the SDK and JDK through the `ANDROID_HOME` (or `ANDROID_SDK_ROOT`) and `JAVA_HOME` environment variables. If you use the release script below, this setup is unnecessary: the script automatically uses `%LOCALAPPDATA%\Android\Sdk` and Android Studio's JBR.

`cargo apk2 build` reads the following environment variables and fails with `Android SDK is not found` if they are unset, so set them first. The values below are the Android Studio defaults; adjust the NDK version folder to your install.

```powershell
[Environment]::SetEnvironmentVariable('ANDROID_HOME', "$env:LOCALAPPDATA\Android\Sdk", 'User')
[Environment]::SetEnvironmentVariable('ANDROID_NDK_HOME', "$env:LOCALAPPDATA\Android\Sdk\ndk\28.2.13676358", 'User')
[Environment]::SetEnvironmentVariable('JAVA_HOME', 'C:\Program Files\Android\Android Studio\jbr', 'User')
```

Then open a fresh terminal and run:

```powershell
rustup target add aarch64-linux-android
cargo install cargo-apk2
cd android
cargo apk2 build --release
cd ..
```

The APK is written to `target\release\apk\rustning-pdf-reader.apk` at the workspace root.

For a release-signed APK, use the following script. It reads these two files from `%USERPROFILE%\.android\`:

- `rustning-pdf-reader-release.keystore`: the release keystore. Keep exactly one key entry in it (the script does not name an alias, so with several entries it cannot tell which key to sign with).
- `rustning-pdf-reader-release-password.xml`: the keystore password, protected with Windows DPAPI.

Create them once, as follows:

```powershell
New-Item -ItemType Directory -Force "$env:USERPROFILE\.android" | Out-Null
keytool -genkeypair -v -keystore "$env:USERPROFILE\.android\rustning-pdf-reader-release.keystore" -alias release -keyalg RSA -keysize 2048 -validity 10000
Read-Host "Enter the keystore password" -AsSecureString | Export-Clixml "$env:USERPROFILE\.android\rustning-pdf-reader-release-password.xml"
```

`keytool` creates the keystore file and asks for the password to set on it. In the second command, enter that same keystore password. `Export-Clixml` encrypts the password with Windows DPAPI and saves it as XML. The keystore file itself is not contained in the password file.

If you already have a keystore file, skip the `keytool` step and run only the `Export-Clixml` step. The password you enter must be the existing keystore's password; saving a different one makes the script fail to sign. You can check that there is exactly one entry with:

```powershell
keytool -list -keystore "$env:USERPROFILE\.android\rustning-pdf-reader-release.keystore"
```

After creating the files, run:

```powershell
.\scripts\build-android-release.ps1
```

The signed APK is written to `target\release\apk\rustning-pdf-reader.apk`. Do not commit the keystore or password files to the repository. If you lose them, you can no longer ship updates signed with the same key.

To add another Android ABI, you need the corresponding Rust target and a matching `build_targets` setting in [android/Cargo.toml](./android/Cargo.toml).

## Feedback

If you run into a bug or have a feature request, please let me know by any means available to you (for example, a GitHub issue). Reports of any kind are welcome.

---
<a id="japanese"></a>
## 日本語

PDFの解析・描画にRust製ライブラリ[hayro](https://github.com/LaurenzV/hayro)を使い、本ソフトもRustで書かれた閲覧用途特化のPDFリーダーです。マルチスレッドで各ページを並列に先読み処理しつつ、UIスレッドでGPUレンダリングします。一度読み込んだページは圧縮してキャッシュすることで、再表示を高速化しつつメモリ消費を抑制します。編集や注釈といった多機能化は目指さず、開く・スクロールする・ページ間をジャンプするといった閲覧の快適さを重視しています。
なお、本プロジェクトはほぼバイブコーディングですが、人力デバッグや対話を積み重ねて作成しました。

## 高速化の工夫

- **Rust製描画コア**: 各ページの解析とラスタライズはRust製ライブラリhayroを用いて、マルチスレッドで並列に行います。
- **CPUとGPUの役割分担**: ページのラスタライズはCPUで行い、GPUは完成したページのテクスチャをレンダリングします。
- **圧縮キャッシュで再描画を減らす**: 描画済みページは、テクスチャにする直前のデータを圧縮して保持します（圧縮キャッシュ）。基本は超高速なLZ4で圧縮し、圧縮率が悪いページは画像が多いと推測しJPEG（品質95で、写真に対して使えば劣化はほぼ知覚できません）も試して、より小さくなる方を採用します。非可逆圧縮が気になる場合は設定の「圧縮キャッシュにLZ4を強制する」をオンにすると、以後の読込みではJPEG圧縮を使いません。
- **ページの先読み**: ユーザーが操作を止めている間、表示範囲の先のページを先読みします。全ページ走査するか、キャッシュがいっぱいになるまで続けます。ズーム時の高解像度状態でキャッシュを保持するとメモリ消費が激しいため、低めの倍率で先読みを行います（設定の先読み基準倍率によります）。拡大時の細部に関しては、そのままでぼやけるので、その部分だけ実解像度でタイル描画します。
- **テクスチャキャッシュ**: GPU描画の表示用テクスチャもキャッシュされます（ワークGPUメモリ）。このキャッシュに乗っている物は再描画しなくてよいため非常に高速です。キャッシュが一杯になると古い方から破棄します。表示中のページは破棄しないので設定以上に消費する可能性があります。

## 機能

- PDFを開く
  - 「開く」ボタンから開く（OS標準のファイル選択）
  - 起動時のPDFパス引数、ドラッグ&ドロップ、ファイルの関連付けから開く
  - 開く時にファイルを複数選択すると、選択順に連続して表示します
  - 「追加読込」で、開いているPDFの後ろに別のPDFを連続して表示できます
- パスワード付きPDFの表示に対応
- 目次: 目次表示機能と選択項目へのジャンプ機能
- テキスト表示: ツールバーの「テキスト」ボタンで、文書内のテキストを折り返しのある別ウインドウに表示します。1方向へのスクロールでテキストを読むことができ、本文のスクロールに合わせて表示位置も追従します。
- PDF内のリンククリック／タップ: URLはブラウザで開き、文書内リンクはその位置へ移動します
- 検索
  - 大文字と小文字の区別を切替できます（Aaボタン）
  - 検索中は進捗（何ページ目まで検索したか）を表示します
- テキスト選択とコピー
  - デスクトップ: ツールバーのテキスト選択ボタンをオンにしてからマウスで範囲選択します。右クリックメニュー（コピー／全て選択／このページを全選択）
  - Android: ロングタップで範囲選択し、両端のハンドルで調整してポップアップからコピーできます
- 表示
  - マウスドラッグ／フリックで上下左右に移動
  - ホイールでスクロールします。横スクロール設定時は、ページ全体が収まる場合はホイール下操作で次のページ方向へスクロールします。通常時は、Shift+ホイールで横スクロールします
  - 縦または横スクロールを切替できます(左右方向も指定可能です)
  - 90度ずつ回転するボタン有り
- ページ移動
  - 前・次ページボタン、スライダーを掴んで移動、ページ番号直接入力（Enter）
  - 目次・リンク・検索などでの移動は履歴に残り、戻る／進むボタンやAlt+←／Alt+→で辿れます
  - 一般的なキーボードショートカットに対応しています（矢印キー、PageUp/PageDown、Space、Home/End、＋／−キーで拡大縮小、Ctrl/Cmd+0で100%、Ctrl+Fで検索、ESCで検索を閉じる、Ctrl+Tで目次）
  - フルスクリーン表示（デスクトップ版のみ）: F11またはツールバーのボタンでフルスクリーン切替、再度押すかESCで解除します
- 拡大縮小
  - +/−ボタンと%入力（20%〜500%）、幅合わせ（横スクロール時は高さ合わせ）、実寸（100%）
  - ピンチイン・アウト操作で、拡大・縮小可能
  - ダブルタップズーム: ダブルクリック／ダブルタップで、既定倍率へ一発拡大・縮小が可能です
- 日本語表示可能（日本語フォントNoto Sans JPを同梱しています）

## 設定

![設定ダイアログ](docs/images/settings-ja.png)

- テーマ: システム／ライト／ダーク。既定はシステム
- 言語: 日本語／英語。既定はシステムの言語
- 画面密度 (pt/インチ): 100%表示が物理的にどの大きさになるかと、ページを描画する幅の基準。初回起動時に端末からの推定値が入ります（Androidは物理DPI÷密度で160前後、Windows・Linuxは96）。
- ダブルタップズーム: ダブルクリック／ダブルタップした時の倍率。既定はデスクトップ150%、Android 100%
- 左右スクロールの向きを反対にする: 既定は文書を右へスクロール
- スクロール方向に画面が収まっている時はページ単位でスクロール（既定オフ）: ページ単位でスクロールするようにします。画面に収まっていない場合は通常のスクロールを行います。
- スクロールバーを常時表示する（既定オフ）: 主方向のスクロールバーを常時表示します
- スクロールした時にボタン類を非表示にしない（既定オフ）: 先へスクロールするとツールバーを隠します。手前に戻ると再表示されます。ページをクリック／タップすると表示と非表示が切り替わります。オンにすると常時表示になります。
- ツールバーのアイコンサイズ: 小／中／大／特大から選択。既定は中です。

パフォーマンス欄に関しては以下のメモリ管理を参照ください。
「ライセンス表記」ボタンからは、サードパーティライセンスの全文が見られます。

### メモリ管理

保存領域は2つあります。表示用テクスチャを持つワークGPUメモリと、描画済みページを圧縮して持つ圧縮キャッシュです。どちらも設定ダイアログのパフォーマンス欄で変えられて、変更はすぐ効きます。

- ワークGPUメモリ: 表示用テクスチャのキャッシュ。既定はAndroid 100 MB、デスクトップ 200 MBで、64 MBから変更できます（上限は物理メモリの1/4、2つの合計で物理メモリの1/2以内）。古い方から破棄しますが、表示中のページは破棄しないので、上限を超えることもあります
- 圧縮キャッシュ: LZ4とJPEGのハイブリッド。既定100 MBで、最低10 MBから変更できます
  - 描画済みページを圧縮して持つので、GPUのテクスチャが破棄されても描き直さずに済みます
  - 基本は可逆のLZ4。圧縮率が悪い（3倍未満の）ページは非可逆のJPEG（品質95）も試して、小さい方を採用します。決めた方式は、その文書を開いている間ページごとに保持されます
  - 足りなくなったら、表示範囲から遠いページから破棄します
- 処理スレッド数: ページを並列に描画するスレッドの数。既定・推奨は物理コア数の半分（最低2）で、推奨値は設定画面に出ます。スレッドごとに描画用キャッシュを持つので、増やすほど資源も食います
- 先読み基準倍率: 何%の倍率で先読みするか（「先読み基準倍率: n% (推奨m%)」と表示）。基礎画像の面積比で、100%なら実寸そのまま、25%なら幅半分・画素数1/4で応答は早くなりますが、タイル描画されるまでは少しぼやけます。デスクトップは初期値も推奨も100%。Androidは実寸が画面密度（160前後）に従うので、初期値と推奨値は面積を96の慣習に合わせた (96 ÷ 密度)^2（密度192なら25%）で、推定できない場合は30%。変えるとキャッシュ済みページは破棄されて、新しい基準で描き直されます。もっと応答を速くしたい場合は、推奨値から4割ほど下げてみてください（例：36%→22%前後）
- 圧縮キャッシュにLZ4を強制する（既定オフ）: LZ4の圧縮率が悪い時にJPEGへ切り替えるのをやめて、全部可逆のLZ4で保存します。メモリは増えますが、動作は少し速くなると思います。既にキャッシュ済みのページはそのままです
- 初期設定は控えめのメモリ消費にしています。快適さを優先するなら、マシンの余裕に合わせて増やしてください。目安が分からなければ「メモリ情報をオーバーレイ表示」をオンにして、実際の消費量を見てください
- メモリ情報をオーバーレイ表示（既定オフ）: 画面左下に、各領域の使用量が「使用量 / 設定値」で出ます。名前は設定ダイアログと同じ「ワークGPUメモリ」「圧縮キャッシュ」で、続けて各領域に入っているページ数も出ます
- デフォルトに戻す: パフォーマンス欄を既定値に戻して、キャッシュ済みページを破棄します
- 保存された設定がこの端末のメモリ量に合わない場合は、メモリ設定を既定値に戻します（テーマはそのまま）

#### 設定ファイルの保存先

設定ファイルは `key=value` 形式で、保存先は次の通りです。

- Windows: `%APPDATA%\rustning-pdf-reader\settings.txt`
- Android: アプリの内部データ領域
- その他: `~/.config/rustning-pdf-reader/settings.txt`

## 未実装の機能

- しおり

## アーキテクチャ

```mermaid
flowchart LR
    User[ユーザー操作]
    Desktop["desktop/src/main.rs<br/>デスクトップ版のeframe起動"]
    Android["android/src/lib.rs<br/>android_main → run_android"]
    App["app/<br/>PdfReaderApp<br/>状態管理・UIイベント"]
    View["view/<br/>スクロール表示・ページ操作"]
    Layout["scrolling/layout.rs<br/>ページ配置・スクロール位置"]
    Design["platform/design.rs<br/>ページ間隔"]
    Cache["rendering/cache.rs<br/>テクスチャ・圧縮画像キャッシュ"]
    Render["rendering/pool/<br/>描画スレッド（catch_unwind・再起動可能）"]
    Hayro["hayro<br/>PDF読込・ページ描画（純Rust）"]
    Display["rendering/display.rs<br/>展開ワーカー（2レーン）"]
    Search["text/search.rs<br/>検索専用スレッド"]
    Settings["config/settings.rs<br/>設定の保存・読み込み"]
    Egui["egui（glow / OpenGL）<br/>画像テクスチャ・画面表示"]
    PDF[(PDFファイル)]

    User --> App
    Desktop --> App
    Android --> App
    App <-->|設定| Settings
    App --> View
    View --> Layout
    Design --> Layout
    View --> Cache
    Cache -->|描画要求| Render
    Render --> Hayro
    PDF --> Hayro
    Hayro -->|RGBA画像を圧縮（LZ4/JPEG）| Render
    Render -->|描画結果| Cache
    App -->|検索要求| Search
    Search -->|検索結果| App
    Cache -->|表示要求| Display
    Display -->|展開・RGBA画像| Cache
    Cache -->|eguiテクスチャ| Egui
    Egui --> View
```

`PdfReaderApp`が画面状態と描画プールとの通信を管理します。PDFの読み込み・ページ描画は物理コア数の半分を既定とする専用スレッドで並列に行い、各スレッドが自分の`Pdf`と`RenderCache`を保持します。圧縮画像の展開は2つのバックグラウンドレーン（表示待ちを優先し、先読みはその後ろ）で行い、表示範囲のページだけをeguiのテクスチャにします。

## サードパーティライセンス

本プロジェクト自身のコードは [MIT](./LICENSE-MIT) または [Apache-2.0](./LICENSE-APACHE) のいずれかで利用できます。これらのライセンスは、以下のサードパーティフォントやライブラリのライセンスを置き換えるものではありません。サードパーティライセンスの全文は [THIRD_PARTY_LICENSES.txt](./THIRD_PARTY_LICENSES.txt) に集約してあり（依存更新時は `scripts/generate-third-party-licenses.py` で再生成してください）、実行ファイルに埋め込まれ、設定画面の「ライセンス表記」から表示できます。

- **Noto Sans JP** (`fonts/NotoSansJP-VF.ttf`) は実行ファイルに埋め込まれ、SIL Open Font License 1.1で提供されています。ライセンス本文は [fonts/OFL.txt](./fonts/OFL.txt) にあります。実行ファイルを配布する場合は、このライセンス本文も配布物に含めてください。
- **Material Symbols** (`fonts/MaterialSymbolsRounded_Filled-Regular.ttf`) も同様に埋め込まれ、Apache-2.0で提供されています。
- **eframeのデフォルトフォント** (`default_fonts` feature) は `epaint_default_fonts` に含まれ、OFL-1.1とUbuntu Font Licenceで提供されています。配布時は依存クレートのサードパーティライセンス通知も含めてください。
- **hayro** は純Rustのクレートで、`hayro`・`hayro-interpret` などのライセンス（MIT OR Apache-2.0）は依存クレートのサードパーティライセンス通知に含めてください。
- **jpeg-encoder** はMIT OR Apache-2.0に加え、IJG（Independent JPEG Group）の表示条件が付きます。その通知も依存クレートのライセンス通知に含めてください。
- その他の依存はすべて寛容なライセンス（MIT、Apache-2.0、Apache-2.0 WITH LLVM-exception、Zlib、BSD、ISC、BSL-1.0、Unlicense、0BSD、Unicode-3.0）です。`self_cell` はApache-2.0とGPL-2.0-onlyの選択式で、本プロジェクトは寛容側のApache-2.0を選択しています。
- 依存構成はプラットフォームで少し異なります。Android版の追加クレート（android-activity、jni、ndk系）はすべてMIT / Apache-2.0ですが、デスクトップ版にはUnicode-3.0（URL処理経由のICU系）とApache-2.0 WITH LLVM-exception（rustix）が加わります。いずれも表示義務のみです。

## バイナリを使う場合（動作環境）

- **Windows**: 「Microsoft Visual C++ 2015-2022 再頒布可能パッケージ（x64）」が必要です。また、OpenGL 2.0以上に対応したグラフィックスドライバが必要です（通常のWindows Update／GPUメーカーのドライバで問題ありません）。
- **Linux**: WaylandまたはX11のグラフィカルセッションと、通常のGUIシステムライブラリが必要です（通常のデスクトップ環境には最初から入っています）。バイナリが直接リンクするのはglibc（`libc`／`libm`／`libgcc_s`）だけです。最小構成のUbuntu／Debian（GUIライブラリのないWSL含む）では、例えば次を導入してください: `sudo apt install libwayland-client0 libwayland-egl1 libxkbcommon0 libxkbcommon-x11-0 libegl1 libgl1 libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libxrender1 libdbus-1-3`。「開く」のファイルダイアログには、さらに `xdg-desktop-portal` とGTK／GNOME／KDEのいずれかのバックエンド、またはフォールバックとして `zenity` が必要です。
- **macOS**: 追加で導入が必要なものはありません。
- **Android**: arm64-v8a、Android 7.0（API 24）以上。追加のランタイム不要です。

マルチプラットフォームを意識して開発していますが、すべての環境での動作を保証するものではありません。動作確認は主に Windows と Android で行っており、macOS については開発環境がないためテストできていません。

実行ファイルは、PDFを起動時引数として渡せます。

```powershell
rustning-pdf-reader.exe sample.pdf
```

## ソースからビルドする場合

### デスクトップ版

既定のパッケージはデスクトップ版（`desktop/`）になっています。次のコマンドでビルドできます。

```powershell
cargo build --release
```

実行ファイルは `target/release/rustning-pdf-reader.exe` に出力されます。

Linux / Mac でビルドし、バイナリ名を `rnpdf` に短縮する場合は次のスクリプトを使います。`target/release/rnpdf` が作成されます。実行ファイル単体で動作するため、任意のディレクトリに移動しても大丈夫です（実行ファイル名の短縮が不要な場合は`cargo build --release`でも問題ありません）。

```sh
sh scripts/build-desktop-unix.sh
```

#### Linux（Ubuntu / WSL）でビルド時に必要なパッケージ

Linux でデスクトップ版をビルドするには、GUI関連のシステムライブラリが必要です。Ubuntu（WSL含む）では次のコマンドで導入します。

```sh
sudo apt update && sudo apt install -y pkg-config libwayland-dev libxkbcommon-dev libegl-dev libgl-dev libfontconfig-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libxinerama-dev
```

なお、新しいglibcに対してビルドしたバイナリは古いglibcのディストリビューションでは動かないため、配布する場合は対象（またはそれより古い）ディストリビューションでビルドしてください。

テストはライブラリ（`src/`）のものを対象にします。既定のパッケージがデスクトップ版なので、次のように指定します。

```powershell
cargo test -p rustning-pdf-reader
```

### Android APK

Android向けは現在 `arm64-v8a` を対象にしています。Android SDK/NDK、JDKと `cargo-apk2` が必要です（Java製アクティビティを含むため、Javaコンパイル対応の `cargo-apk2` を使います）。PDF描画はhayro（純Rust）のため、別途ライブラリを取得・配置する必要はありません。Androidのパッケージは [android/](./android/) にあり、`cargo-apk2` はそのフォルダから実行します。

`cargo-apk2` は環境変数 `ANDROID_HOME`（または `ANDROID_SDK_ROOT`）と `JAVA_HOME` からSDKとJDKを探します。下記のリリーススクリプトを使う場合は、スクリプトが `%LOCALAPPDATA%\Android\Sdk` とAndroid StudioのJBRを自動で使うため、この設定は不要です。

`cargo apk2 build` は次の環境変数を参照します。未設定だと `Android SDK is not found` で失敗するため、先に設定してください。以下は Android Studio の既定の場所を指定する例です（NDK のバージョンフォルダは環境に合わせてください）。

```powershell
[Environment]::SetEnvironmentVariable('ANDROID_HOME', "$env:LOCALAPPDATA\Android\Sdk", 'User')
[Environment]::SetEnvironmentVariable('ANDROID_NDK_HOME', "$env:LOCALAPPDATA\Android\Sdk\ndk\28.2.13676358", 'User')
[Environment]::SetEnvironmentVariable('JAVA_HOME', 'C:\Program Files\Android\Android Studio\jbr', 'User')
```

設定後は、ターミナルを開き直してから次を実行します。

```powershell
rustup target add aarch64-linux-android
cargo install cargo-apk2
cd android
cargo apk2 build --release
cd ..
```

APKはワークスペースルートの `target\release\apk\rustning-pdf-reader.apk` に出力されます。

リリース署名付きAPKをビルドする場合は、次のスクリプトを使います。スクリプトは `%USERPROFILE%\.android\` にある以下の2ファイルを読み込みます。

- `rustning-pdf-reader-release.keystore`: リリース用keystore。キーエントリは1つだけにしてください（エイリアスは指定していないため、複数あると署名に使うキーを決められません）。
- `rustning-pdf-reader-release-password.xml`: keystoreのパスワードを Windows DPAPI で保護したファイル。

初回のみ、次の手順で作成します。

```powershell
New-Item -ItemType Directory -Force "$env:USERPROFILE\.android" | Out-Null
keytool -genkeypair -v -keystore "$env:USERPROFILE\.android\rustning-pdf-reader-release.keystore" -alias release -keyalg RSA -keysize 2048 -validity 10000
Read-Host "keystoreのパスワードを入力" -AsSecureString | Export-Clixml "$env:USERPROFILE\.android\rustning-pdf-reader-release-password.xml"
```

`keytool` が keystore ファイルを作成し、そのときに設定したパスワードを求めます。2つ目のコマンドでは、同じ keystore パスワードを入力してください。Export-Clixml は、そのパスワードを Windows DPAPI で暗号化して XML に保存します。keystore ファイル自体はパスワードファイルに含まれません。

既に keystore ファイルがある場合は、`keytool` の手順は不要です。Export-Clixml の手順だけ実行してください。その際、入力するパスワードは既存の keystore のパスワードでなければなりません。違うパスワードを保存すると、スクリプトは署名に失敗します。エントリ数が1つかどうかは次で確認できます。

```powershell
keytool -list -keystore "$env:USERPROFILE\.android\rustning-pdf-reader-release.keystore"
```

作成後、次を実行します。

```powershell
.\scripts\build-android-release.ps1
```

署名済みAPKは `target\release\apk\rustning-pdf-reader.apk` に出力されます。keystoreとパスワードのファイルはリポジトリに含めないでください。紛失すると同じ署名で更新できなくなります。

別のAndroid ABIを追加する場合は、対応するRustターゲットと [android/Cargo.toml](./android/Cargo.toml) の `build_targets` 設定が必要です。

## フィードバック

不具合や要望がありましたら、GitHubのissueなど、なんらかの方法でご連絡をお寄せください。どんなご報告でも歓迎します。
