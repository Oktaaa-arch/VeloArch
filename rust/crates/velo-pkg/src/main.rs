mod alpm_db;
mod bootstrap;
mod bridge;
mod downloader;

use alpm_db::{
    expand_mirror_url, load_local_versions, load_sync_db, parse_enabled_repos, parse_mirrorlist,
    resolve_install_list, resolve_upgrade_list, PackageDesc,
};
use downloader::{download_file_parallel, make_agent, noop_progress};
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

const PACMAN_CONF: &str = "/etc/pacman.conf";
const MIRRORLIST: &str = "/etc/pacman.d/mirrorlist";
const SYNC_DIR: &str = "/var/lib/pacman/sync";
const LOCAL_DIR: &str = "/var/lib/pacman/local";
const CACHE_DIR: &str = "/var/cache/pacman/pkg";
const ARCH: &str = "aarch64";

const BENCH_MIRRORS: &[&str] = &[
    "http://sg.mirror.archlinuxarm.org/$arch/$repo",
    "http://jp.mirror.archlinuxarm.org/$arch/$repo",
    "http://tw.mirror.archlinuxarm.org/$arch/$repo",
    "http://de3.mirror.archlinuxarm.org/$arch/$repo",
    "http://nl.mirror.archlinuxarm.org/$arch/$repo",
    "http://fl.us.mirror.archlinuxarm.org/$arch/$repo",
    "http://ca.us.mirror.archlinuxarm.org/$arch/$repo",
    "http://mirror.archlinuxarm.org/$arch/$repo",
];

fn print_help() {
    println!(
        "velo-pkg - VeloArch parallel Arch Linux ARM package accelerator & bridge CLI\n\
         \n\
         USAGE:\n\
           velo-pkg <SUBCOMMAND> [OPTIONS]\n\
         \n\
         SUBCOMMANDS:\n\
           bootstrap --rootfs <dir> (--bundle <so> | --url <url> | --tarball <file>) [--dns <csv>] [--jobs N]\n\
           sync [--jobs N]                   Download pacman repo DBs in parallel\n\
           install <pkgs...> [--jobs N] [--noconfirm]\n\
                                             Pre-fetch packages + deps in parallel, then run pacman\n\
           upgrade [--jobs N] [--noconfirm]  Sync + pre-fetch upgrades in parallel, then run pacman -Syu\n\
           mirror-bench                      Benchmark mirrors and update /etc/pacman.d/mirrorlist\n\
           bridge-clip [--get | --set]       Read/write Android clipboard via VeloArch socket\n\
           bridge-open <url>                 Open URL/Intent on Android via VeloArch socket\n\
           -v, --version                     Print version\n\
           -h, --help                        Show this help message"
    );
}

fn load_repos_and_mirrors() -> Result<(Vec<String>, Vec<String>), String> {
    let conf = fs::read_to_string(PACMAN_CONF)
        .map_err(|e| format!("read {PACMAN_CONF}: {e}"))?;
    let repos = parse_enabled_repos(&conf);
    let mlist = fs::read_to_string(MIRRORLIST)
        .map_err(|e| format!("read {MIRRORLIST}: {e}"))?;
    let mirrors = parse_mirrorlist(&mlist);
    if mirrors.is_empty() {
        return Err("no mirrors found in /etc/pacman.d/mirrorlist".into());
    }
    Ok((repos, mirrors))
}

fn cmd_sync(jobs: usize) -> Result<(), String> {
    let (repos, mirrors) = load_repos_and_mirrors()?;
    fs::create_dir_all(SYNC_DIR).map_err(|e| format!("mkdir {SYNC_DIR}: {e}"))?;
    let primary_mirror = mirrors[0].clone();
    println!("[velo-pkg] syncing {} repos in parallel...", repos.len());
    let t0 = Instant::now();

    let queue = Arc::new(Mutex::new(repos));
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let workers = jobs.clamp(1, 8);
    let mut handles = Vec::new();
    for _ in 0..workers {
        let q = Arc::clone(&queue);
        let errs = Arc::clone(&errors);
        let mirror = primary_mirror.clone();
        handles.push(thread::spawn(move || loop {
            let repo = {
                let mut g = q.lock().unwrap();
                g.pop()
            };
            let Some(repo) = repo else { break };
            let url = format!("{}/{repo}.db", expand_mirror_url(&mirror, &repo, ARCH));
            let dest = Path::new(SYNC_DIR).join(format!("{repo}.db"));
            match download_file_parallel(&url, &dest, None, 1, noop_progress) {
                Ok(sz) => println!("  [+] {repo}.db ({:.1} KiB)", sz as f64 / 1024.0),
                Err(e) => {
                    eprintln!("  [!] {repo}.db failed: {e}");
                    errs.lock().unwrap().push(format!("{repo}: {e}"));
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    println!("[velo-pkg] sync done in {:.2}s", t0.elapsed().as_secs_f32());
    let errs = errors.lock().unwrap();
    if errs.len() > 0 && errs.len() == workers {
        return Err(errs.join("; "));
    }
    Ok(())
}

fn prefetch_packages(pkgs: &[PackageDesc], mirrors: &[String], jobs: usize) -> Result<(), String> {
    if pkgs.is_empty() {
        println!("[velo-pkg] all packages already cached / up to date.");
        return Ok(());
    }
    fs::create_dir_all(CACHE_DIR).map_err(|e| format!("mkdir {CACHE_DIR}: {e}"))?;
    let to_fetch: Vec<PackageDesc> = pkgs
        .iter()
        .filter(|p| !Path::new(CACHE_DIR).join(&p.filename).exists())
        .cloned()
        .collect();
    if to_fetch.is_empty() {
        println!("[velo-pkg] {} packages already in cache.", pkgs.len());
        return Ok(());
    }

    println!(
        "[velo-pkg] pre-fetching {} packages ({} parallel workers)...",
        to_fetch.len(),
        jobs
    );
    let t0 = Instant::now();
    let total_bytes = Arc::new(Mutex::new(0u64));
    let queue = Arc::new(Mutex::new(to_fetch));
    let mirrors = Arc::new(mirrors.to_vec());
    let mut handles = Vec::new();
    for _ in 0..jobs.clamp(1, 16) {
        let q = Arc::clone(&queue);
        let m = Arc::clone(&mirrors);
        let tb = Arc::clone(&total_bytes);
        handles.push(thread::spawn(move || loop {
            let pkg = {
                let mut g = q.lock().unwrap();
                g.pop()
            };
            let Some(pkg) = pkg else { break };
            let dest = Path::new(CACHE_DIR).join(&pkg.filename);
            let mut ok = false;
            for tmpl in m.iter().take(3) {
                let url = format!("{}/{}", expand_mirror_url(tmpl, &pkg.repo, ARCH), pkg.filename);
                if let Ok(sz) = download_file_parallel(
                    &url,
                    &dest,
                    pkg.sha256.as_deref(),
                    1,
                    noop_progress,
                ) {
                    *tb.lock().unwrap() += sz;
                    println!("  [+] {}-{} ({:.1} KiB)", pkg.name, pkg.version, sz as f64 / 1024.0);
                    ok = true;
                    break;
                }
            }
            if !ok {
                eprintln!("  [!] failed to pre-fetch {} (pacman will retry)", pkg.name);
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let dt = t0.elapsed().as_secs_f32().max(0.01);
    let mb = *total_bytes.lock().unwrap() as f64 / (1024.0 * 1024.0);
    println!("[velo-pkg] fetched {mb:.2} MiB in {dt:.2}s ({:.2} MiB/s)", mb / dt as f64);
    Ok(())
}

fn load_all_sync_pkgs(repos: &[String]) -> Vec<PackageDesc> {
    let mut all = Vec::new();
    for repo in repos {
        if let Ok(list) = load_sync_db(Path::new(SYNC_DIR), repo) {
            all.extend(list);
        }
    }
    all
}

fn parse_jobs_and_noconfirm(args: &[String]) -> (usize, bool, Vec<String>) {
    let mut jobs = 8usize;
    let mut noconfirm = false;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--jobs" | "-j" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    jobs = v;
                }
            }
            "--noconfirm" => noconfirm = true,
            other => rest.push(other.to_string()),
        }
        i += 1;
    }
    (jobs.clamp(1, 16), noconfirm, rest)
}

fn cmd_install(args: &[String]) -> Result<(), String> {
    let (jobs, noconfirm, pkgs) = parse_jobs_and_noconfirm(args);
    if pkgs.is_empty() {
        return Err("usage: velo-pkg install <pkgs...>".into());
    }
    let (repos, mirrors) = load_repos_and_mirrors()?;
    let sync_pkgs = load_all_sync_pkgs(&repos);
    let local = load_local_versions(Path::new(LOCAL_DIR));
    let needed = resolve_install_list(&pkgs, &sync_pkgs, &local);
    let _ = prefetch_packages(&needed, &mirrors, jobs);

    let mut cmd = Command::new("pacman");
    cmd.arg("-S").arg("--needed");
    if noconfirm {
        cmd.arg("--noconfirm");
    }
    cmd.args(&pkgs);
    let status = cmd.status().map_err(|e| format!("exec pacman: {e}"))?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn cmd_upgrade(args: &[String]) -> Result<(), String> {
    let (jobs, noconfirm, _) = parse_jobs_and_noconfirm(args);
    let _ = cmd_sync(jobs);
    let (repos, mirrors) = load_repos_and_mirrors()?;
    let sync_pkgs = load_all_sync_pkgs(&repos);
    let local = load_local_versions(Path::new(LOCAL_DIR));
    let upgrades = resolve_upgrade_list(&sync_pkgs, &local);
    let _ = prefetch_packages(&upgrades, &mirrors, jobs);

    let mut cmd = Command::new("pacman");
    cmd.arg("-Su");
    if noconfirm {
        cmd.arg("--noconfirm");
    }
    let status = cmd.status().map_err(|e| format!("exec pacman: {e}"))?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn cmd_mirror_bench() -> Result<(), String> {
    println!("[velo-pkg] benchmarking {} Arch Linux ARM mirrors...", BENCH_MIRRORS.len());
    let results = Arc::new(Mutex::new(Vec::<(u128, String)>::new()));
    let mut handles = Vec::new();
    for &tmpl in BENCH_MIRRORS {
        let results = Arc::clone(&results);
        handles.push(thread::spawn(move || {
            let url = format!("{}/core.db", expand_mirror_url(tmpl, "core", ARCH));
            let agent = make_agent();
            let t0 = Instant::now();
            if agent.head(&url).call().is_ok() {
                let ms = t0.elapsed().as_millis();
                println!("  [+] {ms:>4} ms  {tmpl}");
                results.lock().unwrap().push((ms, tmpl.to_string()));
            } else {
                println!("  [-] fail     {tmpl}");
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let mut list = results.lock().unwrap().clone();
    list.sort_by_key(|(ms, _)| *ms);
    if list.is_empty() {
        return Err("all mirror probes failed".into());
    }
    let mut content = String::from("# Generated by velo-pkg mirror-bench\n");
    for (_, m) in &list {
        content.push_str("Server = ");
        content.push_str(m);
        content.push('\n');
    }
    fs::write(MIRRORLIST, content).map_err(|e| format!("write {MIRRORLIST}: {e}"))?;
    println!("[velo-pkg] updated {MIRRORLIST} (fastest: {})", list[0].1);
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return;
    }
    let res = match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        "-v" | "--version" => {
            println!("velo-pkg {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "bootstrap" => bootstrap::cmd_bootstrap(&args[1..]),
        "sync" => {
            let (jobs, _, _) = parse_jobs_and_noconfirm(&args[1..]);
            cmd_sync(jobs)
        }
        "install" => cmd_install(&args[1..]),
        "upgrade" => cmd_upgrade(&args[1..]),
        "mirror-bench" => cmd_mirror_bench(),
        "bridge-clip" => bridge::cmd_clip(&args[1..]),
        "bridge-open" => bridge::cmd_open(&args[1..]),
        other => Err(format!("unknown subcommand: {other} (try --help)")),
    };
    if let Err(e) = res {
        eprintln!("[velo-pkg] error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pacman_desc_and_deps() {
        let raw = "\
%FILENAME%
ripgrep-14.1.1-1-aarch64.pkg.tar.xz

%NAME%
ripgrep

%VERSION%
14.1.1-1

%CSIZE%
1234567

%SHA256SUM%
deadbeef

%DEPENDS%
gcc-libs
pcre2>=10.42

%PROVIDES%
rg=14.1.1
";
        let d = alpm_db::parse_desc(raw, "extra");
        assert_eq!(d.name, "ripgrep");
        assert_eq!(d.version, "14.1.1-1");
        assert_eq!(d.csize, 1234567);
        assert_eq!(d.depends, vec!["gcc-libs", "pcre2"]);
        assert_eq!(d.provides, vec!["rg"]);
        assert_eq!(d.sha256.as_deref(), Some("deadbeef"));
    }

    #[test]
    fn parse_mirrorlist_and_repos() {
        let ml = "# comment\nServer = http://sg.mirror.archlinuxarm.org/$arch/$repo\n";
        let ms = parse_mirrorlist(ml);
        assert_eq!(ms.len(), 1);
        assert_eq!(
            expand_mirror_url(&ms[0], "core", "aarch64"),
            "http://sg.mirror.archlinuxarm.org/aarch64/core"
        );
        let conf = "[options]\nDisableSandbox\n[core]\nInclude=x\n[extra]\nInclude=x\n";
        assert_eq!(parse_enabled_repos(conf), vec!["core", "extra"]);
    }

    #[test]
    fn resolve_transitive_deps() {
        let repos = vec![
            PackageDesc {
                name: "app".into(),
                version: "2.0".into(),
                filename: "app-2.0.pkg".into(),
                depends: vec!["liba".into(), "libc".into()],
                ..Default::default()
            },
            PackageDesc {
                name: "liba".into(),
                version: "1.0".into(),
                filename: "liba-1.0.pkg".into(),
                depends: vec!["libb".into()],
                ..Default::default()
            },
            PackageDesc {
                name: "libb".into(),
                version: "1.0".into(),
                filename: "libb-1.0.pkg".into(),
                ..Default::default()
            },
            PackageDesc {
                name: "libc".into(),
                version: "1.0".into(),
                filename: "libc-1.0.pkg".into(),
                ..Default::default()
            },
        ];
        let mut local = std::collections::HashMap::new();
        local.insert("libc".into(), "1.0".into());
        let list = resolve_install_list(&["app".into()], &repos, &local);
        let names: Vec<_> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["app", "liba", "libb"]);
    }

    #[test]
    fn bridge_protocol_roundtrip() {
        let req = bridge::BridgeRequest::ClipSet {
            text: "hello".into(),
        };
        let json = serde_json::to_string(&req).unwrap();
        let parsed: bridge::BridgeRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(req, parsed);
    }

    #[test]
    fn bundle_elf_zstd_extraction() {
        use std::io::Write as _;
        use std::time::{SystemTime, UNIX_EPOCH};

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let work = std::env::temp_dir().join(format!("velo_bundle_test_{ts}"));
        let rootfs = work.join("rootfs");
        let bundle_path = work.join("libveloarch_bootstrap.so");
        fs::create_dir_all(&work).unwrap();

        // Build synthetic zstd-compressed tar payload.
        let mut zst_bytes = Vec::new();
        {
            let enc = zstd::stream::write::Encoder::new(&mut zst_bytes, 3).unwrap();
            let mut builder = tar::Builder::new(enc);
            let data = b"hello built-in arch\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "etc/velo-test", &data[..])
                .unwrap();
            let enc = builder.into_inner().unwrap();
            enc.finish().unwrap();
        }

        // Prefix fake ELF stub bytes + payload + 32-byte VELOBOOT footer.
        let fake_stub = b"\x7fELFsynthetic-aarch64-stub-padding";
        let mut f = fs::File::create(&bundle_path).unwrap();
        f.write_all(fake_stub).unwrap();
        f.write_all(&zst_bytes).unwrap();
        f.write_all(bootstrap::BUNDLE_FOOTER_MAGIC).unwrap();
        f.write_all(&(fake_stub.len() as u64).to_le_bytes()).unwrap();
        f.write_all(&(zst_bytes.len() as u64).to_le_bytes()).unwrap();
        f.write_all(&1u64.to_le_bytes()).unwrap();
        f.flush().unwrap();
        drop(f);

        bootstrap::extract_bundle_archive(&bundle_path, &rootfs).unwrap();
        let extracted = fs::read_to_string(rootfs.join("etc/velo-test")).unwrap();
        assert_eq!(extracted, "hello built-in arch\n");

        let _ = fs::remove_dir_all(&work);
    }
}
