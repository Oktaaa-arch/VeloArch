use std::ffi::CString;
use std::io;
use std::os::unix::io::RawFd;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;

pub struct PtyLaunchConfig {
    pub enter_bin: String,
    pub rootfs: String,
    pub files_dir: String,
    pub pkg_bin: String,
    pub dns_csv: String,
    pub shell: String,
    pub cols: u16,
    pub rows: u16,
}

pub struct PtySession {
    master_fd: RawFd,
    write_tx: Option<Sender<Vec<u8>>>,
    child_pid: libc::pid_t,
    alive: Arc<AtomicBool>,
}

/// Probes `su --help` once to detect KernelSU flags (`-W` / `--no-wrapper` and `-M` / `--mount-master`).
fn detect_su_flags(su_bin: &str) -> (bool, bool) {
    static SU_FLAGS: OnceLock<(bool, bool)> = OnceLock::new();
    *SU_FLAGS.get_or_init(|| {
        let Ok(out) = Command::new(su_bin).arg("--help").output() else {
            return (false, false);
        };
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        let has_no_wrapper = text.contains("--no-wrapper");
        let has_mount_master = text.contains("--mount-master");
        (has_no_wrapper, has_mount_master)
    })
}

impl PtySession {
    pub fn spawn(
        cfg: &PtyLaunchConfig,
        on_output: Arc<dyn Fn(&[u8]) + Send + Sync>,
        on_exit: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        let ws = libc::winsize {
            ws_row: cfg.rows.max(1),
            ws_col: cfg.cols.max(2),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };

        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &ws,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }

        let su_bin = find_su_binary();
        let (has_no_wrapper, has_mount_master) = detect_su_flags(su_bin);
        let enter_cmd = format!(
            "{} --rootfs {} --files-dir {} --pkg-bin {} --dns {} --shell {}",
            shell_quote(&cfg.enter_bin),
            shell_quote(&cfg.rootfs),
            shell_quote(&cfg.files_dir),
            shell_quote(&cfg.pkg_bin),
            shell_quote(&cfg.dns_csv),
            shell_quote(&cfg.shell),
        );

        let c_su = CString::new(su_bin).expect("su path");
        let c_flag_m = CString::new("-M").unwrap();
        let c_flag_w = CString::new("-W").unwrap();
        let c_flag = CString::new("-c").expect("-c");
        let c_cmd = CString::new(enter_cmd).map_err(|_| {
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            io::Error::new(io::ErrorKind::InvalidInput, "command contains null byte")
        })?;
        let env_term = CString::new("TERM=xterm-256color").unwrap();
        let env_color = CString::new("COLORTERM=truecolor").unwrap();
        let env_lang = CString::new("LANG=C.UTF-8").unwrap();
        let env_path = CString::new("PATH=/system/bin:/system/xbin:/sbin:/debug_ramdisk").unwrap();

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            let err = io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(err);
        }

        if pid == 0 {
            unsafe {
                libc::close(master);
                libc::setsid();
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                let mut argv: Vec<*const libc::c_char> = Vec::with_capacity(6);
                argv.push(c_su.as_ptr());
                if has_mount_master {
                    argv.push(c_flag_m.as_ptr());
                }
                if has_no_wrapper {
                    // KernelSU `-W` bypasses the fd wrapper so real openpty slave reaches ttyname/bash.
                    argv.push(c_flag_w.as_ptr());
                }
                argv.push(c_flag.as_ptr());
                argv.push(c_cmd.as_ptr());
                argv.push(std::ptr::null());

                let envp = [
                    env_term.as_ptr(),
                    env_color.as_ptr(),
                    env_lang.as_ptr(),
                    env_path.as_ptr(),
                    std::ptr::null(),
                ];
                libc::execve(c_su.as_ptr(), argv.as_ptr(), envp.as_ptr());
                libc::execvp(c_su.as_ptr(), argv.as_ptr());
                libc::_exit(127);
            }
        }

        unsafe {
            libc::close(slave);
        }

        let alive = Arc::new(AtomicBool::new(true));

        let (write_tx, write_rx) = mpsc::channel::<Vec<u8>>();
        let alive_writer = Arc::clone(&alive);
        thread::Builder::new()
            .name("velo-pty-writer".to_string())
            .spawn(move || {
                while let Ok(chunk) = write_rx.recv() {
                    if !alive_writer.load(Ordering::Acquire) {
                        break;
                    }
                    let mut written = 0;
                    while written < chunk.len() {
                        let n = unsafe {
                            libc::write(
                                master,
                                chunk[written..].as_ptr() as *const libc::c_void,
                                chunk.len() - written,
                            )
                        };
                        if n > 0 {
                            written += n as usize;
                        } else if n < 0 {
                            let err = io::Error::last_os_error();
                            if err.kind() == io::ErrorKind::Interrupted {
                                continue;
                            }
                            return;
                        } else {
                            return;
                        }
                    }
                }
            })?;

        let alive_reader = Arc::clone(&alive);
        thread::Builder::new()
            .name("velo-pty-reader".to_string())
            .spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let n = unsafe {
                        libc::read(master, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                    };
                    if n > 0 {
                        on_output(&buf[..n as usize]);
                    } else if n == 0 {
                        break;
                    } else {
                        let err = io::Error::last_os_error();
                        if err.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                }
                alive_reader.store(false, Ordering::Release);
                on_exit();
            })?;

        Ok(Self {
            master_fd: master,
            write_tx: Some(write_tx),
            child_pid: pid,
            alive,
        })
    }

    pub fn write_input(&self, data: &[u8]) -> io::Result<()> {
        if data.is_empty() || !self.is_alive() {
            return Ok(());
        }
        if let Some(ref tx) = self.write_tx {
            let _ = tx.send(data.to_vec());
        }
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let ws = libc::winsize {
            ws_row: rows.max(1),
            ws_col: cols.max(2),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.master_fd, libc::TIOCSWINSZ as _, &ws);
            if self.child_pid > 0 {
                libc::kill(-self.child_pid, libc::SIGWINCH);
            }
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn child_pid(&self) -> libc::pid_t {
        self.child_pid
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        let _ = self.write_tx.take();
        unsafe {
            if self.child_pid > 0 {
                libc::kill(self.child_pid, libc::SIGHUP);
                libc::kill(-self.child_pid, libc::SIGHUP);
            }
            libc::close(self.master_fd);
            if self.child_pid > 0 {
                let mut status = 0;
                libc::waitpid(self.child_pid, &mut status, libc::WNOHANG);
            }
        }
    }
}

fn find_su_binary() -> &'static str {
    for candidate in ["/system/bin/su", "/debug_ramdisk/su", "/sbin/su", "/system/xbin/su"] {
        if Path::new(candidate).exists() {
            return candidate;
        }
    }
    "su"
}

fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}
