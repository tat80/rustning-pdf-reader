package io.github.tat80.rustningpdfreader;

import android.app.ActivityManager;
import android.app.ApplicationExitInfo;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ActivityNotFoundException;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import android.os.Build;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.print.PageRange;
import android.print.PrintAttributes;
import android.print.PrintDocumentAdapter;
import android.print.PrintDocumentInfo;
import android.print.PrintManager;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.view.WindowInsets;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;

/**
 * The app's activity: {@link NativeActivity} runs the Rust code, this subclass
 * adds the system document picker that NativeActivity cannot offer on its own.
 *
 * Rust calls {@link #openPdfPicker()} through JNI. The picked documents are copied
 * into the app's internal storage (a content URI cannot be handed to Rust as a
 * file) and each copy's path is reported back through {@link #nativeOnPdfPicked},
 * in selection order, followed by {@link #nativeOnPickerBatchEnd}.
 */
public final class PdfPickerActivity extends NativeActivity {
    private static final int REQUEST_OPEN_PDF = 0x5046; // "PF"

    static {
        // NativeActivity loads this library for its own glue, but ART only
        // resolves the native methods below if the library is also registered
        // for this class's classloader. Loading an already loaded library is
        // a no-op, so this is safe.
        System.loadLibrary("rustning_pdf_reader_android");
    }

    /** Receives one copied PDF's absolute path, or null when that copy failed. */
    private static native void nativeOnPdfPicked(String path);

    /** Receives the copied PDF of a VIEW intent, or null when that copy failed. */
    private static native void nativeOnIntentPdf(String path);

    /** Marks the end of a picker batch started by {@link #openPdfPicker}. */
    private static native void nativeOnPickerBatchEnd();

    /** Receives the window's top inset in physical pixels (status bar or cutout). */
    private static native void nativeOnStatusBarInset(int topPx);

    /** Receives the display density in egui points (dp) per physical inch. */
    private static native void nativeOnDisplayDpi(float pointsPerInch);

    /** Tells Rust about a back press. Rust decides whether it shows the exit hint or exits. */
    private static native void nativeOnBackPressed();

    /** Text the soft keyboard committed (for example Japanese input) for the focused field. */
    private static native void nativeOnImeText(String text);

    /** Composing (not yet committed) text from the soft keyboard; empty clears the preview. */
    private static native void nativeOnImeComposing(String text);

    /** The soft keyboard asks to delete characters around the cursor. */
    private static native void nativeOnImeDelete(int beforeChars, int afterChars);

    /** Delete or enter key sent by the soft keyboard; the value is the Android key code. */
    private static native void nativeOnImeKey(int keyCode);

    /** Receives text and keys from the soft keyboard for every egui text field. */
    private TextInputView textInput;

    /** Last inset sent to Rust; -1 until the first report. Only touched on the UI thread. */
    private int lastTopInsetPx = -1;

    /**
     * Session restore is only for recovering from an OS kill. When the
     * previous process died because the user removed the task (swipe in
     * Recents, force stop), delete the saved session before the native
     * side can restore it. Runs before super.onCreate, which starts
     * the native thread. The timestamp guard keeps an old user-exit
     * record from deleting a session saved by a later run.
     */
    private void clearSessionAfterUserExit() {
        if (Build.VERSION.SDK_INT < 30) {
            return;
        }
        try {
            ActivityManager manager =
                    (ActivityManager) getSystemService(Context.ACTIVITY_SERVICE);
            List<ApplicationExitInfo> exits =
                    manager.getHistoricalProcessExitReasons(getPackageName(), 0, 1);
            if (exits.isEmpty()) {
                return;
            }
            ApplicationExitInfo last = exits.get(0);
            int reason = last.getReason();
            if (reason != ApplicationExitInfo.REASON_USER_REQUESTED
                    && reason != ApplicationExitInfo.REASON_USER_STOPPED) {
                return;
            }
            File session = new File(
                    new File(getFilesDir(), "rustning-pdf-reader"), "session.txt");
            if (session.isFile() && last.getTimestamp() > session.lastModified()) {
                session.delete();
            }
        } catch (RuntimeException ignored) {
            // Best effort: a failed check only risks restoring a session.
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        clearSessionAfterUserExit();
        super.onCreate(savedInstanceState);
        // Android 15+ forces edge-to-edge, so the window draws under the status bar. Padding the
        // view hierarchy did not move the native surface on some devices, so the Rust UI instead
        // keeps its toolbar below the top inset reported here. This listener only reads the value;
        // it never changes the padding of any view.
        View decor = getWindow().getDecorView();
        decor.setOnApplyWindowInsetsListener((view, insets) -> {
            reportTopInset(topInsetPx(view, insets));
            return insets;
        });
        registerBackCallback();
        reportDisplayDpi();
        // NativeActivity has no view that accepts text, so the soft keyboard cannot connect to it
        // as a text editor (it would show a restricted English-only keyboard). This 1x1 view is
        // the one served view for every egui text field, so the user's configured keyboard (for
        // example Japanese) appears and committed text reaches Rust.
        textInput = new TextInputView(this);
        textInput.setVisibility(View.GONE);
        addContentView(textInput, new ViewGroup.LayoutParams(1, 1));
    }

    /**
     * Called from Rust when a link in the PDF is tapped. Opens the URI (http, https or mailto, already checked
     * on the Rust side) with the app that handles it. Nothing happens when no app can open it.
     */
    public void openUrl(String url) {
        runOnUiThread(() -> {
            Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            intent.addCategory(Intent.CATEGORY_BROWSABLE);
            try {
                startActivity(intent);
            } catch (ActivityNotFoundException e) {
                // No browser or mail app is installed for this URI.
            }
        });
    }

    /**
     * Called from Rust when the user copies selected PDF text. Puts it on the system clipboard as plain text.
     * The clipboard is touched on the UI thread.
     */
    public void copyToClipboard(String text) {
        runOnUiThread(() -> {
            ClipboardManager clipboard = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            if (clipboard == null) {
                return;
            }
            clipboard.setPrimaryClip(ClipData.newPlainText("PDF text", text));
        });
    }

    /**
     * Called from Rust when the print button is tapped. Hands the PDF file
     * itself to the system print dialog through PrintManager; the adapter
     * copies the file bytes to the print spooler.
     */
    public void printPdf(String path) {
        runOnUiThread(() -> {
            PrintManager manager = (PrintManager) getSystemService(Context.PRINT_SERVICE);
            if (manager == null) {
                return;
            }
            File file = new File(path);
            String jobName = file.getName();
            manager.print(jobName, new PrintDocumentAdapter() {
                @Override
                public void onLayout(
                        PrintAttributes oldAttributes,
                        PrintAttributes newAttributes,
                        CancellationSignal cancellationSignal,
                        LayoutResultCallback callback,
                        Bundle extras) {
                    PrintDocumentInfo info = new PrintDocumentInfo.Builder(jobName)
                            .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
                            .setPageCount(PrintDocumentInfo.PAGE_COUNT_UNKNOWN)
                            .build();
                    callback.onLayoutFinished(info, !newAttributes.equals(oldAttributes));
                }

                @Override
                public void onWrite(
                        PageRange[] pages,
                        ParcelFileDescriptor destination,
                        CancellationSignal cancellationSignal,
                        WriteResultCallback callback) {
                    try (InputStream in = new FileInputStream(file);
                            OutputStream out = new FileOutputStream(destination.getFileDescriptor())) {
                        byte[] buffer = new byte[8192];
                        int read;
                        while ((read = in.read(buffer)) > 0) {
                            if (cancellationSignal.isCanceled()) {
                                callback.onWriteCancelled();
                                return;
                            }
                            out.write(buffer, 0, read);
                        }
                        callback.onWriteFinished(new PageRange[] {PageRange.ALL_PAGES});
                    } catch (Exception e) {
                        callback.onWriteFailed(e.getMessage());
                    }
                }
            }, null);
        });
    }

    /**
     * Called from Rust when the share button is tapped. Opens the system
     * share sheet with the PDF served through PdfShareProvider.
     */
    public void sharePdf(String path) {
        runOnUiThread(() -> {
            Uri uri = new Uri.Builder()
                    .scheme("content")
                    .authority("io.github.tat80.rustningpdfreader.share")
                    .path(path)
                    .build();
            Intent intent = new Intent(Intent.ACTION_SEND);
            intent.setType("application/pdf");
            intent.putExtra(Intent.EXTRA_STREAM, uri);
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            try {
                startActivity(Intent.createChooser(intent, null));
            } catch (ActivityNotFoundException e) {
                // No app can receive the PDF.
            }
        });
    }

    /**
     * Called from Rust when a text field gains or loses focus. Shows the soft keyboard for
     * {@link #textInput} or hides it and releases the view completely (connection closed,
     * focus cleared, GONE) so no stale served view remains. Rust only calls this on changes.
     */
    public void setSoftInputVisible(boolean visible) {
        runOnUiThread(() -> {
            if (textInput == null) {
                return;
            }
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm == null) {
                return;
            }
            if (visible) {
                textInput.setVisibility(View.VISIBLE);
                textInput.setWantsInput(true);
                textInput.requestFocus();
                // Fresh connection for this show, in case a previous close left stale state behind.
                imm.restartInput(textInput);
                imm.showSoftInput(textInput, 0);
            } else {
                textInput.setWantsInput(false);
                imm.restartInput(textInput);
                imm.hideSoftInputFromWindow(textInput.getWindowToken(), 0);
                textInput.clearFocus();
                textInput.setVisibility(View.GONE);
            }
        });
    }

    /**
     * Accepts the soft keyboard's input connection. Composing text goes to Rust for preview,
     * committed text as the final input, delete and enter as their own events.
     */
    private static final class TextInputView extends View {
        private static final int KEYCODE_DEL = KeyEvent.KEYCODE_DEL;
        private static final int KEYCODE_ENTER = KeyEvent.KEYCODE_ENTER;

        private boolean wantsInput;

        TextInputView(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        void setWantsInput(boolean wants) {
            wantsInput = wants;
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return wantsInput;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            if (!wantsInput) {
                return null;
            }
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT;
            outAttrs.imeOptions = EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
            return new BaseInputConnection(this, true) {
                @Override
                public boolean commitText(CharSequence text, int newCursorPosition) {
                    nativeOnImeText(text == null ? "" : text.toString());
                    return true;
                }

                @Override
                public boolean setComposingText(CharSequence text, int newCursorPosition) {
                    nativeOnImeComposing(text == null ? "" : text.toString());
                    return true;
                }

                @Override
                public boolean finishComposingText() {
                    nativeOnImeComposing("");
                    return true;
                }

                @Override
                public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                    nativeOnImeDelete(beforeLength, afterLength);
                    return true;
                }

                @Override
                public boolean performEditorAction(int editorAction) {
                    nativeOnImeKey(KEYCODE_ENTER);
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent event) {
                    if (event.getAction() == KeyEvent.ACTION_DOWN
                            && (event.getKeyCode() == KEYCODE_DEL || event.getKeyCode() == KEYCODE_ENTER)) {
                        nativeOnImeKey(event.getKeyCode());
                        return true;
                    }
                    return super.sendKeyEvent(event);
                }
            };
        }
    }

    /**
     * On Android 13+ the back gesture is dispatched to registered callbacks instead of onBackPressed,
     * so the callback forwards it to Rust too. Rust dedupes presses that reach both paths.
     */
    private void registerBackCallback() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return;
        }
        try {
            OnBackInvokedCallback callback = () -> reportBackPressed();
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
        } catch (Throwable t) {
            // Without the callback the legacy onBackPressed path remains.
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        reportCurrentTopInset();
        reportDisplayDpi();
    }

    /**
     * Reports the display density as dp per physical inch: the panel's
     * physical DPI (xdpi, as the maker reports it) divided by the density
     * scale, so 100% zoom can mean the page's physical size. Rust ignores
     * implausible values and falls back to the 96 convention.
     */
    private void reportDisplayDpi() {
        try {
            android.util.DisplayMetrics metrics = getResources().getDisplayMetrics();
            if (metrics.xdpi > 0 && metrics.density > 0) {
                nativeOnDisplayDpi(metrics.xdpi / metrics.density);
            }
        } catch (Throwable t) {
            // Losing the density only costs true-size accuracy.
        }
    }

    /**
     * Ends the process with the activity, with no timer involved: this callback
     * is the event that the activity is gone. The process must not outlive its
     * activity - NativeActivity spawns a fresh {@code android_main} for every
     * activity instance, but the Rust event loop can only be built once per
     * process, so a launch that lands in the cached process (for example a VIEW
     * intent right after the user exited) comes up blank. Earlier versions
     * ended the process from a sleeping thread after {@code finish()}, and a
     * relaunch inside that window was consumed by the second-entry guard on
     * the Rust side, making the user open the document twice. The exit runs
     * before {@code super.onDestroy()} on purpose: the native teardown hands
     * the destroy to the Rust main loop, which is exactly the part that may
     * not answer (the event loop does not end on Destroy), and nothing in
     * that teardown has state left to save once the process is ending anyway.
     * This is a normal death, not a crash: the activity was finished first
     * (or destroyed by the system), unlike killing the process instead of
     * finishing, which Android reports as a crash. Backgrounding alone
     * (Home button, the document picker opening) never destroys the
     * activity, so it never ends the process.
     */
    @Override
    protected void onDestroy() {
        System.exit(0);
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        reportCurrentTopInset();
    }

    /** Reads the top inset from the decor view's current insets, if it has any yet. */
    private void reportCurrentTopInset() {
        View decor = getWindow().getDecorView();
        WindowInsets insets = decor.getRootWindowInsets();
        reportTopInset(topInsetPx(decor, insets));
    }

    /**
     * Top inset in physical pixels: the status bar, or a display cutout that sits above the
     * content. Falls back to the status_bar_height dimen when no insets are available.
     */
    private int topInsetPx(View view, WindowInsets insets) {
        if (insets != null) {
            if (Build.VERSION.SDK_INT >= 30) {
                return insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()).top;
            }
            return insets.getSystemWindowInsetTop();
        }
        int id = getResources().getIdentifier("status_bar_height", "dimen", "android");
        return id == 0 ? 0 : getResources().getDimensionPixelSize(id);
    }

    /** Sends the top inset to Rust, but only when it has changed (rotation, bars shown or hidden). */
    private void reportTopInset(int topPx) {
        if (topPx == lastTopInsetPx) {
            return;
        }
        lastTopInsetPx = topPx;
        try {
            nativeOnStatusBarInset(topPx);
        } catch (Throwable t) {
            // Losing the inset only costs the status-bar margin.
        }
    }

    /**
     * Legacy back path (pre-Android 13, or when no callback handles the press): forwards
     * the press to Rust. Not calling super keeps the default handling (finishing the
     * activity) from running; Rust decides between the exit hint and exiting.
     */
    @Override
    public void onBackPressed() {
        reportBackPressed();
    }

    /** Tells Rust about a back press, swallowing link failures. */
    private static void reportBackPressed() {
        try {
            nativeOnBackPressed();
        } catch (Throwable t) {
            // Without the callback back does nothing in the app; the press is simply lost.
        }
    }

    /** Reports a picked/copied document to Rust, swallowing link failures. */
    private static void reportPdfPicked(String path) {
        try {
            nativeOnPdfPicked(path);
        } catch (Throwable t) {
            // Without the callback the document simply does not open.
        }
    }

    /** Reports a VIEW intent's document to Rust, swallowing link failures. */
    private static void reportIntentPdf(String path) {
        try {
            nativeOnIntentPdf(path);
        } catch (Throwable t) {
            // Without the callback the document simply does not open.
        }
    }

    /** Reports the end of a picker batch to Rust, swallowing link failures. */
    private static void reportPickerBatchEnd() {
        try {
            nativeOnPickerBatchEnd();
        } catch (Throwable t) {
            // Without the callback the batch never reaches the app.
        }
    }

    /** Called from Rust, on an arbitrary thread. */
    public void openPdfPicker() {
        runOnUiThread(() -> {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.setType("application/pdf");
            intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            try {
                startActivityForResult(intent, REQUEST_OPEN_PDF);
            } catch (Exception e) {
                reportPickerBatchEnd();
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQUEST_OPEN_PDF) {
            return;
        }
        // The picked URIs in selection order: a multi-selection arrives as clip data,
        // a single pick as the intent's data. Empty when the user cancelled.
        List<Uri> uris = new ArrayList<>();
        if (resultCode == RESULT_OK && data != null) {
            ClipData clip = data.getClipData();
            if (clip != null) {
                for (int i = 0; i < clip.getItemCount(); i++) {
                    Uri uri = clip.getItemAt(i).getUri();
                    if (uri != null) {
                        uris.add(uri);
                    }
                }
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        // Copy off the UI thread, one by one so the reported order stays the
        // selection order; a PDF can be large enough to stall the UI thread.
        new Thread(() -> {
            for (Uri uri : uris) {
                reportPdfPicked(copyToInternalStorage(uri));
            }
            reportPickerBatchEnd();
        }).start();
    }

    /**
     * Called when a VIEW intent arrives while the activity is running (launchMode
     * singleTop). The document replaces the current one on the Rust side. It is
     * reported through its own callback, never as part of a picker batch, so it
     * cannot inherit the append mode of a picker that happens to be open. (The
     * picker itself is left alone: finishActivity for it closed this activity
     * instead on a tested device.)
     */
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (!Intent.ACTION_VIEW.equals(intent.getAction()) || intent.getData() == null) {
            return;
        }
        Uri uri = intent.getData();
        new Thread(() -> reportIntentPdf(copyToInternalStorage(uri))).start();
    }

    /** Makes every copy's name unique, so several documents can be open at once. */
    private static final AtomicLong COPY_COUNTER = new AtomicLong();

    /**
     * Copies the document into a temporary file first and then renames it, so the
     * path never points at a half-written file. Every copy gets its own name:
     * with append-load, several picked documents are open at the same time and
     * must not overwrite each other.
     */
    /** The document's original file name, for sharing and print jobs. */
    public String displayName(Uri uri) {
        try (Cursor cursor = getContentResolver().query(
                uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                String name = cursor.getString(0);
                if (name != null && !name.isEmpty()) {
                    // Keep only the final component, and make it a
                    // safe file name.
                    name = new File(name).getName().replaceAll("[\\/:*?\"<>|]", "_");
                    if (!name.toLowerCase().endsWith(".pdf")) {
                        name += ".pdf";
                    }
                    return name;
                }
            }
        } catch (Exception e) {
            // Fall through to the generated name.
        }
        return "document.pdf";
    }

    private String copyToInternalStorage(Uri uri) {
        // The copy keeps the original file name (sharing and
        // print jobs show it); uniqueness comes from the
        // per-copy directory.
        String dirName = "picked-" + System.currentTimeMillis() + "-"
                + COPY_COUNTER.incrementAndGet();
        File dir = new File(getFilesDir(), dirName);
        if (!dir.mkdirs() && !dir.isDirectory()) {
            return null;
        }
        File temp = new File(dir, "copy.part");
        File dest = new File(dir, displayName(uri));
        try (InputStream in = getContentResolver().openInputStream(uri);
             OutputStream out = new FileOutputStream(temp)) {
            if (in == null) {
                return null;
            }
            byte[] buffer = new byte[64 * 1024];
            int read;
            while ((read = in.read(buffer)) != -1) {
                out.write(buffer, 0, read);
            }
            out.flush();
        } catch (Exception e) {
            return null;
        }
        return temp.renameTo(dest) ? dest.getAbsolutePath() : null;
    }
}
