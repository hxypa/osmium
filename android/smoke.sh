#!/usr/bin/env bash
# Emulator check (CI only): install, start, share a link, take screenshots and the log.
set -x
PKG=io.github.hxypa.osmium
mkdir -p shots
adb install -r dist/Osmium-android.apk
adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS || true
adb logcat -c
adb shell am start -n $PKG/.OsmiumActivity
sleep 25
adb exec-out screencap -p > shots/1-start.png
adb shell input keyevent KEYCODE_BACK
sleep 3
adb exec-out screencap -p > shots/2-after-back.png
adb shell am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT "check this https://cachefly.cachefly.net/10mb.test" -n $PKG/.OsmiumActivity
sleep 8
adb exec-out screencap -p > shots/3-shared.png
{ adb shell wm size; adb shell wm density; adb shell dumpsys activity services $PKG | head -30; } > shots/info.txt
adb logcat -d > shots/logcat.txt
adb logcat -d -s osmium:* AndroidRuntime:E DEBUG:* > shots/logcat-osmium.txt
true
