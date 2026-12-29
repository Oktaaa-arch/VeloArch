use crate::cell::{CellFlags, Color};
use crate::grid::TerminalGrid;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use vte::{Params, Perform};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermEvent {
    TitleChanged(String),
    ClipboardSet(String),
    Bell,
    HyperlinkChanged(Option<String>),
}

pub struct TermState {
    pub grid: TerminalGrid,
    parser: vte::Parser,
    responses: Vec<u8>,
    events: Vec<TermEvent>,
    active_hyperlink: Option<String>,
}

impl TermState {
    pub fn new(cols: usize, rows: usize, max_scrollback: usize) -> Self {
        Self {
            grid: TerminalGrid::new(cols, rows, max_scrollback),
            parser: vte::Parser::new(),
            responses: Vec::new(),
            events: Vec::new(),
            active_hyperlink: None,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> (Vec<u8>, Vec<TermEvent>) {
        // Take parser out temporarily to satisfy Rust's borrow rules against `&mut self`.
        let mut parser = std::mem::take(&mut self.parser);
        for &b in bytes {
            parser.advance(self, b);
        }
        self.parser = parser;
        let resp = std::mem::take(&mut self.responses);
        let evs = std::mem::take(&mut self.events);
        (resp, evs)
    }

    pub fn active_hyperlink(&self) -> Option<&str> {
        self.active_hyperlink.as_deref()
    }

    fn apply_sgr(&mut self, params: &Params) {
        if params.is_empty() {
            self.reset_sgr();
            return;
        }
        let mut iter = params.iter();
        while let Some(sub) = iter.next() {
            let code = sub.first().copied().unwrap_or(0);
            match code {
                0 => self.reset_sgr(),
                1 => self.grid.cursor.flags |= CellFlags::BOLD,
                2 => self.grid.cursor.flags |= CellFlags::DIM,
                3 => self.grid.cursor.flags |= CellFlags::ITALIC,
                4 => self.grid.cursor.flags |= CellFlags::UNDERLINE,
                7 => self.grid.cursor.flags |= CellFlags::INVERSE,
                8 => self.grid.cursor.flags |= CellFlags::HIDDEN,
                9 => self.grid.cursor.flags |= CellFlags::STRIKE,
                22 => self
                    .grid
                    .cursor
                    .flags
                    .remove(CellFlags::BOLD | CellFlags::DIM),
                23 => self.grid.cursor.flags.remove(CellFlags::ITALIC),
                24 => self.grid.cursor.flags.remove(CellFlags::UNDERLINE),
                27 => self.grid.cursor.flags.remove(CellFlags::INVERSE),
                28 => self.grid.cursor.flags.remove(CellFlags::HIDDEN),
                29 => self.grid.cursor.flags.remove(CellFlags::STRIKE),
                30..=37 => self.grid.cursor.fg = Color::Indexed((code - 30) as u8),
                38 => {
                    if let Some(color) = Self::parse_extended_color(sub, &mut iter) {
                        self.grid.cursor.fg = color;
                    }
                }
                39 => self.grid.cursor.fg = Color::DefaultFg,
                40..=47 => self.grid.cursor.bg = Color::Indexed((code - 40) as u8),
                48 => {
                    if let Some(color) = Self::parse_extended_color(sub, &mut iter) {
                        self.grid.cursor.bg = color;
                    }
                }
                49 => self.grid.cursor.bg = Color::DefaultBg,
                90..=97 => self.grid.cursor.fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => self.grid.cursor.bg = Color::Indexed((code - 100 + 8) as u8),
                _ => {}
            }
        }
    }

    fn parse_extended_color<'a>(
        sub: &[u16],
        iter: &mut impl Iterator<Item = &'a [u16]>,
    ) -> Option<Color> {
        // Colon-separated subparameters: 38:5:n or 38:2::r:g:b
        if sub.len() >= 3 && sub[1] == 5 {
            return Some(Color::Indexed(sub[2] as u8));
        }
        if sub.len() >= 5 && sub[1] == 2 {
            let offset = if sub.len() >= 6 { 3 } else { 2 };
            return Some(Color::Rgb(
                sub[offset] as u8,
                sub[offset + 1] as u8,
                sub[offset + 2] as u8,
            ));
        }
        // Semicolon-separated parameters: 38;5;n or 38;2;r;g;b
        let mode = iter.next()?.first().copied()?;
        match mode {
            5 => {
                let idx = iter.next()?.first().copied()?;
                Some(Color::Indexed(idx as u8))
            }
            2 => {
                let r = iter.next()?.first().copied()? as u8;
                let g = iter.next()?.first().copied()? as u8;
                let b = iter.next()?.first().copied()? as u8;
                Some(Color::Rgb(r, g, b))
            }
            _ => None,
        }
    }

    fn reset_sgr(&mut self) {
        self.grid.cursor.fg = Color::DefaultFg;
        self.grid.cursor.bg = Color::DefaultBg;
        self.grid.cursor.flags = CellFlags::empty();
    }

    fn first_param(params: &Params, default: u16) -> u16 {
        params
            .iter()
            .next()
            .and_then(|s| s.first().copied())
            .filter(|&v| v != 0)
            .unwrap_or(default)
    }

    fn param_at(params: &Params, idx: usize, default: u16) -> u16 {
        params
            .iter()
            .nth(idx)
            .and_then(|s| s.first().copied())
            .unwrap_or(default)
    }

    fn set_dec_mode(&mut self, mode: u16, enabled: bool) {
        match mode {
            1 => self.grid.app_cursor_keys = enabled,
            6 => {
                self.grid.origin_mode = enabled;
                self.grid.set_cursor_pos(0, 0);
            }
            7 => self.grid.auto_wrap = enabled,
            25 => self.grid.cursor_visible = enabled,
            47 | 1047 => {
                if enabled {
                    self.grid.enter_alt_screen(false);
                } else {
                    self.grid.leave_alt_screen(false);
                }
            }
            1000 | 1002 | 1003 | 1006 => {
                self.grid.mouse_mode = if enabled { mode } else { 0 };
            }
            1048 => {
                if enabled {
                    self.grid.save_cursor();
                } else {
                    self.grid.restore_cursor();
                }
            }
            1049 => {
                if enabled {
                    self.grid.enter_alt_screen(true);
                } else {
                    self.grid.leave_alt_screen(true);
                }
            }
            2004 => self.grid.bracketed_paste = enabled,
            _ => {}
        }
    }
}

impl Perform for TermState {
    fn print(&mut self, c: char) {
        self.grid.reset_viewport();
        self.grid.put_char(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.events.push(TermEvent::Bell),
            0x08 => self.grid.backspace(),
            0x09 => self.grid.tab(),
            0x0a | 0x0b | 0x0c => self.grid.newline(),
            0x0d => self.grid.carriage_return(),
            _ => {}
        }
    }

    fn hook(&mut self, _params: &Params, _intermediates: &[u8], _ignore: bool, _action: char) {}
    fn put(&mut self, _byte: u8) {}
    fn unhook(&mut self) {}

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.is_empty() {
            return;
        }
        let cmd = std::str::from_utf8(params[0]).unwrap_or("");
        match cmd {
            "0" | "2" => {
                if params.len() >= 2 {
                    let title = String::from_utf8_lossy(params[1]).to_string();
                    self.grid.title = title.clone();
                    self.events.push(TermEvent::TitleChanged(title));
                }
            }
            "52" => {
                // OSC 52 ; <selection> ; <base64-data>
                if params.len() >= 3 && params[2] != b"?" {
                    if let Ok(decoded) = BASE64.decode(params[2]) {
                        let text = String::from_utf8_lossy(&decoded).to_string();
                        self.events.push(TermEvent::ClipboardSet(text));
                    }
                }
            }
            "8" => {
                // OSC 8 ; <params> ; <uri>
                let uri = params
                    .get(2)
                    .map(|b| String::from_utf8_lossy(b).to_string())
                    .filter(|s| !s.is_empty());
                self.active_hyperlink = uri.clone();
                self.events.push(TermEvent::HyperlinkChanged(uri));
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let private = intermediates.first().copied() == Some(b'?');
        match action {
            'A' => {
                let n = Self::first_param(params, 1) as usize;
                let top = if self.grid.origin_mode {
                    self.grid.top_margin
                } else {
                    0
                };
                self.grid.cursor.row = self.grid.cursor.row.saturating_sub(n).max(top);
                self.grid.cursor.pending_wrap = false;
            }
            'B' => {
                let n = Self::first_param(params, 1) as usize;
                let bot = if self.grid.origin_mode {
                    self.grid.bottom_margin
                } else {
                    self.grid.rows() - 1
                };
                self.grid.cursor.row = self.grid.cursor.row.saturating_add(n).min(bot);
                self.grid.cursor.pending_wrap = false;
            }
            'C' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.cursor.col = self
                    .grid
                    .cursor
                    .col
                    .saturating_add(n)
                    .min(self.grid.cols() - 1);
                self.grid.cursor.pending_wrap = false;
            }
            'D' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.cursor.col = self.grid.cursor.col.saturating_sub(n);
                self.grid.cursor.pending_wrap = false;
            }
            'E' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.cursor.row = self
                    .grid
                    .cursor
                    .row
                    .saturating_add(n)
                    .min(self.grid.rows() - 1);
                self.grid.cursor.col = 0;
                self.grid.cursor.pending_wrap = false;
            }
            'F' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.cursor.row = self.grid.cursor.row.saturating_sub(n);
                self.grid.cursor.col = 0;
                self.grid.cursor.pending_wrap = false;
            }
            'G' | '`' => {
                let col = Self::first_param(params, 1).saturating_sub(1) as usize;
                self.grid.cursor.col = col.min(self.grid.cols() - 1);
                self.grid.cursor.pending_wrap = false;
            }
            'H' | 'f' => {
                let row = Self::param_at(params, 0, 1).max(1) - 1;
                let col = Self::param_at(params, 1, 1).max(1) - 1;
                self.grid.set_cursor_pos(row as usize, col as usize);
            }
            'J' => {
                let mode = Self::param_at(params, 0, 0);
                self.grid.erase_in_display(mode);
            }
            'K' => {
                let mode = Self::param_at(params, 0, 0);
                self.grid.erase_in_line(mode);
            }
            'L' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.insert_lines(n);
            }
            'M' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.delete_lines(n);
            }
            'P' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.delete_chars(n);
            }
            '@' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.insert_chars(n);
            }
            'X' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.erase_chars(n);
            }
            'S' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid.scroll_up_region(
                    self.grid.top_margin,
                    self.grid.bottom_margin,
                    n,
                    !self.grid.is_alt_screen() && self.grid.top_margin == 0,
                );
            }
            'T' => {
                let n = Self::first_param(params, 1) as usize;
                self.grid
                    .scroll_down_region(self.grid.top_margin, self.grid.bottom_margin, n);
            }
            'd' => {
                let row = Self::first_param(params, 1).saturating_sub(1) as usize;
                self.grid.cursor.row = row.min(self.grid.rows() - 1);
                self.grid.cursor.pending_wrap = false;
            }
            'm' => self.apply_sgr(params),
            'r' => {
                let top = Self::param_at(params, 0, 1).max(1) - 1;
                let bot = Self::param_at(params, 1, self.grid.rows() as u16).max(1) - 1;
                self.grid.set_scroll_region(top as usize, bot as usize);
            }
            's' if !private => self.grid.save_cursor(),
            'u' if !private => self.grid.restore_cursor(),
            'h' if private => {
                for sub in params.iter() {
                    if let Some(&m) = sub.first() {
                        self.set_dec_mode(m, true);
                    }
                }
            }
            'l' if private => {
                for sub in params.iter() {
                    if let Some(&m) = sub.first() {
                        self.set_dec_mode(m, false);
                    }
                }
            }
            'n' => {
                let code = Self::param_at(params, 0, 0);
                if code == 5 {
                    self.responses.extend_from_slice(b"\x1b[0n");
                } else if code == 6 {
                    let resp = format!(
                        "\x1b[{};{}R",
                        self.grid.cursor.row + 1,
                        self.grid.cursor.col + 1
                    );
                    self.responses.extend_from_slice(resp.as_bytes());
                }
            }
            'c' if !private => {
                self.responses.extend_from_slice(b"\x1b[?62;22c");
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, byte: u8) {
        match byte {
            b'7' => self.grid.save_cursor(),
            b'8' => self.grid.restore_cursor(),
            b'M' => self.grid.reverse_index(),
            b'D' => self.grid.newline(),
            b'E' => {
                self.grid.carriage_return();
                self.grid.newline();
            }
            b'c' => self.grid.reset(),
            _ => {}
        }
    }
}
