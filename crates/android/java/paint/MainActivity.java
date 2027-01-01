package paint;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.OpenableColumns;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.WindowManager;
import java.io.ByteArrayOutputStream;
import java.io.FileNotFoundException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.concurrent.SynchronousQueue;

/**
 * What can only be done in Java: choosing and reading documents, the clipboard, and
 * everything about the mouse that winit does not pass on.
 */
public class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("paint_android");
    }

    private static native void pointer(int action, float x, float y, int buttons, int meta);

    private static native void wheel(float x, float y, int meta);

    private static native void key(
            boolean down, int code, int plain, int typed, int meta, boolean repeat);

    private static native void insets(int left, int top, int right, int bottom);

    private static native void opened(String uri);

    private final SynchronousQueue<String> chosen = new SynchronousQueue<>();
    private ClipboardManager clipboard;
    private int accent = 0;

    @Override
    protected void onCreate(Bundle state) {
        clipboard = getSystemService(ClipboardManager.class);
        super.onCreate(state);
        // Without this, all input would go to winit.
        getWindow().takeInputQueue(null);
        // There is a real keyboard. The one on the screen would hide half of the window.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM);
        View root = getWindow().getDecorView();
        root.setOnApplyWindowInsetsListener((view, i) -> {
            insets(i.getSystemWindowInsetLeft(), i.getSystemWindowInsetTop(),
                    i.getSystemWindowInsetRight(), i.getSystemWindowInsetBottom());
            return view.onApplyWindowInsets(i);
        });
        receive(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        receive(intent);
    }

    private void receive(Intent intent) {
        Uri uri = intent.getData();
        if (Intent.ACTION_SEND.equals(intent.getAction())) {
            uri = intent.getParcelableExtra(Intent.EXTRA_STREAM);
        }
        if (uri != null) {
            opened(uri.toString());
        }
    }

    @Override
    protected void onDestroy() {
        // A second start within the same process would not work.
        Runtime.getRuntime().halt(0);
    }

    // Input

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        for (int i = 0; i < e.getHistorySize(); i++) {
            pointer(e.getActionMasked(), e.getHistoricalX(i), e.getHistoricalY(i),
                    e.getButtonState(), e.getMetaState());
        }
        pointer(e.getActionMasked(), e.getX(), e.getY(), e.getButtonState(), e.getMetaState());
        return true;
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        if (!e.isFromSource(InputDevice.SOURCE_CLASS_POINTER)) {
            return super.dispatchGenericMotionEvent(e);
        }
        if (e.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            wheel(e.getAxisValue(MotionEvent.AXIS_HSCROLL),
                    e.getAxisValue(MotionEvent.AXIS_VSCROLL), e.getMetaState());
        } else {
            pointer(e.getActionMasked(), e.getX(), e.getY(), e.getButtonState(),
                    e.getMetaState());
        }
        return true;
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        int code = e.getKeyCode();
        if (code == KeyEvent.KEYCODE_BACK && e.isFromSource(InputDevice.SOURCE_MOUSE)) {
            // Some systems also send this for the right button.
            return true;
        }
        if (e.isSystem() && code != KeyEvent.KEYCODE_BACK && code != KeyEvent.KEYCODE_MENU) {
            return super.dispatchKeyEvent(e);
        }
        boolean down = e.getAction() == KeyEvent.ACTION_DOWN;
        int typed = e.getUnicodeChar();
        if (down && !KeyEvent.isModifierKey(code)) {
            if ((typed & KeyCharacterMap.COMBINING_ACCENT) != 0) {
                accent = typed & KeyCharacterMap.COMBINING_ACCENT_MASK;
                typed = 0;
            } else if (accent != 0 && typed != 0) {
                int both = KeyCharacterMap.getDeadChar(accent, typed);
                typed = both != 0 ? both : typed;
                accent = 0;
            }
        }
        if (e.getAction() == KeyEvent.ACTION_MULTIPLE) {
            String text = e.getCharacters();
            if (text != null) {
                text.codePoints().forEach(c -> key(true, 0, 0, c, 0, false));
            }
            return true;
        }
        key(down, code, e.getUnicodeChar(0), typed, e.getMetaState(), e.getRepeatCount() > 0);
        return true;
    }

    // Everything that Rust asks for, on any of its threads

    private static byte[] bytes(String text) {
        return text.getBytes(StandardCharsets.UTF_8);
    }

    /** The first byte of the result tells whether the rest is an error message. */
    public byte[] call(String what, String text, byte[] data) {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        try {
            byte[] result = run(what, text, data);
            out.write(0);
            out.write(result, 0, result.length);
        } catch (Exception e) {
            String message = e.getMessage() != null ? e.getMessage() : e.toString();
            out.reset();
            out.write(1);
            out.write(bytes(message), 0, bytes(message).length);
        }
        return out.toByteArray();
    }

    private byte[] run(String what, String text, byte[] data) throws Exception {
        ContentResolver files = getContentResolver();
        switch (what) {
            case "open": {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType(text);
                intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                return bytes(choose(intent));
            }
            case "create": {
                String[] parts = text.split("\n", 2);
                Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType(parts[0]);
                intent.putExtra(Intent.EXTRA_TITLE, parts[1]);
                return bytes(choose(intent));
            }
            case "folder": {
                String uri = choose(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE));
                if (!uri.isEmpty()) {
                    // Still allowed after the next start.
                    files.takePersistableUriPermission(
                            Uri.parse(uri), Intent.FLAG_GRANT_READ_URI_PERMISSION);
                }
                return bytes(uri);
            }
            case "list":
                return bytes(list(Uri.parse(text)));
            case "name":
                return bytes(name(Uri.parse(text)));
            case "read":
                try (InputStream in = files.openInputStream(Uri.parse(text))) {
                    return readAll(in);
                }
            case "write":
                try (OutputStream out = files.openOutputStream(Uri.parse(text), "wt")) {
                    if (out == null) {
                        throw new FileNotFoundException("The file is gone.");
                    }
                    out.write(data);
                }
                return new byte[0];
            case "delete":
                DocumentsContract.deleteDocument(files, Uri.parse(text));
                return new byte[0];
            case "copy":
                clipboard.setPrimaryClip(ClipData.newPlainText("", text));
                return new byte[0];
            case "forget":
                clipboard.clearPrimaryClip();
                return new byte[0];
            case "copied text": {
                ClipData clip = clipboard.getPrimaryClip();
                CharSequence copied = clip == null || clip.getItemCount() == 0
                        ? null : clip.getItemAt(0).getText();
                return bytes(copied == null ? "" : copied.toString());
            }
            case "copied image": {
                ClipData clip = clipboard.getPrimaryClip();
                Uri uri = clip == null || clip.getItemCount() == 0
                        ? null : clip.getItemAt(0).getUri();
                String type = uri == null ? null : files.getType(uri);
                if (type == null || !type.startsWith("image/")) {
                    return new byte[0];
                }
                try (InputStream in = files.openInputStream(uri)) {
                    return readAll(in);
                }
            }
            case "cursor": {
                PointerIcon icon = PointerIcon.getSystemIcon(this, Integer.parseInt(text));
                runOnUiThread(() -> setIcon(getWindow().getDecorView(), icon));
                return new byte[0];
            }
            case "quit":
                finishAndRemoveTask();
                // Going through the usual steps would wait for Rust, which has ended.
                Runtime.getRuntime().halt(0);
                return new byte[0];
            default:
                throw new IllegalArgumentException(what);
        }
    }

    private static void setIcon(View view, PointerIcon icon) {
        view.setPointerIcon(icon);
        if (view instanceof android.view.ViewGroup) {
            android.view.ViewGroup group = (android.view.ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                setIcon(group.getChildAt(i), icon);
            }
        }
    }

    /** Waits for the user. The result has one address per line, or none. */
    private String choose(Intent intent) throws InterruptedException {
        synchronized (chosen) {
            runOnUiThread(() -> {
                try {
                    startActivityForResult(intent, 1);
                } catch (RuntimeException e) {
                    answer("");
                }
            });
            return chosen.take();
        }
    }

    private void answer(String uris) {
        new Thread(() -> {
            try {
                chosen.put(uris);
            } catch (InterruptedException ignored) {
            }
        }).start();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        ArrayList<String> uris = new ArrayList<>();
        if (result == RESULT_OK && data != null) {
            ClipData several = data.getClipData();
            if (several != null) {
                for (int i = 0; i < several.getItemCount(); i++) {
                    uris.add(several.getItemAt(i).getUri().toString());
                }
            } else if (data.getData() != null) {
                uris.add(data.getData().toString());
            }
        }
        answer(String.join("\n", uris));
    }

    private static byte[] readAll(InputStream in) throws Exception {
        if (in == null) {
            throw new FileNotFoundException("The file is gone.");
        }
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] part = new byte[1 << 16];
        for (int n; (n = in.read(part)) > 0; ) {
            out.write(part, 0, n);
        }
        return out.toByteArray();
    }

    private String name(Uri uri) {
        if (DocumentsContract.isTreeUri(uri) && !DocumentsContract.isDocumentUri(this, uri)) {
            uri = DocumentsContract.buildDocumentUriUsingTree(
                    uri, DocumentsContract.getTreeDocumentId(uri));
        }
        String[] columns = {OpenableColumns.DISPLAY_NAME};
        try (Cursor c = getContentResolver().query(uri, columns, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) {
                return c.getString(0);
            }
        } catch (RuntimeException ignored) {
            // Then the address has to do.
        }
        String last = uri.getLastPathSegment();
        return last == null ? uri.toString() : last;
    }

    private String list(Uri tree) {
        ArrayList<String> uris = new ArrayList<>();
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(
                tree, DocumentsContract.getTreeDocumentId(tree));
        String[] columns = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME};
        try (Cursor c = getContentResolver().query(children, columns, null, null, null)) {
            while (c != null && c.moveToNext()) {
                Uri uri = DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0));
                uris.add(uri + "\t" + c.getString(1));
            }
        }
        return String.join("\n", uris);
    }
}
