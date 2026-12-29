#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
NDK_DIR="${ANDROID_NDK_ROOT:-/data/data/com.termux/files/usr/opt/android-ndk}"
TOOLCHAIN="$NDK_DIR/toolchains/llvm/prebuilt/linux-arm64/bin"
export CC_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android26-clang"
export CXX_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android26-clang++"
export AR_aarch64_linux_android="$TOOLCHAIN/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android26-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_AR="$TOOLCHAIN/llvm-ar"
export CFLAGS_aarch64_linux_android="-D__ANDROID_API__=26"

OUT_DIR="$ROOT_DIR/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$OUT_DIR"

echo "[*] Building VeloArch Rust crates (release, aarch64-linux-android)..."
cd "$ROOT_DIR/rust"
cargo build --release --target aarch64-linux-android -p velo-jni -p velo-enter -p velo-pkg

TARGET_DIR="$ROOT_DIR/rust/target/aarch64-linux-android/release"
cp "$TARGET_DIR/libveloarch_core.so" "$OUT_DIR/libveloarch_core.so"
cp "$TARGET_DIR/velo-enter" "$OUT_DIR/libveloarch_enter.so"
cp "$TARGET_DIR/velo-pkg" "$OUT_DIR/libveloarch_pkg.so"
chmod 755 "$OUT_DIR/libveloarch_core.so" "$OUT_DIR/libveloarch_enter.so" "$OUT_DIR/libveloarch_pkg.so"

echo "[+] Native artifacts ready:"
ls -lh "$OUT_DIR"
