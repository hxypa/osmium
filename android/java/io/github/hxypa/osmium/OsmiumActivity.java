package io.github.hxypa.osmium;

import android.app.NativeActivity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.Toast;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Osmium on Android: the Rust app draws the screen (NativeActivity); this class handles
 * the phone things Rust asks for through JNI (clipboard, notifications, sharing, updates).
 */
public class OsmiumActivity extends NativeActivity {
    static final String CH_EVENTS = "events";
    static final String CH_ACTIVE = "active";
    private static final String INSTALLED = "io.github.hxypa.osmium.INSTALLED";

    private static final StringBuilder shared = new StringBuilder();
    private static volatile boolean back = false;
    /** Space taken by the status bar (top) and navigation bar or keyboard (bottom), in pixels. */
    private static volatile int insetTop = 0, insetBottom = 0;
    private ClipboardManager clipboard;
    private int noteId = 100;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        // Made here, on the main thread: some Android versions refuse to create it elsewhere.
        clipboard = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        // The app draws behind the system bars; tell it how much room they take so nothing hides under them.
        getWindow().getDecorView().setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
            public WindowInsets onApplyWindowInsets(View v, WindowInsets in) {
                insetTop = in.getSystemWindowInsetTop();
                insetBottom = in.getSystemWindowInsetBottom();
                return v.onApplyWindowInsets(in);
            }
        });
        channels();
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission("android.permission.POST_NOTIFICATIONS") != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{"android.permission.POST_NOTIFICATIONS"}, 1);
        }
        if (Build.VERSION.SDK_INT <= 29 && checkSelfPermission("android.permission.WRITE_EXTERNAL_STORAGE") != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{"android.permission.WRITE_EXTERNAL_STORAGE"}, 2);
        }
        handle(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handle(intent);
    }

    private void channels() {
        if (Build.VERSION.SDK_INT < 26) return;
        NotificationManager nm = getSystemService(NotificationManager.class);
        NotificationChannel done = new NotificationChannel(CH_EVENTS, "Finished and failed downloads", NotificationManager.IMPORTANCE_DEFAULT);
        NotificationChannel active = new NotificationChannel(CH_ACTIVE, "Downloads in progress", NotificationManager.IMPORTANCE_LOW);
        active.setShowBadge(false);
        nm.createNotificationChannel(done);
        nm.createNotificationChannel(active);
    }

    // ------------------------------------------------------------ things shared to Osmium

    private void handle(Intent i) {
        if (i == null || i.getAction() == null) return;
        String a = i.getAction();
        if (INSTALLED.equals(a)) { installResult(i); return; }
        if (Intent.ACTION_SEND.equals(a)) {
            String text = i.getStringExtra(Intent.EXTRA_TEXT);
            if (text != null) push(text);
            Uri stream = i.getParcelableExtra(Intent.EXTRA_STREAM);
            if (stream != null) pushUri(stream);
        } else if (Intent.ACTION_VIEW.equals(a) && i.getData() != null) {
            pushUri(i.getData());
        }
    }

    private void pushUri(Uri u) {
        String s = u.getScheme() == null ? "" : u.getScheme();
        if (s.equals("content") || s.equals("file")) {
            // A .torrent file from another app: copy it somewhere Osmium can read.
            File f = copyIn(u);
            if (f != null) push(f.getAbsolutePath());
        } else {
            push(u.toString());
        }
    }

    private File copyIn(Uri u) {
        String name = "shared.torrent";
        try (Cursor c = getContentResolver().query(u, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) name = c.getString(0).replaceAll("[/\\\\]", "_");
        } catch (Exception ignored) { }
        if (!name.toLowerCase().endsWith(".torrent")) name = name + ".torrent";
        File out = new File(getCacheDir(), name);
        try (InputStream in = getContentResolver().openInputStream(u); OutputStream o = new FileOutputStream(out)) {
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) > 0) o.write(buf, 0, n);
            return out;
        } catch (Exception e) {
            toast("couldn't read the shared file");
            return null;
        }
    }

    private static void push(String s) {
        synchronized (shared) {
            if (shared.length() > 0) shared.append('\n');
            shared.append(s);
        }
    }

    // ------------------------------------------------------------ keys

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        if (e.getKeyCode() == KeyEvent.KEYCODE_BACK) {
            // Osmium decides: close what's open, or go to the background.
            if (e.getAction() == KeyEvent.ACTION_UP) back = true;
            return true;
        }
        // Some keyboards send a whole word at once; split it into single keys the app understands.
        if (e.getAction() == KeyEvent.ACTION_MULTIPLE && e.getKeyCode() == KeyEvent.KEYCODE_UNKNOWN && e.getCharacters() != null) {
            KeyEvent[] keys = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD).getEvents(e.getCharacters().toCharArray());
            if (keys != null) {
                for (KeyEvent k : keys) super.dispatchKeyEvent(k);
                return true;
            }
        }
        return super.dispatchKeyEvent(e);
    }

    // ------------------------------------------------------------ called from Rust

    public String osmiumTakeShared() {
        synchronized (shared) {
            String s = shared.toString();
            shared.setLength(0);
            return s;
        }
    }

    public String osmiumInsets() {
        return insetTop + "," + insetBottom;
    }

    public boolean osmiumTakeBack() {
        boolean b = back;
        back = false;
        return b;
    }

    public String osmiumClipboard() {
        try {
            ClipData c = clipboard == null ? null : clipboard.getPrimaryClip();
            if (c == null || c.getItemCount() == 0) return "";
            CharSequence t = c.getItemAt(0).coerceToText(this);
            return t == null ? "" : t.toString();
        } catch (Exception e) {
            return "";
        }
    }

    public void osmiumSetClipboard(String s) {
        try { if (clipboard != null) clipboard.setPrimaryClip(ClipData.newPlainText("Osmium", s)); } catch (Exception ignored) { }
    }

    public void osmiumKeyboard(final boolean show) {
        runOnUiThread(new Runnable() {
            public void run() {
                InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
                View v = getWindow().getDecorView();
                if (show) {
                    v.setFocusable(true);
                    v.setFocusableInTouchMode(true);
                    v.requestFocus();
                    if (!imm.showSoftInput(v, InputMethodManager.SHOW_FORCED)) {
                        imm.toggleSoftInput(InputMethodManager.SHOW_FORCED, InputMethodManager.HIDE_IMPLICIT_ONLY);
                    }
                } else {
                    imm.hideSoftInputFromWindow(v.getWindowToken(), 0);
                }
            }
        });
    }

    public void osmiumOpenUrl(String url) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        } catch (Exception e) {
            toast("no app can open that link");
        }
    }

    public void osmiumOpenFile(String path) {
        File f = new File(path);
        if (f.isDirectory()) { toast("open it from the Files app: " + path); return; }
        Intent i = new Intent(Intent.ACTION_VIEW)
                .setDataAndType(Files.uriFor(f), Files.mime(f.getName()))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(Intent.createChooser(i, f.getName()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        } catch (ActivityNotFoundException e) {
            toast("no app can open " + f.getName());
        }
    }

    public void osmiumShareFile(String path) {
        File f = new File(path);
        Intent i = new Intent(Intent.ACTION_SEND)
                .setType(Files.mime(f.getName()))
                .putExtra(Intent.EXTRA_STREAM, Files.uriFor(f))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        try {
            startActivity(Intent.createChooser(i, f.getName()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        } catch (Exception e) {
            toast("couldn't share " + f.getName());
        }
    }

    public void osmiumNotify(String title, String body) {
        NotificationManager nm = getSystemService(NotificationManager.class);
        Notification n = new Notification.Builder(this, CH_EVENTS)
                .setSmallIcon(R.drawable.ic_note)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(new Notification.BigTextStyle().bigText(body))
                .setContentIntent(openApp(this))
                .setAutoCancel(true)
                .build();
        nm.notify(noteId++, n);
    }

    static PendingIntent openApp(android.content.Context c) {
        Intent i = new Intent(c, OsmiumActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(c, 0, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /** Downloads are running: keep Osmium alive with a notification (it stops by itself when they finish). */
    public void osmiumSetBusy(boolean busy, String text) {
        Intent i = new Intent(this, DownloadService.class).putExtra("text", text);
        try {
            if (busy) startForegroundService(i); else stopService(i);
        } catch (Exception ignored) {
            // Android refuses while Osmium is in the background; the next look from the screen retries.
        }
    }

    public void osmiumToBack() {
        runOnUiThread(new Runnable() { public void run() { moveTaskToBack(true); } });
    }

    public void osmiumQuit() {
        stopService(new Intent(this, DownloadService.class));
        runOnUiThread(new Runnable() {
            public void run() {
                finishAndRemoveTask();
                System.exit(0);
            }
        });
    }

    public String osmiumFilesDir() {
        return getFilesDir().getAbsolutePath();
    }

    public String osmiumDownloadsDir() {
        return new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Osmium").getAbsolutePath();
    }

    // ------------------------------------------------------------ updates

    public void osmiumInstallApk(final String path) {
        runOnUiThread(new Runnable() { public void run() { install(path); } });
    }

    private void install(String path) {
        if (!getPackageManager().canRequestPackageInstalls()) {
            toast("allow Osmium to install updates, then tap install again");
            try {
                startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + getPackageName())));
            } catch (Exception ignored) { }
            return;
        }
        try {
            PackageInstaller pi = getPackageManager().getPackageInstaller();
            PackageInstaller.SessionParams sp = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            int id = pi.createSession(sp);
            PackageInstaller.Session s = pi.openSession(id);
            File f = new File(path);
            try (OutputStream out = s.openWrite("osmium.apk", 0, f.length()); InputStream in = new FileInputStream(f)) {
                byte[] buf = new byte[65536];
                int n;
                while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                s.fsync(out);
            }
            Intent cb = new Intent(this, OsmiumActivity.class).setAction(INSTALLED);
            int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
            PendingIntent p = PendingIntent.getActivity(this, 7, cb, flags);
            s.commit(p.getIntentSender());
            s.close();
        } catch (Exception e) {
            toast("update failed: " + e.getMessage());
        }
    }

    private void installResult(Intent i) {
        int status = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = i.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                try { startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); } catch (Exception ignored) { }
            }
        } else if (status != PackageInstaller.STATUS_SUCCESS) {
            String m = i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
            toast("update not installed" + (m == null ? "" : ": " + m));
        }
    }

    private void toast(final String s) {
        runOnUiThread(new Runnable() { public void run() { Toast.makeText(OsmiumActivity.this, s, Toast.LENGTH_LONG).show(); } });
    }
}
