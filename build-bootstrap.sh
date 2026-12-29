#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
CACHE_DIR="$ROOT_DIR/.cache"
OUT_DIR="$ROOT_DIR/app/src/main/jniLibs/arm64-v8a"
OUT_SO="$OUT_DIR/libveloarch_bootstrap.so"
UPSTREAM_URL="http://os.archlinuxarm.org/os/ArchLinuxARM-aarch64-latest.tar.gz"
FALLBACK_URL="http://de3.mirror.archlinuxarm.org/os/ArchLinuxARM-aarch64-latest.tar.gz"
UPSTREAM_GZ="$CACHE_DIR/ArchLinuxARM-aarch64-latest.tar.gz"
PAYLOAD_ZST="$CACHE_DIR/arch-aarch64.tar.zst"
STUB_C="$CACHE_DIR/bootstrap_stub.c"
STUB_SO="$CACHE_DIR/bootstrap_stub.so"

FORCE=0
if [[ "${1:-}" == "--force" ]]; then
    FORCE=1
fi

NDK_DIR="${ANDROID_NDK_ROOT:-/data/data/com.termux/files/usr/opt/android-ndk}"
CC="$NDK_DIR/toolchains/llvm/prebuilt/linux-arm64/bin/aarch64-linux-android26-clang"
READELF="$NDK_DIR/toolchains/llvm/prebuilt/linux-arm64/bin/llvm-readelf"

mkdir -p "$CACHE_DIR" "$OUT_DIR"

if [[ ! -x "$CC" ]]; then
    echo "[!] NDK clang not found: $CC" >&2
    exit 1
fi

if [[ "$FORCE" -eq 0 && -f "$OUT_SO" && -f "$PAYLOAD_ZST" && "$OUT_SO" -nt "$PAYLOAD_ZST" ]]; then
    echo "[*] libveloarch_bootstrap.so is up to date ($(du -h "$OUT_SO" | awk '{print $1}'))."
    exit 0
fi

# 1. Download full upstream Arch Linux ARM rootfs (resumable, stall-safe).
download_resume() {
    local url="$1"
    curl -fL -C - --retry 5 --retry-delay 3 --connect-timeout 15 --speed-limit 20000 --speed-time 25 "$url" -o "$UPSTREAM_GZ"
}

if [[ "$FORCE" -eq 1 || ! -f "$UPSTREAM_GZ" ]]; then
    echo "[*] Downloading full upstream Arch Linux ARM rootfs..."
    download_resume "$UPSTREAM_URL" || download_resume "$FALLBACK_URL"
elif ! gzip -t "$UPSTREAM_GZ" 2>/dev/null; then
    echo "[*] Resuming partial upstream Arch Linux ARM rootfs ($(du -h "$UPSTREAM_GZ" | awk '{print $1}'))..."
    download_resume "$FALLBACK_URL" || download_resume "$UPSTREAM_URL"
fi

echo "[*] Verifying gzip integrity..."
if ! gzip -t "$UPSTREAM_GZ"; then
    echo "[!] Corrupted gzip detected, re-downloading cleanly..."
    rm -f "$UPSTREAM_GZ"
    download_resume "$FALLBACK_URL" || download_resume "$UPSTREAM_URL"
    gzip -t "$UPSTREAM_GZ"
fi

# 2. Recompress full upstream tarball without stripping using zstd -9 multi-threaded.
if [[ "$FORCE" -eq 1 || ! -f "$PAYLOAD_ZST" || "$UPSTREAM_GZ" -nt "$PAYLOAD_ZST" ]]; then
    echo "[*] Recompressing full rootfs stream -> zstd -9 -T0..."
    gzip -dc "$UPSTREAM_GZ" | zstd -9 -T0 -f -o "$PAYLOAD_ZST"
fi

# 3. Build minimal valid AArch64 ELF64 shared library stub.
cat > "$STUB_C" <<'EOF'
int veloarch_bootstrap_marker(void) {
    return 0x56454C4F; /* "VELO" */
}
EOF
"$CC" -shared -fPIC -O2 -Wl,--build-id=none "$STUB_C" -o "$STUB_SO"

# 4. Assemble ELF stub + zstd payload + 32-byte VELOBOOT little-endian footer.
STUB_SIZE=$(stat -c %s "$STUB_SO")
ZST_SIZE=$(stat -c %s "$PAYLOAD_ZST")
echo "[*] Assembling libveloarch_bootstrap.so (stub=${STUB_SIZE}B, zstd=${ZST_SIZE}B)..."

TMP_SO="$CACHE_DIR/libveloarch_bootstrap.so.tmp"
cat "$STUB_SO" "$PAYLOAD_ZST" > "$TMP_SO"

if command -v python3 >/dev/null 2>&1; then
    python3 - "$TMP_SO" "$STUB_SIZE" "$ZST_SIZE" <<'PY'
import struct, sys
path, offset, length = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
with open(path, "ab") as f:
    f.write(b"VELOBOOT" + struct.pack("<QQQ", offset, length, 1))
PY
elif command -v perl >/dev/null 2>&1; then
    perl -e '
        open my $fh, ">>", $ARGV[0] or die $!;
        binmode $fh;
        print $fh "VELOBOOT" . pack("Q<Q<Q<", $ARGV[1], $ARGV[2], 1);
        close $fh;
    ' "$TMP_SO" "$STUB_SIZE" "$ZST_SIZE"
else
    echo "[!] Need python3 or perl to append 32-byte VELOBOOT footer" >&2
    exit 1
fi

mv "$TMP_SO" "$OUT_SO"
chmod 755 "$OUT_SO"

echo "[+] Verifying ELF64 AArch64 header..."
if [[ -x "$READELF" ]]; then
    "$READELF" -h "$OUT_SO" | grep -E 'Class:|Machine:|Type:'
elif command -v readelf >/dev/null 2>&1; then
    readelf -h "$OUT_SO" | grep -E 'Class:|Machine:|Type:'
fi

echo "[+] Built: $OUT_SO ($(stat -c %s "$OUT_SO") bytes / $(du -h "$OUT_SO" | awk '{print $1}'))"
