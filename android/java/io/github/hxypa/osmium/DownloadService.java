package io.github.hxypa.osmium;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;

/**
 * Keeps Osmium running while downloads are in progress (Android stops background apps otherwise).
 * It asks the Rust engine for the current state every couple of seconds and stops by itself
 * when nothing is left to download.
 */
public class DownloadService extends Service {
    static {
        // Already loaded by the activity; this makes the functions below findable from Java too.
        System.loadLibrary("osmium");
    }

    /** "2 downloading · 4.1 MB/s · 37%", or empty when idle. */
    static native String osmiumStatus();
    static native void osmiumPauseAll();

    private static final int ID = 1;
    private static final String PAUSE = "io.github.hxypa.osmium.PAUSE";
    private final Handler loop = new Handler(Looper.getMainLooper());
    private PowerManager.WakeLock wake;
    private WifiManager.WifiLock wifi;
    private String shown = "";

    @Override
    public void onCreate() {
        super.onCreate();
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        wake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "osmium:downloads");
        wake.acquire(6 * 60 * 60 * 1000L);
        WifiManager wm = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
        if (wm != null) {
            wifi = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "osmium:downloads");
            wifi.acquire();
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && PAUSE.equals(intent.getAction())) {
            osmiumPauseAll();
            stopSelf();
            return START_NOT_STICKY;
        }
        String text = intent == null ? null : intent.getStringExtra("text");
        show(text == null || text.isEmpty() ? "downloading" : text, true);
        loop.removeCallbacksAndMessages(null);
        loop.postDelayed(tick, 2000);
        return START_NOT_STICKY;
    }

    private final Runnable tick = new Runnable() {
        public void run() {
            String s = osmiumStatus();
            if (s == null || s.isEmpty()) { stopSelf(); return; }
            if (!s.equals(shown)) show(s, false);
            loop.postDelayed(this, 2000);
        }
    };

    private void show(String text, boolean first) {
        shown = text;
        Intent pause = new Intent(this, DownloadService.class).setAction(PAUSE);
        PendingIntent pp = PendingIntent.getService(this, 1, pause, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification n = new Notification.Builder(this, OsmiumActivity.CH_ACTIVE)
                .setSmallIcon(R.drawable.ic_note)
                .setContentTitle("Osmium")
                .setContentText(text)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setContentIntent(OsmiumActivity.openApp(this))
                .addAction(new Notification.Action.Builder(null, "Pause all", pp).build())
                .build();
        if (first) {
            if (Build.VERSION.SDK_INT >= 29) startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            else startForeground(ID, n);
        } else {
            getSystemService(NotificationManager.class).notify(ID, n);
        }
    }

    @Override
    public void onDestroy() {
        loop.removeCallbacksAndMessages(null);
        if (wake != null && wake.isHeld()) wake.release();
        if (wifi != null && wifi.isHeld()) wifi.release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) { return null; }
}
