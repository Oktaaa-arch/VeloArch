use crate::downloader::download_file_parallel;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub const DEFAULT_ALARM_URL: &str = "http://os.archlinuxarm.org/os/ArchLinuxARM-aarch64-latest.tar.gz";
pub const BUNDLE_FOOTER_MAGIC: &[u8; 8] = b"VELOBOOT";
pub const BUNDLE_FOOTER_LEN: u64 = 32;

#[derive(Serialize)]
struct ProgressEvent<'a> {
    stage: &'a str,
    percent: u8,
    message: &'a str,
}

fn emit(stage: &str, percent: u8, message: &str) {
    let ev = ProgressEvent {
        stage,
        percent: percent.min(100),
        message,
    };
    if let Ok(json) = serde_json::to_string(&ev) {
        println!("{json}");
        let _ = io::Write::flush(&mut io::stdout());
    }
}

pub fn cmd_bootstrap(args: &[String]) -> Result<(), String> {
    let mut rootfs: Option<PathBuf> = None;
    let mut url: Option<String> = None;
    let mut tarball: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = None;
    let mut dns = "1.1.1.1,8.8.8.8".to_string();
    let mut jobs = 8usize;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--rootfs" => {
                i += 1;
                rootfs = Some(PathBuf::from(args.get(i).ok_or("missing --rootfs value")?));
            }
            "--url" => {
                i += 1;
                url = Some(args.get(i).ok_or("missing --url value")?.clone());
            }
            "--tarball" => {
                i += 1;
                tarball = Some(PathBuf::from(args.get(i).ok_or("missing --tarball value")?));
            }
            "--bundle" => {
                i += 1;
                bundle = Some(PathBuf::from(args.get(i).ok_or("missing --bundle value")?));
            }
            "--dns" => {
                i += 1;
                dns = args.get(i).ok_or("missing --dns value")?.clone();
            }
            "--jobs" | "-j" => {
                i += 1;
                jobs = args
                    .get(i)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(8)
                    .clamp(1, 16);
            }
            other => return Err(format!("unknown bootstrap arg: {other}")),
        }
        i += 1;
    }

    let rootfs = rootfs.ok_or("missing --rootfs <dir>")?;
    let res = run_bootstrap(
        &rootfs,
        url.as_deref(),
        tarball.as_deref(),
        bundle.as_deref(),
        &dns,
        jobs,
    );
    if let Err(ref e) = res {
        emit("error", 0, e);
    }
    res
}

fn run_bootstrap(
    rootfs: &Path,
    url: Option<&str>,
    tarball: Option<&Path>,
    bundle: Option<&Path>,
    dns: &str,
    jobs: usize,
) -> Result<(), String> {
    fs::create_dir_all(rootfs).map_err(|e| format!("create rootfs: {e}"))?;

    if let Some(bundle_path) = bundle {
        if !bundle_path.exists() {
            return Err(format!("bundle not found: {}", bundle_path.display()));
        }
        emit("extract", 5, "Extracting built-in Arch Linux ARM bundle...");
        extract_bundle_archive(bundle_path, rootfs)?;
    } else {
        let (archive_path, cleanup_archive) = if let Some(local) = tarball {
            if !local.exists() {
                return Err(format!("tarball not found: {}", local.display()));
            }
            emit("download", 100, &format!("Using local tarball: {}", local.display()));
            (local.to_path_buf(), false)
        } else {
            let dl_url = url.unwrap_or(DEFAULT_ALARM_URL);
            let tmp_tar = rootfs
                .parent()
                .unwrap_or(Path::new("/data/local/tmp"))
                .join(".velo_bootstrap.tar.gz");
            emit("download", 1, &format!("Downloading {dl_url} ({jobs} threads)..."));
            let last_pct = Arc::new(AtomicU64::new(0));
            let size = download_file_parallel(dl_url, &tmp_tar, None, jobs, move |cur, total| {
                if total > 0 {
                    let pct = (cur.saturating_mul(100) / total).min(100);
                    let prev = last_pct.load(Ordering::Relaxed);
                    if pct != prev && last_pct.compare_exchange(prev, pct, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                        let mb_cur = cur as f64 / (1024.0 * 1024.0);
                        let mb_tot = total as f64 / (1024.0 * 1024.0);
                        emit("download", pct as u8, &format!("Downloading {mb_cur:.1} / {mb_tot:.1} MiB"));
                    }
                }
            })?;
            emit("download", 100, &format!("Downloaded {:.1} MiB", size as f64 / (1024.0 * 1024.0)));
            (tmp_tar, true)
        };

        emit("extract", 5, "Extracting Arch Linux ARM rootfs...");
        extract_archive(&archive_path, rootfs)?;
        if cleanup_archive {
            let _ = fs::remove_file(&archive_path);
        }
    }

    emit("configure", 85, "Configuring DNS, pacman, and bridge directories...");
    configure_rootfs(rootfs, dns)?;
    emit("done", 100, "Arch Linux ARM rootfs ready.");
    Ok(())
}

/// Extracts a zstd-compressed tar payload appended to an ELF stub with a 32-byte `VELOBOOT` footer.
pub fn extract_bundle_archive(bundle_path: &Path, rootfs: &Path) -> Result<(), String> {
    fs::create_dir_all(rootfs).map_err(|e| format!("create rootfs: {e}"))?;
    let mut file = File::open(bundle_path).map_err(|e| format!("open bundle: {e}"))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("stat bundle: {e}"))?
        .len();
    if file_len <= BUNDLE_FOOTER_LEN {
        return Err(format!("bundle too small: {file_len} bytes"));
    }

    file.seek(SeekFrom::End(-(BUNDLE_FOOTER_LEN as i64)))
        .map_err(|e| format!("seek footer: {e}"))?;
    let mut footer = [0u8; 32];
    file.read_exact(&mut footer)
        .map_err(|e| format!("read footer: {e}"))?;
    if &footer[0..8] != BUNDLE_FOOTER_MAGIC {
        return Err("invalid bundle magic (expected VELOBOOT)".to_string());
    }
    let payload_offset = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    let payload_len = u64::from_le_bytes(footer[16..24].try_into().unwrap());
    let _flags = u64::from_le_bytes(footer[24..32].try_into().unwrap());

    let expected_end = payload_offset
        .checked_add(payload_len)
        .and_then(|v| v.checked_add(BUNDLE_FOOTER_LEN));
    if expected_end != Some(file_len) || payload_len == 0 {
        return Err(format!(
            "corrupt bundle footer (offset={payload_offset}, len={payload_len}, file_len={file_len})"
        ));
    }

    file.seek(SeekFrom::Start(payload_offset))
        .map_err(|e| format!("seek payload: {e}"))?;
    let limited = file.take(payload_len);
    let reader = BufReader::with_capacity(256 * 1024, limited);
    let counted = CountingReader {
        inner: reader,
        read: 0,
        total: payload_len,
        last_pct: 0,
    };
    let decoder = zstd::stream::read::Decoder::new(counted)
        .map_err(|e| format!("zstd init failed: {e}"))?;
    unpack_tar(decoder, rootfs)
}

fn unpack_tar<R: Read>(decoder: R, rootfs: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(decoder);
    archive.set_preserve_permissions(true);
    archive.set_preserve_ownerships(true);
    archive.set_preserve_mtime(true);
    archive.set_unpack_xattrs(false);
    archive.set_overwrite(true);

    let entries = archive.entries().map_err(|e| format!("tar entries: {e}"))?;
    let mut count = 0u64;
    for entry in entries {
        let mut entry = entry.map_err(|e| format!("tar entry: {e}"))?;
        let path = entry.path().map_err(|e| e.to_string())?.to_path_buf();
        if path.as_os_str() == "." || path.as_os_str().is_empty() {
            continue;
        }
        // Best-effort unpack: Android kernels may reject special device nodes inside chroot.
        if let Err(e) = entry.unpack_in(rootfs) {
            let s = path.to_string_lossy();
            if !s.starts_with("dev/") && !s.starts_with("./dev/") {
                eprintln!("[velo-pkg] warn: unpack {s}: {e}");
            }
        }
        count += 1;
        if count % 2500 == 0 {
            emit("extract", 50, &format!("Extracted {count} entries..."));
        }
    }
    emit("extract", 80, &format!("Extracted {count} entries."));
    Ok(())
}

fn extract_archive(archive_path: &Path, rootfs: &Path) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("open archive: {e}"))?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut reader = BufReader::with_capacity(256 * 1024, file);

    // Detect compression by magic bytes (works regardless of file extension).
    let mut magic = [0u8; 4];
    let n = reader.read(&mut magic).map_err(|e| format!("read magic: {e}"))?;
    let is_gzip = n >= 2 && magic[0] == 0x1f && magic[1] == 0x8b;
    let is_zstd = n >= 4 && magic == [0x28, 0xb5, 0x2f, 0xfd];

    let chained = io::Cursor::new(magic[..n].to_vec()).chain(reader);
    let counted = CountingReader {
        inner: chained,
        read: 0,
        total,
        last_pct: 0,
    };

    let decoder: Box<dyn Read> = if is_gzip {
        Box::new(flate2::read::MultiGzDecoder::new(counted))
    } else if is_zstd {
        Box::new(zstd::stream::read::Decoder::new(counted).map_err(|e| format!("zstd init: {e}"))?)
    } else {
        Box::new(counted)
    };

    unpack_tar(decoder, rootfs)
}

struct CountingReader<R: Read> {
    inner: R,
    read: u64,
    total: u64,
    last_pct: u8,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        if self.total > 0 {
            let pct = ((self.read.saturating_mul(75)) / self.total).min(75) as u8 + 5;
            if pct >= self.last_pct + 3 {
                self.last_pct = pct;
                emit("extract", pct, &format!("Extracting rootfs ({pct}%)..."));
            }
        }
        Ok(n)
    }
}

fn configure_rootfs(rootfs: &Path, dns_csv: &str) -> Result<(), String> {
    for dir in [
        "proc",
        "sys",
        "dev",
        "dev/pts",
        "dev/shm",
        "tmp",
        "root",
        "mnt/sdcard",
        "run/veloarch",
        "etc/veloarch",
        "usr/local/bin",
        "var/cache/pacman/pkg",
        "var/lib/pacman/sync",
    ] {
        let _ = fs::create_dir_all(rootfs.join(dir));
    }

    // Write DNS resolv.conf (unlink dangling symlink first).
    let resolv = rootfs.join("etc/resolv.conf");
    if let Ok(meta) = fs::symlink_metadata(&resolv) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(&resolv);
        }
    }
    let mut dns_body = String::new();
    for ip in dns_csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        dns_body.push_str("nameserver ");
        dns_body.push_str(ip);
        dns_body.push('\n');
    }
    if dns_body.is_empty() {
        dns_body.push_str("nameserver 1.1.1.1\nnameserver 8.8.8.8\n");
    }
    fs::write(&resolv, dns_body).map_err(|e| format!("write resolv.conf: {e}"))?;

    // Tune pacman.conf for Android chroot speed & compatibility.
    let pacman_conf = rootfs.join("etc/pacman.conf");
    if let Ok(content) = fs::read_to_string(&pacman_conf) {
        let mut lines = Vec::new();
        let mut has_sandbox_off = false;
        let mut has_parallel = false;
        for line in content.lines() {
            let t = line.trim();
            if t == "DisableSandbox" {
                has_sandbox_off = true;
                lines.push(line.to_string());
            } else if t == "#DisableSandbox" {
                has_sandbox_off = true;
                lines.push("DisableSandbox".to_string());
            } else if t == "CheckSpace" {
                // Android chroot mountinfo does not expose `/` to libalpm's CheckSpace check.
                lines.push("#CheckSpace".to_string());
            } else if t.starts_with("#ParallelDownloads") || t.starts_with("ParallelDownloads") {
                has_parallel = true;
                lines.push("ParallelDownloads = 8".to_string());
            } else {
                lines.push(line.to_string());
            }
        }
        let mut out = Vec::with_capacity(lines.len() + 2);
        for line in lines {
            out.push(line.clone());
            if line.trim() == "[options]" {
                if !has_sandbox_off {
                    out.push("DisableSandbox".to_string());
                }
                if !has_parallel {
                    out.push("ParallelDownloads = 8".to_string());
                }
            }
        }
        let _ = fs::write(&pacman_conf, out.join("\n") + "\n");
    }

    // Write a sensible Arch Linux ARM mirrorlist if missing.
    let mirrorlist = rootfs.join("etc/pacman.d/mirrorlist");
    if !mirrorlist.exists() {
        let default_mirrors = "\
Server = http://mirror.archlinuxarm.org/$arch/$repo
Server = http://sg.mirror.archlinuxarm.org/$arch/$repo
Server = http://jp.mirror.archlinuxarm.org/$arch/$repo
Server = http://de3.mirror.archlinuxarm.org/$arch/$repo
Server = http://fl.us.mirror.archlinuxarm.org/$arch/$repo
";
        let _ = fs::write(&mirrorlist, default_mirrors);
    }

    Ok(())
}
