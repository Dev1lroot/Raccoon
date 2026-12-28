// SPDX-License-Identifier: AGPL-3.0-or-later
package org.raccoon.browser;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * The browser itself is native (app/src/lib.rs). This class does what only
 * Java code can: receive the answer of the system's file chooser, and links
 * opened from other apps.
 *
 * After a change run scripts/android-dex.sh, which updates classes.dex.
 */
public class RaccoonActivity extends NativeActivity {
    private static final int PICK = 0x5263;

    static {
        System.loadLibrary("raccoon_app");
    }

    /** The chosen files, one path a line; empty: none; null: no chooser. */
    static native void filesChosen(String paths);

    /** A link from another app. */
    static native void linkOpened(String url);

    @Override
    protected void onCreate(Bundle saved) {
        if (saved == null && (getIntent().getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) {
            open(getIntent());
        }
        // Copies of chosen files last until the next start.
        erase(uploads());
        super.onCreate(saved);
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        open(i);
    }

    private static void open(Intent i) {
        String url = i.getDataString();
        if (Intent.ACTION_VIEW.equals(i.getAction()) && url != null) {
            linkOpened(url);
        }
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (isFinishing()) {
            // The native event loop can be made only once per process.
            System.exit(0);
        }
    }

    /** Called from native code. `accept` is as in HTML: ".png, image/*". */
    public void pickFiles(final String accept, final boolean multiple) {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_GET_CONTENT);
            i.addCategory(Intent.CATEGORY_OPENABLE);
            List<String> types = types(accept);
            i.setType(types.size() == 1 ? types.get(0) : "*/*");
            if (types.size() > 1) {
                i.putExtra(Intent.EXTRA_MIME_TYPES, types.toArray(new String[0]));
            }
            i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple);
            try {
                startActivityForResult(i, PICK);
            } catch (RuntimeException e) {
                filesChosen(null);
            }
        });
    }

    private static List<String> types(String accept) {
        List<String> out = new ArrayList<>();
        for (String a : accept.split(",")) {
            a = a.trim().toLowerCase();
            if (a.startsWith(".")) {
                a = MimeTypeMap.getSingleton().getMimeTypeFromExtension(a.substring(a.lastIndexOf('.') + 1));
            }
            if (a == null || !a.contains("/")) {
                // One kind the system does not know: offer everything.
                return new ArrayList<>();
            }
            out.add(a);
        }
        return out;
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != PICK) {
            super.onActivityResult(request, result, data);
            return;
        }
        final List<Uri> uris = new ArrayList<>();
        if (result == Activity.RESULT_OK && data != null) {
            ClipData clip = data.getClipData();
            for (int i = 0; clip != null && i < clip.getItemCount(); i++) {
                uris.add(clip.getItemAt(i).getUri());
            }
            if (uris.isEmpty() && data.getData() != null) {
                uris.add(data.getData());
            }
        }
        // Pages read files by path; what other apps offer has none.
        new Thread(() -> {
            StringBuilder paths = new StringBuilder();
            for (Uri u : uris) {
                File f = copy(u, new File(uploads(), String.valueOf(System.nanoTime())));
                if (f != null) {
                    paths.append(f.getPath()).append('\n');
                }
            }
            filesChosen(paths.toString());
        }).start();
    }

    private File uploads() {
        return new File(getCacheDir(), "uploads");
    }

    private File copy(Uri u, File dir) {
        // Another app must not pass off this app's own files as chosen.
        if (!"content".equals(u.getScheme()) || !dir.mkdirs()) {
            return null;
        }
        File f = new File(dir, name(u));
        try (InputStream in = getContentResolver().openInputStream(u); OutputStream out = new FileOutputStream(f)) {
            byte[] b = new byte[1 << 16];
            for (int n; (n = in.read(b)) > 0; ) {
                out.write(b, 0, n);
            }
            return f;
        } catch (Exception e) {
            return null;
        }
    }

    private String name(Uri u) {
        String s = null;
        try (Cursor c = getContentResolver().query(u, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                s = c.getString(0);
            }
        } catch (RuntimeException e) {
            // Named below.
        }
        s = s == null ? "" : s.replaceAll("[/\\\\\\p{Cntrl}]", "_");
        return s.isEmpty() || s.equals(".") || s.equals("..") ? "file" : s;
    }

    private static void erase(File f) {
        File[] inside = f.listFiles();
        for (int i = 0; inside != null && i < inside.length; i++) {
            erase(inside[i]);
        }
        f.delete();
    }
}
