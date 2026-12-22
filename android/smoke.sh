#!/usr/bin/env bash
# Emulator check (CI only): install, start, share a link, download it, and keep screenshots and the log.
set -x
PKG=io.github.hxypa.osmium
mkdir -p shots
shot() { adb exec-out screencap -p > "shots/$1.png"; }
adb install -r dist/Osmium-android.apk
adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS || true
adb logcat -c
adb shell am start -n $PKG/.OsmiumActivity
sleep 25
shot 1-welcome
adb shell input keyevent KEYCODE_BACK      # skips the welcome
sleep 3
shot 2-main
adb shell "am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT 'check this https://cachefly.cachefly.net/10mb.test' -n $PKG/.OsmiumActivity"
sleep 6
shot 3-shared
adb shell input keyevent KEYCODE_ENTER     # download
sleep 4
shot 4-downloading
sleep 20
shot 5-after
adb shell input keyevent KEYCODE_BACK      # nothing open: Osmium goes to the background
sleep 3
shot 6-background
{ adb shell wm size; adb shell wm density; adb shell ls -la /sdcard/Download/Osmium; adb shell dumpsys activity services $PKG | head -30; adb shell dumpsys notification --noredact | grep -A3 "pkg=$PKG" | head -30; } > shots/info.txt 2>&1
adb root >/dev/null 2>&1; sleep 2
adb shell 'for f in /data/anr/*; do echo "== $f"; cat "$f"; done' > shots/anr.txt 2>&1
adb logcat -d > shots/logcat.txt
adb logcat -d -s osmium:* AndroidRuntime:E DEBUG:* System.err:* > shots/logcat-osmium.txt
true
