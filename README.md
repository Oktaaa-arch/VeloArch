# VeloArch

**VeloArch** adalah aplikasi terminal Android **root-native** dengan **Arch Linux ARM (`aarch64`) built-in**, ditenagai mesin emulator terminal & renderer GPU berbasis **Rust + wgpu** dan antarmuka **Jetpack Compose (Material 3)**.

> Dirancang untuk perangkat Android `arm64-v8a` ber-akses root (Magisk / KernelSU) yang membutuhkan lingkungan Arch Linux penuh dengan performa native chroot (tanpa overhead `proot`), dukungan multi-tab & split-pane, serta akselerator paket `velo-pkg`.

---

## Fitur Utama

### Runtime & Lingkungan Arch Linux ARM
- **Root-Native Chroot (`velo-enter`)**: Masuk langsung ke rootfs Arch Linux ARM menggunakan `chroot` + bind mount (`/proc`, `/sys`, `/dev`, `/dev/pts`, `tmpfs` untuk `/tmp` & `/dev/shm`, serta `/mnt/sdcard`).
- **Built-in Rootfs Bundle**: Rootfs `ArchLinuxARM-aarch64` dikemas sebagai payload `zstd` di dalam `libveloarch_bootstrap.so` (dengan footer `VELOBOOT`) untuk ekstraksi cepat langsung dari aplikasi, plus opsi impor tarball lokal (`.tar.gz` / `.tar.zst`).
- **Setup Otomatis**:
  - Ekstraksi rootfs & konfigurasi DNS Android otomatis (`/etc/resolv.conf` & `/etc/hosts`).
  - Penyesuaian `/etc/pacman.conf` untuk Android chroot (`DisableSandbox`, `#CheckSpace`, `ParallelDownloads = 8`).
  - Inisialisasi keyring (`pacman-key --init && pacman-key --populate archlinuxarm`).
  - Instalasi otomatis paket resmi `sudo` (`/usr/bin/sudo`) dengan fallback shim offline jika perangkat tidak terhubung internet saat setup awal.
- **Dukungan KernelSU & Magisk**: Deteksi otomatis flag `su` (`-M` / `--mount-master` dan `-W` / `--no-wrapper`).

### Terminal Emulator & GPU Renderer (Rust + wgpu)
- **GPU-Accelerated Rendering (`velo-render`)**: Pipeline shader WGSL (`wgpu`) dengan glyph atlas Nerd Font bawaan (`velo_nerd.ttf`) dan dukungan cap refresh rate hingga **120Hz**.
- **Multi-Tab & Split Pane**: Buka beberapa sesi terminal sekaligus, bagi layar secara horizontal (`◫ H`) atau vertikal (`⬓ V`), dan tutup pane/tab langsung dari navigation drawer.
- **Gestur Sentuh Presisi**:
  - **Scroll & fling natural** (mendukung scrollback hingga 100.000 baris).
  - **Pinch-to-zoom 2 jari** untuk memperbesar/memperkecil ukuran font secara live (diprioritaskan di atas swipe drawer kiri agar tidak bentrok).
  - **Long-press** untuk seleksi teks berbasis kata lengkap dengan handle drag, Copy, Paste, dan Select All.
  - **Tap URL** langsung membuka tautan ke browser Android.
  - **Swipe dari tepi kiri** untuk membuka drawer sesi, split pane, WakeLock, dan Settings.
- **Extra Keys Bar**: Tombol cepat 2 baris (`ESC`, `/`, `-`, `|`, `HOME`, `UP`, `END`, `PASTE`, `TAB`, `CTRL` sticky, `ALT` sticky, panah, `PGUP`, `PGDN`).

### Akselerator Paket & Android Bridge (`velo-pkg`)
Tersedia langsung di dalam shell Arch (`/usr/local/bin/velo-pkg`), beserta wrapper `velo-clip` dan `velo-open`:

| Perintah | Fungsi |
|---|---|
| `velo-pkg sync [--jobs N]` | Unduh database repo `pacman` secara paralel |
| `velo-pkg install <pkgs...> [--jobs N] [--noconfirm]` | Pre-fetch paket & dependensi secara paralel lalu instal via `pacman` |
| `velo-pkg upgrade [--jobs N] [--noconfirm]` | Sinkronisasi + pre-fetch upgrade paralel lalu `pacman -Su` |
| `velo-pkg mirror-bench` | Benchmark mirror Arch Linux ARM & urutkan `/etc/pacman.d/mirrorlist` |
| `velo-clip --get` / `velo-clip --set` | Baca/tulis clipboard Android dari dalam shell Arch |
| `velo-open <url>` | Buka URL/Intent Android dari dalam shell Arch |

### Tema, Konfigurasi Live & Dotfiles
- **4 Tema Bawaan**: `ayu` (Ayu Dark Slate, default), `tokyonight`, `catppuccin`, dan `gruvbox`.
- **Hot-Reload `config.toml`**: Perubahan pada `/etc/veloarch/config.toml` (atau lewat menu **Settings** di aplikasi) langsung dimuat ulang tanpa restart sesi.
- **Dotfiles Siap Pakai**: Prompt 2-baris bergaya Nerd Font pill (`okta` + status Git/venv/exit code) untuk `bash` dan `zsh`, lengkap dengan alias cepat (`update`, `i`, `r`, `search`, `clean`, `sync`, `mirrors`, `gs`, `ga`, `gc`, `gp`, `gd`, `extract`, `backup`, `mkcd`).

---

## Persyaratan

- **Android**: API 26+ (Android 8.0 Oreo ke atas)
- **Arsitektur**: `arm64-v8a` (`aarch64`)
- **Akses Root**: Magisk atau KernelSU (`uid=0`)
- **Ruang Penyimpanan**: ±2 GB ruang kosong untuk ekstraksi rootfs Arch Linux ARM & cache paket

---

## Instalasi (APK)

1. Unduh file APK terbaru dari halaman **[Releases](https://github.com/Oktaaa-arch/VeloArch/releases)**.
2. Instal APK di perangkat Android `arm64-v8a`.
3. Buka **VeloArch** dan berikan izin **Root (`su`)** saat diminta oleh Magisk/KernelSU.
4. Tunggu Setup Wizard menyelesaikan:
   - Ekstraksi rootfs Arch Linux ARM bawaan
   - Inisialisasi keyring `pacman-key`
   - Instalasi paket `sudo` (disarankan terhubung ke internet saat peluncuran pertama)
5. Setelah selesai, terminal Arch Linux ARM akan terbuka otomatis dan siap digunakan.

---

## Konfigurasi (`config.toml`)

Lokasi di dalam Arch: `/etc/veloarch/config.toml` (bind-mounted dari `/data/data/com.veloarch.terminal/files/config.toml`).

```toml
theme = "ayu"            # ayu | tokyonight | catppuccin | gruvbox
font_size = 14.0         # 8.0 .. 36.0
line_height = 1.15       # 0.9 .. 2.0
fps_cap = 120            # 60 | 120
scrollback_lines = 10000 # 500 .. 100000
cursor_style = "underline" # block | beam | underline
shell = "/bin/bash"
parallel_downloads = 8   # 1 .. 32
wakelock_default = false
```

---

## Arsitektur Proyek

```text
VeloArch/
├── app/                              # Aplikasi Android (Kotlin + Jetpack Compose)
│   └── src/main/java/com/veloarch/terminal/
│       ├── MainActivity.kt           # UI utama, Navigation Drawer, lifecycle engine
│       ├── nativebridge/VeloNative.kt# Bridge JNI ke Rust
│       ├── service/VeloBridgeService.kt # Foreground service & WakeLock
│       ├── ui/                       # TerminalSurfaceView, ExtraKeysBar, SetupWizard, SettingsSheet, SelectionOverlay
│       └── util/                     # RootUtils, DnsResolver
├── rust/                             # Workspace Rust (target aarch64-linux-android)
│   └── crates/
│       ├── velo-config/              # Parser config.toml, watcher hot-reload, palet tema
│       ├── velo-term/                # VT/ANSI parser, grid, scrollback, seleksi, split layout, URL detector
│       ├── velo-render/              # Renderer GPU wgpu + glyph atlas + shader WGSL
│       ├── velo-pty/                 # Manajemen PTY & peluncuran `su` (Magisk/KernelSU)
│       ├── velo-jni/                 # Orchestrator VeloEngine, bridge socket, ekspor JNI (libveloarch_core.so)
│       ├── velo-enter/               # Mount namespace, chroot launcher, dotfiles & hosts sync (libveloarch_enter.so)
│       └── velo-pkg/                 # Ekstraktor bootstrap VELOBOOT, downloader paralel, bridge CLI (libveloarch_pkg.so)
├── build-native.sh                   # Build semua crate Rust -> app/src/main/jniLibs/arm64-v8a/
├── build-bootstrap.sh                # Unduh ArchLinuxARM rootfs -> kemas libveloarch_bootstrap.so
└── build-apk.sh                      # Pipeline build penuh: native + bootstrap + Gradle assembleDebug
```

---

## Build dari Source

### Prasyarat Build
- **Rust toolchain** dengan target `aarch64-linux-android` (`rustup target add aarch64-linux-android`)
- **Android NDK** (`ANDROID_NDK_ROOT`) & **Android SDK** (compileSdk 36, JDK 17, Gradle)
- Utilitas: `curl`, `gzip`, `zstd`, `python3` (untuk membungkus `libveloarch_bootstrap.so`)

### Langkah Build

```bash
# 1. Build seluruh crate Rust untuk arm64-v8a
./build-native.sh

# 2. Unduh & kemas Arch Linux ARM rootfs ke libveloarch_bootstrap.so
./build-bootstrap.sh

# 3. Atau jalankan pipeline penuh sekaligus build APK debug
./build-apk.sh
```

Output APK akan dihasilkan di `app/build/outputs/apk/debug/app-debug.apk`.
