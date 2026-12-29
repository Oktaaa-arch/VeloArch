#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
AAPT2="/data/data/com.termux/files/usr/opt/android-sdk/build-tools/37.0.0/aapt2"

"$ROOT_DIR/build-native.sh"
"$ROOT_DIR/build-bootstrap.sh"

echo "[*] Building Android APK (debug)..."
cd "$ROOT_DIR"
gradle assembleDebug -Pandroid.aapt2FromMavenOverride="$AAPT2"

APK="$ROOT_DIR/app/build/outputs/apk/debug/app-debug.apk"
if [[ -f "$APK" ]]; then
    echo "[+] APK built: $APK ($(du -h "$APK" | awk '{print $1}'))"
fi
