use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct PackageDesc {
    pub name: String,
    pub version: String,
    pub filename: String,
    pub sha256: Option<String>,
    pub repo: String,
    pub depends: Vec<String>,
    pub provides: Vec<String>,
    pub csize: u64,
}

/// Parses a pacman `desc` metadata file into a `PackageDesc`.
pub fn parse_desc(content: &str, repo: &str) -> PackageDesc {
    let mut desc = PackageDesc {
        repo: repo.to_string(),
        ..Default::default()
    };
    let mut section = "";
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            section = "";
            continue;
        }
        if line.starts_with('%') && line.ends_with('%') && line.len() > 2 {
            section = line;
            continue;
        }
        match section {
            "%NAME%" => desc.name = line.to_string(),
            "%VERSION%" => desc.version = line.to_string(),
            "%FILENAME%" => desc.filename = line.to_string(),
            "%SHA256SUM%" => desc.sha256 = Some(line.to_string()),
            "%CSIZE%" => desc.csize = line.parse().unwrap_or(0),
            "%DEPENDS%" => desc.depends.push(strip_dep_version(line).to_string()),
            "%PROVIDES%" => desc.provides.push(strip_dep_version(line).to_string()),
            _ => {}
        }
    }
    desc
}

pub fn strip_dep_version(dep: &str) -> &str {
    dep.split(&['=', '<', '>', ':'][..]).next().unwrap_or(dep).trim()
}

pub fn parse_mirrorlist(content: &str) -> Vec<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("Server"))
        .filter_map(|l| l.split_once('=').map(|(_, v)| v.trim().to_string()))
        .collect()
}

pub fn parse_enabled_repos(pacman_conf: &str) -> Vec<String> {
    let mut repos = Vec::new();
    for raw in pacman_conf.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') && line.len() > 2 {
            let name = &line[1..line.len() - 1];
            if name != "options" {
                repos.push(name.to_string());
            }
        }
    }
    repos
}

pub fn expand_mirror_url(template: &str, repo: &str, arch: &str) -> String {
    template
        .replace("$repo", repo)
        .replace("$arch", arch)
        .trim_end_matches('/')
        .to_string()
}

pub fn load_sync_db(sync_dir: &Path, repo: &str) -> Result<Vec<PackageDesc>, String> {
    let db_path = sync_dir.join(format!("{repo}.db"));
    let file = File::open(&db_path).map_err(|e| format!("open {}: {e}", db_path.display()))?;
    let mut buf = Vec::new();
    let mut f = file;
    f.read_to_end(&mut buf)
        .map_err(|e| format!("read {}: {e}", db_path.display()))?;

    let tar_stream: Box<dyn Read> = if buf.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::GzDecoder::new(buf.as_slice()))
    } else if buf.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Box::new(
            zstd::stream::read::Decoder::new(buf.as_slice())
                .map_err(|e| format!("zstd decode {}: {e}", db_path.display()))?,
        )
    } else {
        Box::new(buf.as_slice())
    };

    let mut archive = tar::Archive::new(tar_stream);
    let mut pkgs = Vec::new();
    for entry in archive.entries().map_err(|e| format!("tar {}: {e}", db_path.display()))? {
        let mut entry = entry.map_err(|e| format!("entry {}: {e}", db_path.display()))?;
        let path = entry.path().map_err(|e| e.to_string())?.to_string_lossy().to_string();
        if path.ends_with("/desc") {
            let mut text = String::new();
            if entry.read_to_string(&mut text).is_ok() {
                let d = parse_desc(&text, repo);
                if !d.name.is_empty() && !d.filename.is_empty() {
                    pkgs.push(d);
                }
            }
        }
    }
    Ok(pkgs)
}

pub fn load_local_versions(local_dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir(local_dir) else {
        return map;
    };
    for ent in entries.flatten() {
        let desc_path = ent.path().join("desc");
        if let Ok(content) = fs::read_to_string(desc_path) {
            let d = parse_desc(&content, "local");
            if !d.name.is_empty() && !d.version.is_empty() {
                map.insert(d.name, d.version);
            }
        }
    }
    map
}

/// Resolves target packages and transitive dependencies missing or outdated vs `local`.
pub fn resolve_install_list(
    targets: &[String],
    repos: &[PackageDesc],
    local: &HashMap<String, String>,
) -> Vec<PackageDesc> {
    let mut by_name: HashMap<&str, &PackageDesc> = HashMap::new();
    let mut providers: HashMap<&str, &PackageDesc> = HashMap::new();
    for pkg in repos {
        by_name.entry(pkg.name.as_str()).or_insert(pkg);
        for prov in &pkg.provides {
            providers.entry(prov.as_str()).or_insert(pkg);
        }
    }

    let mut queue: VecDeque<&str> = targets.iter().map(|s| strip_dep_version(s)).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut needed: Vec<PackageDesc> = Vec::new();

    while let Some(name) = queue.pop_front() {
        let Some(pkg) = by_name.get(name).or_else(|| providers.get(name)).copied() else {
            continue;
        };
        if !seen.insert(pkg.name.as_str()) {
            continue;
        }
        let up_to_date = local
            .get(&pkg.name)
            .map(|v| v == &pkg.version)
            .unwrap_or(false);
        if up_to_date {
            continue;
        }
        needed.push(pkg.clone());
        for dep in &pkg.depends {
            if !seen.contains(dep.as_str()) {
                queue.push_back(dep.as_str());
            }
        }
    }
    needed
}

pub fn resolve_upgrade_list(
    repos: &[PackageDesc],
    local: &HashMap<String, String>,
) -> Vec<PackageDesc> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for pkg in repos {
        if let Some(inst_ver) = local.get(&pkg.name) {
            if inst_ver != &pkg.version && seen.insert(pkg.name.as_str()) {
                out.push(pkg.clone());
            }
        }
    }
    out
}
