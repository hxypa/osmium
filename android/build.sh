#!/usr/bin/env bash
# Builds Osmium-android.apk from the Rust library and the Java shell, using the plain Android SDK tools
# (no Gradle). Needs: ANDROID_HOME (platform 34 + build-tools), ANDROID_NDK_HOME, cargo-ndk, a JDK.
# Signing: set OSMIUM_KEYSTORE (path), OSMIUM_KEYSTORE_PASS; without them a throwaway debug key is used.
set -euo pipefail
cd "$(dirname "$0")/.."

SDK="${ANDROID_HOME:?set ANDROID_HOME}"
PLATFORM="$SDK/platforms/android-34/android.jar"
BT="$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)"
OUT=target/apk
VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
IFS=. read -r MA MI PA <<< "$VERSION"
CODE=$((MA * 10000 + MI * 100 + PA))

rm -rf "$OUT" && mkdir -p "$OUT"/{classes,gen,dex,res,pkg}

echo "== rust ($VERSION)"
# Phones use arm64 (and older ones armv7); set ABIS=x86_64 for an emulator test build.
TARGETS=""
for a in ${ABIS:-arm64-v8a armeabi-v7a}; do TARGETS="$TARGETS -t $a"; done
# winit marks the Back key as handled, so Android never passes it on. Build against a copy that
# leaves Back to Android: the Java side then sees it and tells Osmium (close a window, or go to the background).
cargo fetch -q
WINIT_SRC="$(cargo metadata --format-version 1 | python3 -c 'import json,sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"]=="winit").rsplit("/",1)[0])')"
rm -rf target/patched && mkdir -p target/patched && cp -r "$WINIT_SRC" target/patched/winit
python3 - target/patched/winit/src/platform_impl/android/mod.rs <<'PY'
import sys
p = sys.argv[1]; s = open(p).read()
old = "            InputEvent::KeyEvent(key) => {\n                match key.key_code() {\n"
assert old in s, "winit key handling changed"
s = s.replace(old, old + "                    Keycode::Back => input_status = InputStatus::Unhandled,\n", 1)
open(p, "w").write(s)
PY
cargo ndk $TARGETS -P 26 -o "$OUT/pkg/lib" build --release --lib --config 'patch.crates-io.winit.path="target/patched/winit"' 

echo "== resources"
sed -e "s/@VERSION_CODE@/$CODE/" -e "s/@VERSION_NAME@/$VERSION/" android/AndroidManifest.xml > "$OUT/AndroidManifest.xml"
"$BT/aapt2" compile --dir android/res -o "$OUT/res/res.zip"
"$BT/aapt2" link -o "$OUT/base.apk" -I "$PLATFORM" --manifest "$OUT/AndroidManifest.xml" \
    --java "$OUT/gen" "$OUT/res/res.zip"

echo "== java"
javac -source 11 -target 11 -Xlint:-options -encoding UTF-8 -cp "$PLATFORM" -d "$OUT/classes" \
    $(find android/java "$OUT/gen" -name '*.java')
"$BT/d8" --release --min-api 26 --lib "$PLATFORM" --output "$OUT/dex" $(find "$OUT/classes" -name '*.class')

echo "== package"
cp "$OUT/dex/classes.dex" "$OUT/pkg/"
(cd "$OUT/pkg" && zip -qr ../base.apk classes.dex lib)
"$BT/zipalign" -p -f 4 "$OUT/base.apk" "$OUT/aligned.apk"

if [ -n "${OSMIUM_KEYSTORE:-}" ]; then
    KS="$OSMIUM_KEYSTORE"; PASS="${OSMIUM_KEYSTORE_PASS:?}"
else
    echo "(no release key set: signing with a throwaway debug key)"
    KS="$OUT/debug.jks"; PASS=android
    keytool -genkeypair -keystore "$KS" -storepass "$PASS" -keypass "$PASS" -alias osmium \
        -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Osmium debug" >/dev/null 2>&1
fi
mkdir -p dist
"$BT/apksigner" sign --ks "$KS" --ks-pass "pass:$PASS" --key-pass "pass:$PASS" --ks-key-alias osmium \
    --out dist/Osmium-android.apk "$OUT/aligned.apk"
"$BT/apksigner" verify dist/Osmium-android.apk
ls -la dist/Osmium-android.apk
