use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use velo_config::{load_or_create, save, ConfigWatcher, VeloConfig, MAX_FONT_SIZE, MIN_FONT_SIZE};
use velo_pty::{PtyLaunchConfig, PtySession};
use velo_render::{PaneSnapshot, VeloRenderer};
use velo_term::{url_at_col, DividerRect, PaneLayout, Selection, SplitDir, TermEvent, TermState};

const DIVIDER_PX: f32 = 3.0;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiEvent {
    ClipboardSet { text: String },
    TitleChanged { tab_id: u64, title: String },
    TabExited { tab_id: u64 },
    TabsChanged { tab_ids: Vec<u64>, active_tab_id: u64 },
    AllTabsClosed,
    SelectionChanged {
        active: bool,
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        cell_w: f32,
        cell_h: f32,
    },
    Bell,
    OpenUrl { url: String },
    BridgeClipGet { req_id: u64 },
    RenderError { message: String },
}

pub struct Pane {
    pub id: u64,
    pub term: Arc<Mutex<TermState>>,
    pub selection: Selection,
    pub pty: PtySession,
    pub cols: u16,
    pub rows: u16,
}

pub struct Tab {
    pub id: u64,
    pub layout: PaneLayout,
    pub panes: HashMap<u64, Pane>,
    pub active_pane_id: u64,
    pub title: String,
}

pub struct SharedState {
    pub config: VeloConfig,
    pub config_watcher: ConfigWatcher,
    pub tabs: HashMap<u64, Tab>,
    pub tab_order: Vec<u64>,
    pub active_tab_id: u64,
    pub viewport_w: u32,
    pub viewport_h: u32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub dirty: bool,
    pub metrics_dirty: bool,
    pub pending_clip_gets: HashMap<u64, Sender<Option<String>>>,
}

fn emit_selection_changed_for(st: &SharedState, events_q: &Arc<Mutex<VecDeque<UiEvent>>>) {
    let cw = st.cell_w.max(4.0);
    let ch = st.cell_h.max(8.0);
    let Some(tab) = st.tabs.get(&st.active_tab_id) else {
        push_event(
            events_q,
            UiEvent::SelectionChanged {
                active: false,
                start_x: 0.0,
                start_y: 0.0,
                end_x: 0.0,
                end_y: 0.0,
                cell_w: cw,
                cell_h: ch,
            },
        );
        return;
    };
    let Some(pane) = tab.panes.get(&tab.active_pane_id) else {
        push_event(
            events_q,
            UiEvent::SelectionChanged {
                active: false,
                start_x: 0.0,
                start_y: 0.0,
                end_x: 0.0,
                end_y: 0.0,
                cell_w: cw,
                cell_h: ch,
            },
        );
        return;
    };
    let Some((s, e)) = pane.selection.normalized() else {
        push_event(
            events_q,
            UiEvent::SelectionChanged {
                active: false,
                start_x: 0.0,
                start_y: 0.0,
                end_x: 0.0,
                end_y: 0.0,
                cell_w: cw,
                cell_h: ch,
            },
        );
        return;
    };
    let (rects, _) = tab
        .layout
        .compute_rects(st.viewport_w as f32, st.viewport_h as f32, DIVIDER_PX);
    let Some((_, rect)) = rects.iter().find(|(id, _)| *id == tab.active_pane_id) else {
        return;
    };
    let (top_abs, rows) = {
        let t = pane.term.lock().unwrap();
        (t.grid.view_to_abs_row(0), t.grid.rows())
    };
    let row_to_y = |abs_row: usize| -> f32 {
        let rel = abs_row as isize - top_abs as isize;
        let clamped = rel.clamp(0, rows.saturating_sub(1) as isize) as f32;
        rect.y + clamped * ch
    };
    let start_x = (rect.x + s.col as f32 * cw).clamp(rect.x, (rect.x + rect.w - cw).max(rect.x));
    let end_x = (rect.x + e.col as f32 * cw).clamp(rect.x, (rect.x + rect.w - cw).max(rect.x));
    let start_y = row_to_y(s.abs_row);
    let end_y = row_to_y(e.abs_row);

    push_event(
        events_q,
        UiEvent::SelectionChanged {
            active: true,
            start_x,
            start_y,
            end_x,
            end_y,
            cell_w: cw,
            cell_h: ch,
        },
    );
}

fn push_event(events_q: &Arc<Mutex<VecDeque<UiEvent>>>, ev: UiEvent) {
    if let Ok(mut q) = events_q.lock() {
        if q.len() > 256 {
            q.pop_front();
        }
        q.push_back(ev);
    }
}

impl SharedState {
    pub fn notify_tabs_changed(&self, events_q: &Arc<Mutex<VecDeque<UiEvent>>>) {
        push_event(
            events_q,
            UiEvent::TabsChanged {
                tab_ids: self.tab_order.clone(),
                active_tab_id: self.active_tab_id,
            },
        );
    }

    pub fn relayout_active_tab(&mut self) {
        let vw = self.viewport_w as f32;
        let vh = self.viewport_h as f32;
        let cw = self.cell_w.max(4.0);
        let ch = self.cell_h.max(8.0);
        if vw <= 1.0 || vh <= 1.0 {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(&self.active_tab_id) {
            let (rects, _) = tab.layout.compute_rects(vw, vh, DIVIDER_PX);
            for (pane_id, rect) in rects {
                if let Some(pane) = tab.panes.get_mut(&pane_id) {
                    let cols = ((rect.w / cw).floor() as usize).max(10) as u16;
                    let rows = ((rect.h / ch).floor() as usize).max(3) as u16;
                    if cols != pane.cols || rows != pane.rows {
                        pane.cols = cols;
                        pane.rows = rows;
                        if let Ok(mut term) = pane.term.lock() {
                            term.grid.resize(cols as usize, rows as usize);
                        }
                        pane.pty.resize(cols, rows);
                    }
                }
            }
        }
    }
}

enum RenderCmd {
    AttachSurface {
        window: *mut c_void,
        width: u32,
        height: u32,
    },
    ResizeSurface {
        width: u32,
        height: u32,
    },
    DetachSurface {
        seq: u64,
    },
    Shutdown,
}

unsafe impl Send for RenderCmd {}

extern "C" {
    fn ANativeWindow_release(window: *mut c_void);
}

pub struct VeloEngine {
    pub files_dir: PathBuf,
    pub native_lib_dir: PathBuf,
    pub state: Arc<(Mutex<SharedState>, Condvar)>,
    events_q: Arc<Mutex<VecDeque<UiEvent>>>,
    next_id: AtomicU64,
    next_detach_seq: AtomicU64,
    detach_ack: Arc<(Mutex<u64>, Condvar)>,
    running: Arc<AtomicBool>,
    render_cmds: Arc<Mutex<VecDeque<RenderCmd>>>,
    render_thread: Option<JoinHandle<()>>,
    bridge_thread: Option<JoinHandle<()>>,
}

impl VeloEngine {
    pub fn new(
        files_dir: String,
        native_lib_dir: String,
        bundled_font: Vec<u8>,
        density: f32,
    ) -> Self {
        let files_path = PathBuf::from(&files_dir);
        let config_path = files_path.join("config.toml");
        let _ = fs::create_dir_all(files_path.join("run"));
        let config = load_or_create(&config_path);
        let config_watcher = ConfigWatcher::new(config_path);
        let density = density.max(1.0);

        let shared = Arc::new((
            Mutex::new(SharedState {
                config: config.clone(),
                config_watcher,
                tabs: HashMap::new(),
                tab_order: Vec::new(),
                active_tab_id: 0,
                viewport_w: 1,
                viewport_h: 1,
                cell_w: (config.font_size * density * 0.6).ceil(),
                cell_h: (config.font_size * density * config.line_height).ceil(),
                dirty: true,
                metrics_dirty: true,
                pending_clip_gets: HashMap::new(),
            }),
            Condvar::new(),
        ));

        let events_q = Arc::new(Mutex::new(VecDeque::new()));
        let detach_ack = Arc::new((Mutex::new(0u64), Condvar::new()));
        let running = Arc::new(AtomicBool::new(true));
        let render_cmds = Arc::new(Mutex::new(VecDeque::new()));

        let r_state = Arc::clone(&shared);
        let r_events = Arc::clone(&events_q);
        let r_detach_ack = Arc::clone(&detach_ack);
        let r_running = Arc::clone(&running);
        let r_cmds = Arc::clone(&render_cmds);
        let r_config = config.clone();
        let render_thread = thread::Builder::new()
            .name("velo-render".into())
            .spawn(move || {
                render_loop(
                    r_state,
                    r_events,
                    r_detach_ack,
                    r_running,
                    r_cmds,
                    bundled_font,
                    density,
                    r_config,
                );
            })
            .ok();

        let b_state = Arc::clone(&shared);
        let b_events = Arc::clone(&events_q);
        let b_running = Arc::clone(&running);
        let sock_path = files_path.join("run/bridge.sock");
        let bridge_thread = thread::Builder::new()
            .name("velo-bridge".into())
            .spawn(move || {
                bridge_socket_loop(sock_path, b_state, b_events, b_running);
            })
            .ok();

        Self {
            files_dir: files_path,
            native_lib_dir: PathBuf::from(native_lib_dir),
            state: shared,
            events_q,
            next_id: AtomicU64::new(1),
            next_detach_seq: AtomicU64::new(1),
            detach_ack,
            running,
            render_cmds,
            render_thread,
            bridge_thread,
        }
    }

    fn push_render_cmd(&self, cmd: RenderCmd) {
        if let Ok(mut q) = self.render_cmds.lock() {
            q.push_back(cmd);
        }
        let (_, cv) = &*self.state;
        cv.notify_all();
    }

    pub fn attach_surface(&self, window: *mut c_void, width: u32, height: u32) {
        self.push_render_cmd(RenderCmd::AttachSurface {
            window,
            width: width.max(1),
            height: height.max(1),
        });
    }

    pub fn resize_surface(&self, width: u32, height: u32) {
        self.push_render_cmd(RenderCmd::ResizeSurface {
            width: width.max(1),
            height: height.max(1),
        });
    }

    pub fn detach_surface(&self) {
        let seq = self.next_detach_seq.fetch_add(1, Ordering::Relaxed);
        self.push_render_cmd(RenderCmd::DetachSurface { seq });
        // Wait with a bounded timeout for render_loop to drop wgpu::Surface before ANativeWindow becomes invalid.
        let (lock, cv) = &*self.detach_ack;
        let deadline = Instant::now() + Duration::from_millis(150);
        if let Ok(mut ack) = lock.lock() {
            while *ack < seq {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (next_ack, res) = cv
                    .wait_timeout(ack, deadline - now)
                    .unwrap_or_else(|e| e.into_inner());
                ack = next_ack;
                if res.timed_out() {
                    break;
                }
            }
        }
    }

    fn spawn_pane(&self, tab_id: u64, cols: u16, rows: u16, dns_csv: &str) -> Result<Pane, String> {
        let pane_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (scrollback, shell) = {
            let st = self.state.0.lock().unwrap();
            (st.config.scrollback_lines, st.config.shell.clone())
        };
        let term = Arc::new(Mutex::new(TermState::new(
            cols as usize,
            rows as usize,
            scrollback,
        )));

        let enter_bin = self
            .native_lib_dir
            .join("libveloarch_enter.so")
            .to_string_lossy()
            .to_string();
        let pkg_bin = self
            .native_lib_dir
            .join("libveloarch_pkg.so")
            .to_string_lossy()
            .to_string();
        let rootfs = self.files_dir.join("rootfs").to_string_lossy().to_string();
        let files_dir = self.files_dir.to_string_lossy().to_string();

        let launch_cfg = PtyLaunchConfig {
            enter_bin,
            rootfs,
            files_dir,
            pkg_bin,
            dns_csv: dns_csv.to_string(),
            shell,
            cols,
            rows,
        };

        let term_cb = Arc::clone(&term);
        let state_cb = Arc::clone(&self.state);
        let events_cb = Arc::clone(&self.events_q);

        let on_output: Arc<dyn Fn(&[u8]) + Send + Sync> = Arc::new(move |bytes: &[u8]| {
            let events = {
                let mut t = term_cb.lock().unwrap();
                let (_, evs) = t.feed(bytes);
                evs
            };
            for ev in events {
                match ev {
                    TermEvent::ClipboardSet(text) => {
                        push_event(&events_cb, UiEvent::ClipboardSet { text });
                    }
                    TermEvent::TitleChanged(title) => {
                        if let Ok(mut st) = state_cb.0.lock() {
                            if let Some(tab) = st.tabs.get_mut(&tab_id) {
                                tab.title = title.clone();
                            }
                        }
                        push_event(&events_cb, UiEvent::TitleChanged { tab_id, title });
                    }
                    TermEvent::Bell => push_event(&events_cb, UiEvent::Bell),
                    TermEvent::HyperlinkChanged(_) => {}
                }
            }
            let (lock, cv) = &*state_cb;
            if let Ok(mut st) = lock.lock() {
                st.dirty = true;
                cv.notify_all();
            }
        });

        let events_exit = Arc::clone(&self.events_q);
        let state_exit = Arc::clone(&self.state);
        let on_exit: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let (lock, cv) = &*state_exit;
            let (removed_pane, removed_tab) = {
                let mut st = lock.lock().unwrap();
                let mut rp: Option<Pane> = None;
                let mut rt: Option<Tab> = None;
                let mut close_whole_tab = false;
                if let Some(tab) = st.tabs.get_mut(&tab_id) {
                    if tab.panes.contains_key(&pane_id) {
                        if tab.panes.len() <= 1 {
                            close_whole_tab = true;
                        } else if tab.layout.close_pane(pane_id) {
                            rp = tab.panes.remove(&pane_id);
                            if tab.active_pane_id == pane_id {
                                tab.active_pane_id = tab.layout.pane_ids().first().copied().unwrap_or(0);
                            }
                        }
                    }
                }
                if close_whole_tab {
                    rt = st.tabs.remove(&tab_id);
                    st.tab_order.retain(|&id| id != tab_id);
                    if st.active_tab_id == tab_id {
                        st.active_tab_id = st.tab_order.last().copied().unwrap_or(0);
                    }
                    push_event(&events_exit, UiEvent::TabExited { tab_id });
                    st.notify_tabs_changed(&events_exit);
                    if st.tab_order.is_empty() {
                        push_event(&events_exit, UiEvent::AllTabsClosed);
                    }
                }
                st.relayout_active_tab();
                emit_selection_changed_for(&st, &events_exit);
                st.dirty = true;
                cv.notify_all();
                (rp, rt)
            };
            drop(removed_pane);
            drop(removed_tab);
        });

        let pty = PtySession::spawn(&launch_cfg, on_output, on_exit)
            .map_err(|e| format!("pty spawn failed: {e}"))?;

        Ok(Pane {
            id: pane_id,
            term,
            selection: Selection::default(),
            pty,
            cols,
            rows,
        })
    }

    pub fn create_tab(&self, dns_csv: &str) -> Result<u64, String> {
        let tab_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (cols, rows) = {
            let st = self.state.0.lock().unwrap();
            let c = ((st.viewport_w as f32 / st.cell_w.max(4.0)).floor() as usize).max(20) as u16;
            let r = ((st.viewport_h as f32 / st.cell_h.max(8.0)).floor() as usize).max(10) as u16;
            (c, r)
        };
        let pane = self.spawn_pane(tab_id, cols, rows, dns_csv)?;
        let pane_id = pane.id;
        let mut panes = HashMap::new();
        panes.insert(pane_id, pane);
        let tab = Tab {
            id: tab_id,
            layout: PaneLayout::single(pane_id),
            panes,
            active_pane_id: pane_id,
            title: format!("Arch {tab_id}"),
        };

        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            st.tabs.insert(tab_id, tab);
            st.tab_order.push(tab_id);
            st.active_tab_id = tab_id;
            st.relayout_active_tab();
            st.notify_tabs_changed(&self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
        Ok(tab_id)
    }

    pub fn close_tab(&self, tab_id: u64) {
        let (lock, cv) = &*self.state;
        let removed = {
            let mut st = lock.lock().unwrap();
            let tab = st.tabs.remove(&tab_id);
            st.tab_order.retain(|&id| id != tab_id);
            if st.active_tab_id == tab_id {
                st.active_tab_id = st.tab_order.last().copied().unwrap_or(0);
            }
            st.relayout_active_tab();
            st.notify_tabs_changed(&self.events_q);
            if st.tab_order.is_empty() {
                push_event(&self.events_q, UiEvent::AllTabsClosed);
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
            tab
        };
        drop(removed);
    }

    pub fn select_tab(&self, tab_id: u64) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            if st.tabs.contains_key(&tab_id) {
                st.active_tab_id = tab_id;
                st.relayout_active_tab();
                st.notify_tabs_changed(&self.events_q);
                st.dirty = true;
                cv.notify_all();
            }
        }
    }

    pub fn split_active_pane(&self, vertical: bool, dns_csv: &str) -> Result<u64, String> {
        let (tab_id, target_pane) = {
            let st = self.state.0.lock().unwrap();
            let Some(tab) = st.tabs.get(&st.active_tab_id) else {
                return Err("no active tab".into());
            };
            (tab.id, tab.active_pane_id)
        };
        let pane = self.spawn_pane(tab_id, 40, 12, dns_csv)?;
        let new_id = pane.id;
        let dir = if vertical {
            SplitDir::Vertical
        } else {
            SplitDir::Horizontal
        };

        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            if let Some(tab) = st.tabs.get_mut(&tab_id) {
                if tab.layout.split_pane(target_pane, new_id, dir) {
                    tab.panes.insert(new_id, pane);
                    tab.active_pane_id = new_id;
                }
            }
            st.relayout_active_tab();
            st.dirty = true;
            cv.notify_all();
        }
        Ok(new_id)
    }

    pub fn close_active_pane(&self) {
        let (lock, cv) = &*self.state;
        let (removed_pane, removed_tab) = {
            let mut st = lock.lock().unwrap();
            let active_tab = st.active_tab_id;
            let mut removed = None;
            let mut removed_t = None;
            let mut close_whole_tab = false;
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                let target = tab.active_pane_id;
                if tab.panes.len() <= 1 {
                    close_whole_tab = true;
                } else if tab.layout.close_pane(target) {
                    removed = tab.panes.remove(&target);
                    if let Some(next_id) = tab.layout.pane_ids().first().copied() {
                        tab.active_pane_id = next_id;
                    }
                }
            }
            if close_whole_tab {
                removed_t = st.tabs.remove(&active_tab);
                st.tab_order.retain(|&id| id != active_tab);
                st.active_tab_id = st.tab_order.last().copied().unwrap_or(0);
                st.notify_tabs_changed(&self.events_q);
                if st.tab_order.is_empty() {
                    push_event(&self.events_q, UiEvent::AllTabsClosed);
                }
            }
            st.relayout_active_tab();
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
            (removed, removed_t)
        };
        drop(removed_pane);
        drop(removed_tab);
    }

    pub fn focus_pane_at(&self, x: f32, y: f32) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let vw = st.viewport_w as f32;
            let vh = st.viewport_h as f32;
            let active_tab = st.active_tab_id;
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                if let Some(pid) = tab.layout.pane_at(vw, vh, DIVIDER_PX, x, y) {
                    if tab.active_pane_id != pid {
                        tab.active_pane_id = pid;
                        st.dirty = true;
                        cv.notify_all();
                    }
                }
            }
        }
    }

    pub fn send_bytes(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let st = self.state.0.lock().unwrap();
        if let Some(tab) = st.tabs.get(&st.active_tab_id) {
            if let Some(pane) = tab.panes.get(&tab.active_pane_id) {
                if let Ok(mut t) = pane.term.lock() {
                    t.grid.reset_viewport();
                }
                let _ = pane.pty.write_input(data);
            }
        }
    }

    pub fn paste_text(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let st = self.state.0.lock().unwrap();
        if let Some(tab) = st.tabs.get(&st.active_tab_id) {
            if let Some(pane) = tab.panes.get(&tab.active_pane_id) {
                let bracketed = {
                    let mut t = pane.term.lock().unwrap();
                    t.grid.reset_viewport();
                    t.grid.bracketed_paste
                };
                if bracketed {
                    let mut wrapped = Vec::with_capacity(text.len() + 12);
                    wrapped.extend_from_slice(b"\x1b[200~");
                    wrapped.extend_from_slice(text.as_bytes());
                    wrapped.extend_from_slice(b"\x1b[201~");
                    let _ = pane.pty.write_input(&wrapped);
                } else {
                    let _ = pane.pty.write_input(text.as_bytes());
                }
            }
        }
    }

    pub fn scroll(&self, delta_lines: i32) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let active_tab = st.active_tab_id;
            if let Some(tab) = st.tabs.get(&active_tab) {
                if let Some(pane) = tab.panes.get(&tab.active_pane_id) {
                    if let Ok(mut t) = pane.term.lock() {
                        t.grid.scroll_viewport(delta_lines as isize);
                    }
                }
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn zoom_font(&self, scale_factor: f32) -> f32 {
        let (lock, cv) = &*self.state;
        let cfg_to_save = {
            let mut st = lock.lock().unwrap();
            let next = (st.config.font_size * scale_factor).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
            if (next - st.config.font_size).abs() >= 0.2 {
                st.config.font_size = next;
                st.metrics_dirty = true;
                st.dirty = true;
                cv.notify_all();
                Some(st.config.clone())
            } else {
                None
            }
        };
        if let Some(cfg) = cfg_to_save {
            let font_size = cfg.font_size;
            let cfg_path = self.files_dir.join("config.toml");
            thread::spawn(move || {
                let _ = save(&cfg_path, &cfg);
            });
            font_size
        } else {
            lock.lock().unwrap().config.font_size
        }
    }

    fn coords_to_grid(&self, x: f32, y: f32) -> Option<(u64, usize, usize)> {
        let st = self.state.0.lock().unwrap();
        let tab = st.tabs.get(&st.active_tab_id)?;
        let (rects, _) = tab
            .layout
            .compute_rects(st.viewport_w as f32, st.viewport_h as f32, DIVIDER_PX);
        let (pid, rect) = rects.into_iter().find(|(_, r)| r.contains(x, y))?;
        let col = ((x - rect.x) / st.cell_w.max(4.0)).floor().max(0.0) as usize;
        let row = ((y - rect.y) / st.cell_h.max(8.0)).floor().max(0.0) as usize;
        Some((pid, col, row))
    }

    pub fn selection_start(&self, x: f32, y: f32) {
        let Some((pid, col, row)) = self.coords_to_grid(x, y) else {
            return;
        };
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let active_tab = st.active_tab_id;
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                tab.active_pane_id = pid;
                if let Some(pane) = tab.panes.get_mut(&pid) {
                    let t = pane.term.lock().unwrap();
                    let abs_row = t.grid.view_to_abs_row(row);
                    pane.selection.select_word_at(&t.grid, abs_row, col);
                }
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn selection_update(&self, x: f32, y: f32) {
        self.selection_move_end(x, y);
    }

    pub fn selection_move_start(&self, x: f32, y: f32) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let active_tab = st.active_tab_id;
            let vw = st.viewport_w as f32;
            let vh = st.viewport_h as f32;
            let cw = st.cell_w.max(4.0);
            let ch = st.cell_h.max(8.0);
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                let (rects, _) = tab.layout.compute_rects(vw, vh, DIVIDER_PX);
                let apid = tab.active_pane_id;
                if let Some((_, rect)) = rects.iter().find(|(id, _)| *id == apid) {
                    let col = ((x - rect.x) / cw).floor().max(0.0) as usize;
                    let row = ((y - rect.y) / ch).floor().max(0.0) as usize;
                    if let Some(pane) = tab.panes.get_mut(&apid) {
                        let t = pane.term.lock().unwrap();
                        let cc = col.min(t.grid.cols().saturating_sub(1));
                        let rr = row.min(t.grid.rows().saturating_sub(1));
                        let abs_row = t.grid.view_to_abs_row(rr);
                        pane.selection.set_start(abs_row, cc);
                    }
                }
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn selection_move_end(&self, x: f32, y: f32) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let active_tab = st.active_tab_id;
            let vw = st.viewport_w as f32;
            let vh = st.viewport_h as f32;
            let cw = st.cell_w.max(4.0);
            let ch = st.cell_h.max(8.0);
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                let (rects, _) = tab.layout.compute_rects(vw, vh, DIVIDER_PX);
                let apid = tab.active_pane_id;
                if let Some((_, rect)) = rects.iter().find(|(id, _)| *id == apid) {
                    let col = ((x - rect.x) / cw).floor().max(0.0) as usize;
                    let row = ((y - rect.y) / ch).floor().max(0.0) as usize;
                    if let Some(pane) = tab.panes.get_mut(&apid) {
                        let t = pane.term.lock().unwrap();
                        let cc = col.min(t.grid.cols().saturating_sub(1));
                        let rr = row.min(t.grid.rows().saturating_sub(1));
                        let abs_row = t.grid.view_to_abs_row(rr);
                        pane.selection.set_end(abs_row, cc);
                    }
                }
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn selection_select_all(&self) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let active_tab = st.active_tab_id;
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                if let Some(pane) = tab.panes.get_mut(&tab.active_pane_id) {
                    let t = pane.term.lock().unwrap();
                    pane.selection.select_all_visible(&t.grid);
                }
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn selection_clear(&self) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let active_tab = st.active_tab_id;
            if let Some(tab) = st.tabs.get_mut(&active_tab) {
                for pane in tab.panes.values_mut() {
                    pane.selection.clear();
                }
            }
            emit_selection_changed_for(&st, &self.events_q);
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn selection_extract_and_clear(&self) -> String {
        let (lock, cv) = &*self.state;
        let mut st = lock.lock().unwrap();
        let active_tab = st.active_tab_id;
        let mut text = String::new();
        if let Some(tab) = st.tabs.get_mut(&active_tab) {
            if let Some(pane) = tab.panes.get_mut(&tab.active_pane_id) {
                if pane.selection.active {
                    let t = pane.term.lock().unwrap();
                    text = pane.selection.extract_text(&t.grid);
                    pane.selection.clear();
                }
            }
        }
        emit_selection_changed_for(&st, &self.events_q);
        st.dirty = true;
        cv.notify_all();
        text
    }

    pub fn tap_url_at(&self, x: f32, y: f32) -> String {
        let Some((pid, col, row)) = self.coords_to_grid(x, y) else {
            return String::new();
        };
        let st = self.state.0.lock().unwrap();
        let Some(tab) = st.tabs.get(&st.active_tab_id) else {
            return String::new();
        };
        let Some(pane) = tab.panes.get(&pid) else {
            return String::new();
        };
        let line = pane.term.lock().unwrap().grid.row_to_string(row);
        url_at_col(&line, col).unwrap_or_default()
    }

    pub fn reload_config(&self) {
        let (lock, cv) = &*self.state;
        if let Ok(mut st) = lock.lock() {
            let cfg = st.config_watcher.force_reload();
            st.config = cfg;
            st.metrics_dirty = true;
            st.dirty = true;
            cv.notify_all();
        }
    }

    pub fn deliver_clip_get(&self, req_id: u64, text: Option<String>) {
        if let Ok(mut st) = self.state.0.lock() {
            if let Some(tx) = st.pending_clip_gets.remove(&req_id) {
                let _ = tx.send(text);
            }
        }
    }

    /// Locks ONLY the dedicated `events_q` mutex — never contends with rendering or PTY I/O.
    pub fn poll_events_json(&self) -> String {
        let events: Vec<UiEvent> = match self.events_q.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => return "[]".to_string(),
        };
        if events.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&events).unwrap_or_else(|_| "[]".to_string())
        }
    }

    pub fn tab_count(&self) -> usize {
        self.state.0.lock().unwrap().tab_order.len()
    }
}

impl Drop for VeloEngine {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        self.push_render_cmd(RenderCmd::Shutdown);
        if let Some(h) = self.render_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.bridge_thread.take() {
            let _ = h.join();
        }
        if let Ok(mut st) = self.state.0.lock() {
            st.tabs.clear();
        }
    }
}

fn render_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    events_q: Arc<Mutex<VecDeque<UiEvent>>>,
    detach_ack: Arc<(Mutex<u64>, Condvar)>,
    running: Arc<AtomicBool>,
    cmds: Arc<Mutex<VecDeque<RenderCmd>>>,
    bundled_font: Vec<u8>,
    density: f32,
    init_config: VeloConfig,
) {
    let mut renderer = VeloRenderer::new(bundled_font, density, &init_config);
    let mut owned_window: *mut c_void = std::ptr::null_mut();
    let mut last_cfg_poll = Instant::now();
    let mut last_frame = Instant::now() - Duration::from_secs(1);

    let (lock, cv) = &*shared;

    // Seed initial cell metrics.
    {
        let m = renderer.metrics();
        if let Ok(mut st) = lock.lock() {
            st.cell_w = m.cell_w;
            st.cell_h = m.cell_h;
            st.metrics_dirty = false;
        }
    }

    while running.load(Ordering::Acquire) {
        // 1. Drain all queued surface commands, collapsing consecutive ResizeSurface events.
        let mut pending_resize: Option<(u32, u32)> = None;
        let drained: Vec<RenderCmd> = cmds
            .lock()
            .ok()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();

        for cmd in drained {
            match cmd {
                RenderCmd::AttachSurface {
                    window,
                    width,
                    height,
                } => {
                    pending_resize = None;
                    renderer.detach_surface();
                    if !owned_window.is_null() {
                        unsafe { ANativeWindow_release(owned_window) };
                        owned_window = std::ptr::null_mut();
                    }
                    let fps = lock.lock().map(|s| s.config.fps_cap).unwrap_or(120);
                    let res = unsafe { renderer.attach_surface(window, width, height, fps) };
                    match res {
                        Ok(()) => {
                            owned_window = window;
                            if let Ok(mut st) = lock.lock() {
                                st.viewport_w = width;
                                st.viewport_h = height;
                                st.relayout_active_tab();
                                st.dirty = true;
                            }
                        }
                        Err(e) => {
                            unsafe { ANativeWindow_release(window) };
                            push_event(&events_q, UiEvent::RenderError { message: e });
                        }
                    }
                }
                RenderCmd::ResizeSurface { width, height } => {
                    pending_resize = Some((width, height));
                }
                RenderCmd::DetachSurface { seq } => {
                    pending_resize = None;
                    renderer.detach_surface();
                    if !owned_window.is_null() {
                        unsafe { ANativeWindow_release(owned_window) };
                        owned_window = std::ptr::null_mut();
                    }
                    if let Ok(mut ack) = detach_ack.0.lock() {
                        if seq > *ack {
                            *ack = seq;
                        }
                        detach_ack.1.notify_all();
                    }
                }
                RenderCmd::Shutdown => {
                    renderer.detach_surface();
                    if !owned_window.is_null() {
                        unsafe { ANativeWindow_release(owned_window) };
                    }
                    return;
                }
            }
        }

        if let Some((width, height)) = pending_resize {
            let fps = lock.lock().map(|s| s.config.fps_cap).unwrap_or(120);
            renderer.resize_surface(width, height, fps);
            if let Ok(mut st) = lock.lock() {
                st.viewport_w = width;
                st.viewport_h = height;
                st.relayout_active_tab();
                st.dirty = true;
            }
        }

        // 2. Poll config.toml hot-reload every ~500ms.
        if last_cfg_poll.elapsed() >= Duration::from_millis(500) {
            last_cfg_poll = Instant::now();
            if let Ok(mut st) = lock.lock() {
                if let Some(next_cfg) = st.config_watcher.poll() {
                    st.config = next_cfg;
                    st.metrics_dirty = true;
                    st.dirty = true;
                }
            }
        }

        // 3. Wait until dirty or metrics need recompute (never holding lock during wait!).
        let (needs_metrics, fps_cap) = {
            let st = lock.lock().unwrap();
            if !st.dirty && !st.metrics_dirty {
                let _ = cv
                    .wait_timeout(st, Duration::from_millis(120))
                    .unwrap_or_else(|e| e.into_inner());
                continue;
            }
            if !renderer.has_surface() {
                let _ = cv.wait_timeout(st, Duration::from_millis(80));
                continue;
            }
            (st.metrics_dirty, st.config.fps_cap.max(30))
        };

        // 4. Recompute font metrics completely lock-free if needed.
        if needs_metrics {
            let cfg_snap = lock.lock().unwrap().config.clone();
            renderer.recompute_metrics(&cfg_snap);
            let m = renderer.metrics();
            if let Ok(mut st) = lock.lock() {
                st.cell_w = m.cell_w;
                st.cell_h = m.cell_h;
                st.metrics_dirty = false;
                st.relayout_active_tab();
                st.dirty = true;
            }
        }

        let min_frame = Duration::from_micros((1_000_000 / fps_cap as u64).max(4000));
        let elapsed = last_frame.elapsed();
        if elapsed < min_frame {
            thread::sleep(min_frame - elapsed);
        }

        // 5. Capture owned snapshots under lock (~0.05ms), DROP LOCK, then render on GPU lock-free!
        let (snapshots, dividers, cfg) = {
            let mut st = lock.lock().unwrap();
            st.dirty = false;
            let cfg = st.config.clone();
            let vw = st.viewport_w as f32;
            let vh = st.viewport_h as f32;
            let active_tab_id = st.active_tab_id;
            let mut snaps: Vec<PaneSnapshot> = Vec::new();
            let mut divs: Vec<DividerRect> = Vec::new();

            if let Some(tab) = st.tabs.get(&active_tab_id) {
                let (rects, d) = tab.layout.compute_rects(vw, vh, DIVIDER_PX);
                divs = d;
                for (pid, rect) in rects {
                    if let Some(pane) = tab.panes.get(&pid) {
                        if let Ok(term) = pane.term.lock() {
                            snaps.push(PaneSnapshot::from_term(
                                pid,
                                rect,
                                &term,
                                pane.selection,
                                pid == tab.active_pane_id,
                            ));
                        }
                    }
                }
            }
            (snaps, divs, cfg)
        };

        let palette = cfg.palette();
        let needs_retry = renderer
            .render_frame(&snapshots, &dividers, palette, &cfg)
            .unwrap_or(false);

        if needs_retry {
            if let Ok(mut st) = lock.lock() {
                st.dirty = true;
            }
        }
        last_frame = Instant::now();
    }

    renderer.detach_surface();
    if !owned_window.is_null() {
        unsafe { ANativeWindow_release(owned_window) };
    }
}

fn bridge_socket_loop(
    sock_path: PathBuf,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    events_q: Arc<Mutex<VecDeque<UiEvent>>>,
    running: Arc<AtomicBool>,
) {
    let _ = fs::remove_file(&sock_path);
    let Ok(listener) = UnixListener::bind(&sock_path) else {
        return;
    };
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o666));
    let _ = listener.set_nonblocking(true);
    let next_req = Arc::new(AtomicU64::new(1));

    while running.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let st = Arc::clone(&shared);
                let ev = Arc::clone(&events_q);
                let nr = Arc::clone(&next_req);
                thread::spawn(move || handle_bridge_client(stream, st, ev, nr));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let _ = fs::remove_file(&sock_path);
}

fn handle_bridge_client(
    mut stream: UnixStream,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    events_q: Arc<Mutex<VecDeque<UiEvent>>>,
    next_req: Arc<AtomicU64>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        let _ = writeln!(stream, r#"{{"ok":false,"error":"invalid json"}}"#);
        return;
    };

    let op = val.get("op").and_then(|v| v.as_str()).unwrap_or("");
    let resp = match op {
        "clip_set" => {
            let text = val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            push_event(&events_q, UiEvent::ClipboardSet { text });
            r#"{"ok":true}"#.to_string()
        }
        "open_url" => {
            let url = val
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !url.is_empty() {
                push_event(&events_q, UiEvent::OpenUrl { url });
            }
            r#"{"ok":true}"#.to_string()
        }
        "clip_get" => {
            let req_id = next_req.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = mpsc::channel();
            if let Ok(mut st) = shared.0.lock() {
                st.pending_clip_gets.insert(req_id, tx);
            }
            push_event(&events_q, UiEvent::BridgeClipGet { req_id });
            match rx.recv_timeout(Duration::from_secs(3)) {
                Ok(Some(text)) => serde_json::json!({ "ok": true, "text": text }).to_string(),
                Ok(None) => serde_json::json!({ "ok": true, "text": "" }).to_string(),
                Err(_) => {
                    if let Ok(mut st) = shared.0.lock() {
                        st.pending_clip_gets.remove(&req_id);
                    }
                    r#"{"ok":false,"error":"clipboard timeout"}"#.to_string()
                }
            }
        }
        _ => r#"{"ok":false,"error":"unknown op"}"#.to_string(),
    };

    let _ = writeln!(stream, "{resp}");
    let _ = stream.flush();
}
