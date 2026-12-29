use std::collections::HashSet;
use std::env;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

const DEFAULT_ROOTFS: &str = "/data/data/com.veloarch.terminal/files/rootfs";
const DEFAULT_FILES_DIR: &str = "/data/data/com.veloarch.terminal/files";
const DEFAULT_SHELL: &str = "/bin/bash";

struct Args {
    rootfs: PathBuf,
    files_dir: PathBuf,
    pkg_bin: Option<PathBuf>,
    dns: String,
    shell: String,
    exec_cmd: Option<String>,
    unmount: bool,
}

fn print_help() {
    println!(
        "velo-enter - VeloArch root namespace & chroot launcher\n\
         \n\
         USAGE:\n\
           velo-enter [OPTIONS]\n\
         \n\
         OPTIONS:\n\
           --rootfs <path>     Arch Linux ARM rootfs directory\n\
           --files-dir <path>  App files directory for lock/config/bridge socket\n\
           --pkg-bin <path>    Path to libveloarch_pkg.so to bind at /usr/local/bin/velo-pkg\n\
           --dns <csv>         Comma-separated DNS nameserver IPs\n\
           --shell <path>      Shell binary inside chroot (default: /bin/bash)\n\
           --exec <cmd>        Run command via /bin/sh -c inside chroot instead of login shell\n\
           --unmount           Lazy-unmount active bind mounts under rootfs and exit\n\
           -h, --help          Show this help message"
    );
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args {
        rootfs: PathBuf::from(DEFAULT_ROOTFS),
        files_dir: PathBuf::from(DEFAULT_FILES_DIR),
        pkg_bin: None,
        dns: "1.1.1.1,8.8.8.8".to_string(),
        shell: DEFAULT_SHELL.to_string(),
        exec_cmd: None,
        unmount: false,
    };

    let mut it = env::args().skip(1);
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(None);
            }
            "--unmount" => args.unmount = true,
            "--rootfs" => args.rootfs = PathBuf::from(it.next().ok_or("missing --rootfs value")?),
            "--files-dir" => {
                args.files_dir = PathBuf::from(it.next().ok_or("missing --files-dir value")?)
            }
            "--pkg-bin" => {
                let v = it.next().ok_or("missing --pkg-bin value")?;
                if !v.is_empty() {
                    args.pkg_bin = Some(PathBuf::from(v));
                }
            }
            "--dns" => args.dns = it.next().ok_or("missing --dns value")?,
            "--shell" => args.shell = it.next().ok_or("missing --shell value")?,
            "--exec" => args.exec_cmd = Some(it.next().ok_or("missing --exec value")?),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Some(args))
}

fn normalize_twin_path(p: &str) -> Option<String> {
    if let Some(rest) = p.strip_prefix("/data/data/") {
        Some(format!("/data/user/0/{rest}"))
    } else if let Some(rest) = p.strip_prefix("/data/user/0/") {
        Some(format!("/data/data/{rest}"))
    } else {
        None
    }
}

fn read_mounted_targets() -> HashSet<String> {
    let mut set = HashSet::new();
    let content = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    for line in content.lines() {
        let parts: Vec<&str> = line.split(' ').collect();
        if parts.len() > 4 {
            let unescaped = parts[4].replace("\\040", " ");
            if let Some(twin) = normalize_twin_path(&unescaped) {
                set.insert(twin);
            }
            set.insert(unescaped);
        }
    }
    set
}

fn do_mount(
    source: &str,
    target: &Path,
    fstype: Option<&str>,
    flags: libc::c_ulong,
    data: Option<&str>,
) -> io::Result<()> {
    let c_src = CString::new(source).unwrap();
    let c_tgt = CString::new(target.to_string_lossy().as_bytes()).unwrap();
    let c_fs = fstype.map(|s| CString::new(s).unwrap());
    let c_data = data.map(|s| CString::new(s).unwrap());
    let rc = unsafe {
        libc::mount(
            c_src.as_ptr(),
            c_tgt.as_ptr(),
            c_fs.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            flags,
            c_data
                .as_ref()
                .map_or(std::ptr::null(), |c| c.as_ptr() as *const libc::c_void),
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn ensure_mount(
    mounted: &mut HashSet<String>,
    source: &str,
    target: &Path,
    fstype: Option<&str>,
    flags: libc::c_ulong,
    data: Option<&str>,
) {
    let key = target.to_string_lossy().to_string();
    if mounted.contains(&key) {
        return;
    }
    let _ = fs::create_dir_all(target);
    match do_mount(source, target, fstype, flags, data) {
        Ok(()) => {
            if let Some(twin) = normalize_twin_path(&key) {
                mounted.insert(twin);
            }
            mounted.insert(key);
        }
        Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {
            if let Some(twin) = normalize_twin_path(&key) {
                mounted.insert(twin);
            }
            mounted.insert(key);
        }
        Err(e) => {
            eprintln!("[velo-enter] warn: mount {source} -> {} failed: {e}", target.display());
        }
    }
}

fn ensure_file_bind(mounted: &mut HashSet<String>, source: &Path, target: &Path) {
    if !source.exists() {
        return;
    }
    let key = target.to_string_lossy().to_string();
    if mounted.contains(&key) {
        return;
    }
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if !target.exists() {
        let _ = File::create(target);
    }
    match do_mount(
        &source.to_string_lossy(),
        target,
        None,
        libc::MS_BIND,
        None,
    ) {
        Ok(()) => {
            if let Some(twin) = normalize_twin_path(&key) {
                mounted.insert(twin);
            }
            mounted.insert(key);
        }
        Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {
            if let Some(twin) = normalize_twin_path(&key) {
                mounted.insert(twin);
            }
            mounted.insert(key);
        }
        Err(e) => {
            eprintln!(
                "[velo-enter] warn: bind {} -> {} failed: {e}",
                source.display(),
                target.display()
            );
        }
    }
}

fn write_exec_shim(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            eprintln!("[velo-enter] warn: mkdir {} failed: {e}", parent.display());
            return;
        }
    }
    let current = fs::read_to_string(path).unwrap_or_default();
    if current != body {
        if let Err(e) = fs::write(path, body) {
            eprintln!("[velo-enter] warn: write {} failed: {e}", path.display());
            return;
        }
    }
    if let Err(e) = fs::set_permissions(path, fs::Permissions::from_mode(0o755)) {
        eprintln!("[velo-enter] warn: chmod {} failed: {e}", path.display());
    }
}

fn sync_hosts_file(rootfs: &Path) {
    let hosts_path = rootfs.join("etc/hosts");
    let mut buf = [0u8; 256];
    let hostname = unsafe {
        if libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) == 0 {
            let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..len]).trim().to_string()
        } else {
            String::new()
        }
    };
    let current = fs::read_to_string(&hosts_path).unwrap_or_default();
    let mut out = if current.trim().is_empty() {
        "127.0.0.1 localhost\n::1 localhost\n".to_string()
    } else {
        current
    };
    if !hostname.is_empty()
        && hostname != "localhost"
        && !out.lines().any(|line| {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            trimmed.split_whitespace().skip(1).any(|tok| tok == hostname)
        })
    {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("127.0.0.1 {hostname}\n"));
    }
    let _ = fs::write(&hosts_path, out);
}

fn sync_resolv_conf(rootfs: &Path, dns_csv: &str) {
    let resolv = rootfs.join("etc/resolv.conf");
    if let Some(parent) = resolv.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // Remove dangling symlink commonly shipped in Arch rootfs tarballs.
    if let Ok(meta) = fs::symlink_metadata(&resolv) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(&resolv);
        }
    }
    let mut out = String::new();
    for ip in dns_csv.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        out.push_str("nameserver ");
        out.push_str(ip);
        out.push('\n');
    }
    if out.is_empty() {
        out.push_str("nameserver 1.1.1.1\nnameserver 8.8.8.8\n");
    }
    let _ = fs::write(&resolv, out);
}

fn patch_pacman_conf(rootfs: &Path) {
    let path = rootfs.join("etc/pacman.conf");
    let Ok(content) = fs::read_to_string(&path) else {
        return;
    };
    let mut changed = false;
    let mut has_disable_sandbox = false;
    let mut lines: Vec<String> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed == "DisableSandbox" {
            has_disable_sandbox = true;
            lines.push(line.to_string());
        } else if trimmed == "#DisableSandbox" {
            has_disable_sandbox = true;
            changed = true;
            lines.push("DisableSandbox".to_string());
        } else if trimmed == "CheckSpace" {
            // Android chroot mountinfo does not expose `/` to libalpm's CheckSpace check.
            changed = true;
            lines.push("#CheckSpace".to_string());
        } else if trimmed.starts_with("#ParallelDownloads") {
            changed = true;
            lines.push("ParallelDownloads = 8".to_string());
        } else {
            lines.push(line.to_string());
        }
    }
    if !has_disable_sandbox {
        let mut inserted = false;
        let mut with_sandbox = Vec::with_capacity(lines.len() + 1);
        for line in lines {
            with_sandbox.push(line.clone());
            if !inserted && line.trim() == "[options]" {
                with_sandbox.push("DisableSandbox".to_string());
                inserted = true;
                changed = true;
            }
        }
        lines = with_sandbox;
    }
    if changed {
        let _ = fs::write(&path, lines.join("\n") + "\n");
    }
}

fn unmount_all(rootfs: &Path) {
    let prefix = rootfs.to_string_lossy().to_string();
    let mut targets: Vec<String> = read_mounted_targets()
        .into_iter()
        .filter(|t| t.starts_with(&prefix) && t != &prefix)
        .collect();
    // Unmount deepest paths first.
    targets.sort_by(|a, b| b.len().cmp(&a.len()));
    for target in targets {
        let c_tgt = CString::new(target.as_str()).unwrap();
        let rc = unsafe { libc::umount2(c_tgt.as_ptr(), libc::MNT_DETACH) };
        if rc == 0 {
            println!("unmounted: {target}");
        } else {
            eprintln!("warn: umount2 {target}: {}", io::Error::last_os_error());
        }
    }
}

const DOTFILES_MARKER: &str = "# >>> VELOARCH OKTA DOTFILES >>>";
const DOTFILES_END_MARKER: &str = "# <<< VELOARCH OKTA DOTFILES <<<";

const OKTA_BASHRC_SNIPPET: &str = r#"# >>> VELOARCH OKTA DOTFILES >>>
# Synced with Idris's Termux theme (Ayu Dark Slate + okta 2-line pill prompt)
export EDITOR="nano"
export VISUAL="nano"
export HISTSIZE=10000
export HISTFILESIZE=20000
export HISTFILE="$HOME/.bash_history"

export LS_COLORS='di=1;38;5;111:ln=38;5;117:ex=1;38;5;150:*.sh=38;5;204:*.bash=38;5;204:*.zsh=38;5;204:*.fish=38;5;204:*.py=38;5;204:*.rb=38;5;204:*.pl=38;5;204:*.js=38;5;204:*.ts=38;5;204:*.php=38;5;204:*.lua=38;5;204:*.zip=1;38;5;210:*.tar=1;38;5;210:*.gz=1;38;5;210:*.xz=1;38;5;210:*.bz2=1;38;5;210:*.7z=1;38;5;210:*.rar=1;38;5;210:*.tgz=1;38;5;210:*.deb=1;38;5;210:*.apk=1;38;5;210:*.png=38;5;180:*.jpg=38;5;180:*.jpeg=38;5;180:*.gif=38;5;180:*.svg=38;5;180:*.webp=38;5;180:*.bmp=38;5;180:*.ico=38;5;180:*.mp4=38;5;176:*.mkv=38;5;176:*.mp3=38;5;176:*.wav=38;5;176:*.flac=38;5;176:*.ogg=38;5;176:*.avi=38;5;176:*.mov=38;5;176:*.md=38;5;146:*.txt=38;5;146:*.pdf=38;5;146:*.doc=38;5;146:*.docx=38;5;146:*.odt=38;5;146:*.csv=38;5;146:*.json=38;5;146:*.log=38;5;146'

export FZF_DEFAULT_OPTS="--height 65% --layout=reverse --border=rounded --info=inline --prompt='❯ ' --pointer='▶' --marker='✓' --color=bg+:#1f2937,fg+:#ffffff,hl:#39bae6,hl+:#f29718,info:#c2d94c,prompt:#ff7733,pointer:#4cbf99,marker:#ff5f87,spinner:#4cbf99,border:#39bae6,header:#c084fc"

# Navigation & basic aliases
alias ..='cd ..'
alias ...='cd ../..'
alias home='cd "$HOME"'
alias download='cd /mnt/sdcard/Download'
alias c='clear'
alias q='exit'
alias reload='source ~/.bashrc'

# Modern listing (eza/bat auto-fallback)
if command -v eza >/dev/null 2>&1; then
    alias ls='eza --icons'
    alias ll='eza -la --icons --git'
    alias la='eza -a --icons'
    alias l='eza -la --icons'
else
    alias ls='ls --color=auto'
    alias ll='ls -alF --color=auto'
    alias la='ls -A --color=auto'
    alias l='ls -CF --color=auto'
fi
if command -v bat >/dev/null 2>&1; then
    alias cat='bat --paging=never'
fi

# Arch + VeloArch accelerated package aliases
alias update='velo-pkg upgrade'
alias i='velo-pkg install'
alias r='pacman -Rns'
alias search='pacman -Ss'
alias clean='pacman -Sc'
alias sync='velo-pkg sync'
alias mirrors='velo-pkg mirror-bench'

# Git aliases
alias gs='git status'
alias ga='git add'
alias gc='git commit -m'
alias gp='git push'
alias gl='git log --oneline --decorate -20'
alias gcl='git clone'
alias gd='git diff'

# Helpers
backup() {
    [ -z "${1:-}" ] && { echo "Usage: backup <file_or_dir>"; return 1; }
    local stamp
    stamp="$(date +%Y%m%d%H%M%S)"
    cp -a -- "$1" "${1}_backup_${stamp}" && echo "Backup created: ${1}_backup_${stamp}"
}
extract() {
    [ -z "${1:-}" ] && { echo "Usage: extract <archive>"; return 1; }
    [ ! -f "$1" ] && { echo "$1 is not a valid file"; return 1; }
    case "$1" in
        *.tar.bz2|*.tbz2) tar xjf "$1" ;;
        *.tar.gz|*.tgz)   tar xzf "$1" ;;
        *.tar.xz)         tar xJf "$1" ;;
        *.tar.zst)        tar --zstd -xf "$1" ;;
        *.tar)            tar xf "$1" ;;
        *.zip)            unzip "$1" ;;
        *.7z)             7z x "$1" ;;
        *) echo "Cannot extract $1 - unknown format"; return 1 ;;
    esac
}
mkcd() {
    [ -z "${1:-}" ] && { echo "Usage: mkcd <dir>"; return 1; }
    mkdir -p -- "$1" && cd -- "$1"
}

# Pure-bash port of the OKTA 2-line Nerd Font pill prompt
__okta_git_seg() {
    local dir="$PWD" git_dir="" branch="" dirty=""
    while [ "$dir" != "/" ] && [ -n "$dir" ]; do
        if [ -e "$dir/.git" ]; then
            git_dir="$dir/.git"
            break
        fi
        dir="${dir%/*}"
        [ -z "$dir" ] && dir="/"
    done
    [ -z "$git_dir" ] && return
    branch="$(command git symbolic-ref --short -q HEAD 2>/dev/null || command git rev-parse --short -q HEAD 2>/dev/null)"
    [ -z "$branch" ] && return
    if ! command git diff-index --quiet HEAD -- 2>/dev/null; then
        dirty=" \[\e[38;5;214m\]●"
    fi
    printf '%s' "\[\e[38;5;238m\]─\[\e[38;5;236m\]\[\e[48;5;236;1;38;5;177m\]  ${branch}${dirty} \[\e[0m\e[38;5;236m\]\[\e[0m\]"
}

__okta_prompt() {
    local ec=$?
    local git_seg venv_seg="" err_seg="" arrow
    git_seg="$(__okta_git_seg)"
    if [ -n "${VIRTUAL_ENV:-}" ]; then
        venv_seg="\[\e[38;5;238m\]─\[\e[38;5;236m\]\[\e[48;5;236;38;5;114m\]  ${VIRTUAL_ENV##*/} \[\e[0m\e[38;5;236m\]\[\e[0m\]"
    fi
    if [ "$ec" -eq 0 ]; then
        arrow="\[\e[1;38;5;48m\]❯\[\e[0m\] "
    else
        arrow="\[\e[1;38;5;203m\]❯\[\e[0m\] "
        err_seg="\[\e[38;5;238m\]─\[\e[38;5;236m\]\[\e[48;5;236;1;38;5;203m\] ✘ ${ec} \[\e[0m\e[38;5;236m\]\[\e[0m\]"
    fi
    PS1="\[\e[38;5;238m\]╭─\[\e[38;5;39m\]\[\e[48;5;39;1;38;5;232m\] 󰣇 okta \[\e[0m\e[38;5;39m\]\[\e[38;5;238m\]─\[\e[38;5;237m\]\[\e[48;5;237;1;38;5;87m\]  \w \[\e[0m\e[38;5;237m\]${git_seg}${venv_seg}${err_seg}\n\[\e[38;5;238m\]╰─${arrow}"
}
case ";${PROMPT_COMMAND:-};" in
    *";__okta_prompt;"*) ;;
    *) PROMPT_COMMAND="__okta_prompt${PROMPT_COMMAND:+;${PROMPT_COMMAND}}" ;;
esac
# <<< VELOARCH OKTA DOTFILES <<<
"#;

const OKTA_ZSHRC_SEED: &str = r#"# >>> VELOARCH OKTA DOTFILES >>>
setopt PROMPT_SUBST
setopt HIST_IGNORE_DUPS HIST_IGNORE_SPACE SHARE_HISTORY APPEND_HISTORY
export HISTSIZE=10000
export SAVEHIST=10000
export HISTFILE="$HOME/.zsh_history"
export EDITOR="nano"
export VISUAL="nano"
export LS_COLORS='di=1;38;5;111:ln=38;5;117:ex=1;38;5;150:*.sh=38;5;204:*.bash=38;5;204:*.zsh=38;5;204:*.fish=38;5;204:*.py=38;5;204:*.rb=38;5;204:*.pl=38;5;204:*.js=38;5;204:*.ts=38;5;204:*.php=38;5;204:*.lua=38;5;204:*.zip=1;38;5;210:*.tar=1;38;5;210:*.gz=1;38;5;210:*.xz=1;38;5;210:*.bz2=1;38;5;210:*.7z=1;38;5;210:*.rar=1;38;5;210:*.tgz=1;38;5;210:*.deb=1;38;5;210:*.apk=1;38;5;210:*.png=38;5;180:*.jpg=38;5;180:*.jpeg=38;5;180:*.gif=38;5;180:*.svg=38;5;180:*.webp=38;5;180:*.bmp=38;5;180:*.ico=38;5;180:*.mp4=38;5;176:*.mkv=38;5;176:*.mp3=38;5;176:*.wav=38;5;176:*.flac=38;5;176:*.ogg=38;5;176:*.avi=38;5;176:*.mov=38;5;176:*.md=38;5;146:*.txt=38;5;146:*.pdf=38;5;146:*.doc=38;5;146:*.docx=38;5;146:*.odt=38;5;146:*.csv=38;5;146:*.json=38;5;146:*.log=38;5;146'
export FZF_DEFAULT_OPTS="--height 65% --layout=reverse --border=rounded --info=inline --prompt='❯ ' --pointer='▶' --marker='✓' --color=bg+:#1f2937,fg+:#ffffff,hl:#39bae6,hl+:#f29718,info:#c2d94c,prompt:#ff7733,pointer:#4cbf99,marker:#ff5f87,spinner:#4cbf99,border:#39bae6,header:#c084fc"

alias ..='cd ..'
alias ...='cd ../..'
alias home='cd "$HOME"'
alias download='cd /mnt/sdcard/Download'
alias c='clear'
alias q='exit'
alias reload='source ~/.zshrc'
alias update='velo-pkg upgrade'
alias i='velo-pkg install'
alias r='pacman -Rns'
alias search='pacman -Ss'
alias clean='pacman -Sc'
alias sync='velo-pkg sync'
alias mirrors='velo-pkg mirror-bench'
alias gs='git status'
alias ga='git add'
alias gc='git commit -m'
alias gp='git push'
alias gl='git log --oneline --decorate -20'
alias gcl='git clone'
alias gd='git diff'
if command -v eza >/dev/null 2>&1; then
    alias ls='eza --icons'
    alias ll='eza -la --icons --git'
    alias la='eza -a --icons'
    alias l='eza -la --icons'
else
    alias ls='ls --color=auto'
    alias ll='ls -alF --color=auto'
    alias la='ls -A --color=auto'
    alias l='ls -CF --color=auto'
fi
command -v bat >/dev/null 2>&1 && alias cat='bat --paging=never'

__okta_preexec() { __okta_cmd_start=$EPOCHSECONDS; }
__okta_git_segment() {
    local dir="$PWD" git_dir=""
    while [[ "$dir" != "/" && -n "$dir" ]]; do
        if [[ -e "$dir/.git" ]]; then git_dir="$dir/.git"; break; fi
        dir="${dir:h}"
    done
    [[ -z "$git_dir" ]] && return
    local branch="" dirty=""
    branch=$(command git symbolic-ref --short -q HEAD 2>/dev/null || command git rev-parse --short -q HEAD 2>/dev/null)
    [[ -z "$branch" ]] && return
    if ! command git diff-index --quiet HEAD -- 2>/dev/null; then dirty=" %F{214}●%f"; fi
    printf '%%F{238}─%%f%%F{236}%%K{236}%%B%%F{177}  %s%s %%b%%k%%F{236}%%f' "$branch" "$dirty"
}
__okta_precmd() {
    local last_status=$? elapsed=""
    if [[ -n "${__okta_cmd_start:-}" ]]; then
        local diff=$(( EPOCHSECONDS - __okta_cmd_start ))
        unset __okta_cmd_start
        (( diff >= 2 )) && elapsed="%F{244}${diff}s %f"
    fi
    [[ -n "${__okta_prompt_ready:-}" ]] && print "" || __okta_prompt_ready=1
    local git_seg="$(__okta_git_segment)"
    local venv_seg=""
    [[ -n "${VIRTUAL_ENV:-}" ]] && venv_seg="%F{238}─%f%F{236}%K{236}%F{114}  ${VIRTUAL_ENV:t} %k%F{236}%f"
    local arrow_color status_rprompt
    if (( last_status == 0 )); then
        arrow_color="%F{48}"
        status_rprompt="${elapsed}%F{240}%*%f"
    else
        arrow_color="%F{203}"
        status_rprompt="${elapsed}%B%F{203}✘ ${last_status}%b %F{240}%*%f"
    fi
    PROMPT="%F{238}╭─%f%F{39}%K{39}%B%F{232} 󰣇 okta %b%k%F{39}%f%F{238}─%f%F{237}%K{237}%B%F{87}  %3~ %b%k%F{237}%f${git_seg}${venv_seg}
%F{238}╰─%f%B${arrow_color}❯%b%f "
    RPROMPT="${status_rprompt}"
}
zmodload zsh/datetime 2>/dev/null
autoload -Uz add-zsh-hook
add-zsh-hook preexec __okta_preexec
add-zsh-hook precmd __okta_precmd
# <<< VELOARCH OKTA DOTFILES <<<
"#;

fn seed_dotfiles(rootfs: &Path) {
    let root_home = rootfs.join("root");
    let _ = fs::create_dir_all(&root_home);

    let bashrc = root_home.join(".bashrc");
    let cur_bash = fs::read_to_string(&bashrc).unwrap_or_default();
    let snippet_trimmed = OKTA_BASHRC_SNIPPET.trim_end();
    if let (Some(start), Some(end_rel)) = (
        cur_bash.find(DOTFILES_MARKER),
        cur_bash
            .find(DOTFILES_MARKER)
            .and_then(|s| cur_bash[s..].find(DOTFILES_END_MARKER)),
    ) {
        let end = start + end_rel + DOTFILES_END_MARKER.len();
        if &cur_bash[start..end] != snippet_trimmed {
            let mut next = String::with_capacity(cur_bash.len() + snippet_trimmed.len());
            next.push_str(&cur_bash[..start]);
            next.push_str(snippet_trimmed);
            next.push_str(&cur_bash[end..]);
            let _ = fs::write(&bashrc, next);
        }
    } else if !cur_bash.contains(DOTFILES_MARKER) {
        let mut next = cur_bash;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push('\n');
        next.push_str(OKTA_BASHRC_SNIPPET);
        let _ = fs::write(&bashrc, next);
    }

    let bash_profile = root_home.join(".bash_profile");
    let cur_prof = fs::read_to_string(&bash_profile).unwrap_or_default();
    if !cur_prof.contains(".bashrc") {
        let mut next = cur_prof;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str("[ -f \"$HOME/.bashrc\" ] && . \"$HOME/.bashrc\"\n");
        let _ = fs::write(&bash_profile, next);
    }

    let zshrc = root_home.join(".zshrc");
    if !zshrc.exists() {
        let _ = fs::write(&zshrc, OKTA_ZSHRC_SEED);
    }
}

fn run(args: Args) -> Result<(), String> {
    let rootfs = fs::canonicalize(&args.rootfs).unwrap_or_else(|_| args.rootfs.clone());
    if args.unmount {
        unmount_all(&rootfs);
        return Ok(());
    }

    if !rootfs.exists() {
        return Err(format!("rootfs not found: {}", rootfs.display()));
    }

    let _ = fs::create_dir_all(&args.files_dir);
    let _ = fs::create_dir_all(args.files_dir.join("run"));
    let lock_path = args.files_dir.join(".mount.lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("open lock {}: {e}", lock_path.display()))?;

    unsafe {
        if libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX) != 0 {
            return Err(format!("flock failed: {}", io::Error::last_os_error()));
        }
    }

    let mut mounted = read_mounted_targets();
    ensure_mount(&mut mounted, "proc", &rootfs.join("proc"), Some("proc"), 0, None);
    ensure_mount(
        &mut mounted,
        "/sys",
        &rootfs.join("sys"),
        None,
        libc::MS_BIND | libc::MS_REC,
        None,
    );
    ensure_mount(
        &mut mounted,
        "/dev",
        &rootfs.join("dev"),
        None,
        libc::MS_BIND,
        None,
    );
    ensure_mount(
        &mut mounted,
        "/dev/pts",
        &rootfs.join("dev/pts"),
        None,
        libc::MS_BIND,
        None,
    );
    ensure_mount(
        &mut mounted,
        "tmpfs",
        &rootfs.join("dev/shm"),
        Some("tmpfs"),
        0,
        Some("mode=1777"),
    );
    ensure_mount(
        &mut mounted,
        "tmpfs",
        &rootfs.join("tmp"),
        Some("tmpfs"),
        0,
        Some("mode=1777"),
    );

    let sdcard_src = if Path::new("/storage/emulated/0").exists() {
        "/storage/emulated/0"
    } else {
        "/sdcard"
    };
    ensure_mount(
        &mut mounted,
        sdcard_src,
        &rootfs.join("mnt/sdcard"),
        None,
        libc::MS_BIND,
        None,
    );

    ensure_mount(
        &mut mounted,
        &args.files_dir.join("run").to_string_lossy(),
        &rootfs.join("run/veloarch"),
        None,
        libc::MS_BIND,
        None,
    );

    let cfg_src = args.files_dir.join("config.toml");
    ensure_file_bind(&mut mounted, &cfg_src, &rootfs.join("etc/veloarch/config.toml"));

    if let Some(ref pkg_bin) = args.pkg_bin {
        ensure_file_bind(
            &mut mounted,
            pkg_bin,
            &rootfs.join("usr/local/bin/velo-pkg"),
        );
    }

    write_exec_shim(
        &rootfs.join("usr/local/bin/velo-clip"),
        "#!/bin/sh\nexec /usr/local/bin/velo-pkg bridge-clip \"$@\"\n",
    );
    write_exec_shim(
        &rootfs.join("usr/local/bin/velo-open"),
        "#!/bin/sh\nexec /usr/local/bin/velo-pkg bridge-open \"$@\"\n",
    );
    let real_sudo = rootfs.join("usr/bin/sudo");
    let shim_sudo = rootfs.join("usr/local/bin/sudo");
    if real_sudo.is_file() {
        if shim_sudo.exists() {
            let _ = fs::remove_file(&shim_sudo);
        }
    } else {
        write_exec_shim(
            &shim_sudo,
            r#"#!/bin/sh
if [ -x /usr/bin/sudo ]; then
    exec /usr/bin/sudo "$@"
fi
want_shell=0
no_cmd_ok=0
while [ $# -gt 0 ]; do
    case "$1" in
        -i|-s|--login|--shell)
            want_shell=1; shift ;;
        -v|-k|-K|--validate|--reset-timestamp|--remove-timestamp)
            no_cmd_ok=1; shift ;;
        -E|-H|-n|-S|-b|-A|-P|--preserve-env|--set-home|--non-interactive|--stdin|--background)
            shift ;;
        -u|-g|-C|-D|-p|-r|-t|-T|-U|--user|--group|--chdir|--prompt)
            shift; [ $# -gt 0 ] && shift ;;
        --)
            shift; break ;;
        -*)
            shift ;;
        *)
            break ;;
    esac
done
if [ $# -eq 0 ]; then
    if [ "$want_shell" -eq 1 ]; then
        exec "${SHELL:-/bin/bash}" -l
    fi
    if [ "$no_cmd_ok" -eq 1 ]; then
        exit 0
    fi
    echo "usage: sudo [options] command [args...]" >&2
    exit 1
fi
exec /usr/bin/env "$@"
"#,
        );
    }

    sync_resolv_conf(&rootfs, &args.dns);
    sync_hosts_file(&rootfs);
    patch_pacman_conf(&rootfs);
    seed_dotfiles(&rootfs);

    unsafe {
        libc::flock(lock_file.as_raw_fd(), libc::LOCK_UN);
    }
    drop(lock_file);

    let c_root = CString::new(rootfs.to_string_lossy().as_bytes()).unwrap();
    let c_home = CString::new("/root").unwrap();
    unsafe {
        if libc::chroot(c_root.as_ptr()) != 0 {
            return Err(format!("chroot failed: {}", io::Error::last_os_error()));
        }
        if libc::chdir(c_home.as_ptr()) != 0 {
            let _ = libc::chdir(CString::new("/").unwrap().as_ptr());
        }
    }

    let env_vars = [
        "HOME=/root",
        "USER=root",
        "LOGNAME=root",
        "TERM=xterm-256color",
        "COLORTERM=truecolor",
        "LANG=C.UTF-8",
        "PATH=/usr/local/sbin:/usr/local/bin:/usr/bin:/usr/sbin:/sbin:/bin",
        "VELOARCH=1",
    ];
    let c_envs: Vec<CString> = env_vars.iter().map(|s| CString::new(*s).unwrap()).collect();
    let mut envp: Vec<*const libc::c_char> = c_envs.iter().map(|s| s.as_ptr()).collect();
    envp.push(std::ptr::null());

    if let Some(cmd) = args.exec_cmd {
        let runner = ["/bin/sh", "/bin/bash"]
            .into_iter()
            .find(|s| Path::new(s).exists())
            .unwrap_or("/bin/sh");
        let c_runner = CString::new(runner).unwrap();
        let c_flag = CString::new("-c").unwrap();
        let c_cmd = CString::new(cmd).map_err(|_| "exec command contains null byte".to_string())?;
        let argv = [c_runner.as_ptr(), c_flag.as_ptr(), c_cmd.as_ptr(), std::ptr::null()];
        unsafe {
            libc::execve(c_runner.as_ptr(), argv.as_ptr(), envp.as_ptr());
            return Err(format!(
                "execve {runner} -c failed: {}",
                io::Error::last_os_error()
            ));
        }
    }

    let chosen_shell = [args.shell.as_str(), "/bin/bash", "/bin/sh"]
        .into_iter()
        .find(|s| Path::new(s).exists())
        .unwrap_or("/bin/sh");

    let c_shell = CString::new(chosen_shell).unwrap();
    let c_arg0 = CString::new(format!("-{}", Path::new(chosen_shell).file_name().unwrap_or_default().to_string_lossy())).unwrap();
    let argv = [c_arg0.as_ptr(), std::ptr::null()];

    unsafe {
        libc::execve(c_shell.as_ptr(), argv.as_ptr(), envp.as_ptr());
        Err(format!(
            "execve {chosen_shell} failed: {}",
            io::Error::last_os_error()
        ))
    }
}

fn main() {
    match parse_args() {
        Ok(Some(args)) => {
            if let Err(e) = run(args) {
                eprintln!("[velo-enter] error: {e}");
                std::process::exit(1);
            }
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("[velo-enter] {e}");
            std::process::exit(2);
        }
    }
}
