use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub fn make_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(120))
        .redirects(10)
        .build()
}

pub fn download_file_parallel(
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    jobs: usize,
    progress: impl Fn(u64, u64) + Send + Sync + 'static,
) -> Result<u64, String> {
    let agent = make_agent();
    let jobs = jobs.clamp(1, 16);

    // Probe content length and range support.
    let head = agent.head(url).call();
    let (total_len, accept_ranges) = match head {
        Ok(resp) => {
            let len = resp
                .header("content-length")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let ranges = resp
                .header("accept-ranges")
                .map(|v| v.to_ascii_lowercase().contains("bytes"))
                .unwrap_or(false);
            (len, ranges)
        }
        Err(_) => (0, false),
    };

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let tmp = dest.with_extension("part");

    // Use parallel ranged download for archives >= 2 MiB when server supports ranges.
    let use_parallel = jobs > 1 && accept_ranges && total_len >= 2 * 1024 * 1024;
    if use_parallel {
        let f = File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        f.set_len(total_len)
            .map_err(|e| format!("allocate {}: {e}", tmp.display()))?;
        drop(f);

        let downloaded = Arc::new(AtomicU64::new(0));
        let failed = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(progress);
        let chunk_size = total_len.div_ceil(jobs as u64);
        let mut handles = Vec::with_capacity(jobs);

        for idx in 0..jobs {
            let start = idx as u64 * chunk_size;
            if start >= total_len {
                break;
            }
            let end = ((start + chunk_size).min(total_len)) - 1;
            let url = url.to_string();
            let tmp_path = tmp.clone();
            let downloaded = Arc::clone(&downloaded);
            let failed = Arc::clone(&failed);
            let progress = Arc::clone(&progress);
            let agent = make_agent();

            handles.push(thread::spawn(move || -> Result<(), String> {
                let range_hdr = format!("bytes={start}-{end}");
                let resp = agent
                    .get(&url)
                    .set("Range", &range_hdr)
                    .call()
                    .map_err(|e| format!("range {range_hdr} failed: {e}"))?;
                if resp.status() != 206 {
                    return Err(format!("expected 206 for {range_hdr}, got {}", resp.status()));
                }
                let mut reader = resp.into_reader();
                let mut out = OpenOptions::new()
                    .write(true)
                    .open(&tmp_path)
                    .map_err(|e| format!("open part: {e}"))?;
                out.seek(SeekFrom::Start(start))
                    .map_err(|e| format!("seek part: {e}"))?;
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    if failed.load(Ordering::Relaxed) {
                        return Err("aborted".into());
                    }
                    let n = reader
                        .read(&mut buf)
                        .map_err(|e| format!("read range: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])
                        .map_err(|e| format!("write part: {e}"))?;
                    let cur = downloaded.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                    progress(cur, total_len);
                }
                Ok(())
            }));
        }

        let mut err_msg = None;
        for h in handles {
            match h.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    failed.store(true, Ordering::Relaxed);
                    err_msg = Some(e);
                }
                Err(_) => {
                    failed.store(true, Ordering::Relaxed);
                    err_msg = Some("worker thread panicked".into());
                }
            }
        }
        if let Some(e) = err_msg {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    } else {
        let resp = agent
            .get(url)
            .call()
            .map_err(|e| format!("GET {url} failed: {e}"))?;
        let content_len = resp
            .header("content-length")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(total_len);
        let mut reader = resp.into_reader();
        let mut out = File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut cur = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("read error: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("write error: {e}"))?;
            cur += n as u64;
            progress(cur, content_len);
        }
        out.flush().map_err(|e| format!("flush error: {e}"))?;
    }

    if let Some(expected) = expected_sha256 {
        let actual = sha256_file(&tmp)?;
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "sha256 mismatch for {}: expected {expected}, got {actual}",
                dest.display()
            ));
        }
    }

    let final_size = fs::metadata(&tmp).map(|m| m.len()).unwrap_or(total_len);
    fs::rename(&tmp, dest).map_err(|e| format!("rename to {}: {e}", dest.display()))?;
    Ok(final_size)
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("hash read: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

pub fn noop_progress(_: u64, _: u64) {}
