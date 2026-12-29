use crate::cell::{Cell, CellFlags, Color};
use std::collections::VecDeque;
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CursorState {
    pub col: usize,
    pub row: usize,
    pub fg: Color,
    pub bg: Color,
    pub flags: CellFlags,
    pub pending_wrap: bool,
}

impl CursorState {
    fn new() -> Self {
        Self {
            col: 0,
            row: 0,
            fg: Color::DefaultFg,
            bg: Color::DefaultBg,
            flags: CellFlags::empty(),
            pending_wrap: false,
        }
    }
}

impl Default for Color {
    fn default() -> Self {
        Color::DefaultFg
    }
}

pub struct TerminalGrid {
    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
    alt_cells: Vec<Cell>,
    alt_active: bool,
    scrollback: VecDeque<Vec<Cell>>,
    max_scrollback: usize,
    viewport_offset: usize,
    dirty_rows: Vec<bool>,
    full_dirty: bool,
    pub cursor: CursorState,
    saved_cursor: CursorState,
    saved_alt_cursor: CursorState,
    pub top_margin: usize,
    pub bottom_margin: usize,
    pub cursor_visible: bool,
    pub bracketed_paste: bool,
    pub app_cursor_keys: bool,
    pub mouse_mode: u16,
    pub origin_mode: bool,
    pub auto_wrap: bool,
    pub title: String,
    tab_stops: Vec<bool>,
}

impl TerminalGrid {
    pub fn new(cols: usize, rows: usize, max_scrollback: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let tab_stops = Self::default_tab_stops(cols);
        Self {
            cols,
            rows,
            cells: vec![Cell::blank(); cols * rows],
            alt_cells: vec![Cell::blank(); cols * rows],
            alt_active: false,
            scrollback: VecDeque::new(),
            max_scrollback,
            viewport_offset: 0,
            dirty_rows: vec![true; rows],
            full_dirty: true,
            cursor: CursorState::new(),
            saved_cursor: CursorState::new(),
            saved_alt_cursor: CursorState::new(),
            top_margin: 0,
            bottom_margin: rows - 1,
            cursor_visible: true,
            bracketed_paste: false,
            app_cursor_keys: false,
            mouse_mode: 0,
            origin_mode: false,
            auto_wrap: true,
            title: String::from("VeloArch"),
            tab_stops,
        }
    }

    fn default_tab_stops(cols: usize) -> Vec<bool> {
        (0..cols).map(|i| i > 0 && i % 8 == 0).collect()
    }

    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    #[inline]
    pub fn rows(&self) -> usize {
        self.rows
    }

    #[inline]
    pub fn is_alt_screen(&self) -> bool {
        self.alt_active
    }

    #[inline]
    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    #[inline]
    pub fn viewport_offset(&self) -> usize {
        self.viewport_offset
    }

    #[inline]
    pub fn mark_row_dirty(&mut self, row: usize) {
        if row < self.dirty_rows.len() {
            self.dirty_rows[row] = true;
        }
    }

    #[inline]
    pub fn mark_all_dirty(&mut self) {
        self.full_dirty = true;
        for d in &mut self.dirty_rows {
            *d = true;
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.full_dirty || self.dirty_rows.iter().any(|&d| d)
    }

    pub fn take_dirty_rows(&mut self) -> (bool, Vec<bool>) {
        let full = self.full_dirty;
        self.full_dirty = false;
        let dirty = self.dirty_rows.clone();
        for d in &mut self.dirty_rows {
            *d = false;
        }
        (full, dirty)
    }

    #[inline]
    pub fn set_max_scrollback(&mut self, limit: usize) {
        self.max_scrollback = limit;
        while self.scrollback.len() > self.max_scrollback {
            self.scrollback.pop_front();
        }
        self.viewport_offset = self.viewport_offset.min(self.scrollback.len());
    }

    #[inline]
    fn active_cells(&self) -> &[Cell] {
        if self.alt_active {
            &self.alt_cells
        } else {
            &self.cells
        }
    }

    #[inline]
    fn active_cells_mut(&mut self) -> &mut [Cell] {
        if self.alt_active {
            &mut self.alt_cells
        } else {
            &mut self.cells
        }
    }

    #[inline]
    pub fn row_slice(&self, screen_row: usize) -> &[Cell] {
        let start = screen_row * self.cols;
        &self.active_cells()[start..start + self.cols]
    }

    /// Returns a visible viewport row taking `viewport_offset` (scrollback) into account.
    pub fn visible_row(&self, view_row: usize) -> &[Cell] {
        if self.alt_active || self.viewport_offset == 0 {
            return self.row_slice(view_row);
        }
        let sb_len = self.scrollback.len();
        let offset = self.viewport_offset.min(sb_len);
        let global_idx = (sb_len - offset) + view_row;
        if global_idx < sb_len {
            self.scrollback[global_idx].as_slice()
        } else {
            self.row_slice(global_idx - sb_len)
        }
    }

    /// Returns a cell at absolute history-relative index (`0..scrollback_len + rows`).
    pub fn absolute_row(&self, abs_row: usize) -> Option<&[Cell]> {
        if self.alt_active {
            if abs_row < self.rows {
                return Some(self.row_slice(abs_row));
            }
            return None;
        }
        let sb_len = self.scrollback.len();
        if abs_row < sb_len {
            Some(self.scrollback[abs_row].as_slice())
        } else {
            let sr = abs_row - sb_len;
            if sr < self.rows {
                Some(self.row_slice(sr))
            } else {
                None
            }
        }
    }

    pub fn view_to_abs_row(&self, view_row: usize) -> usize {
        if self.alt_active {
            view_row.min(self.rows.saturating_sub(1))
        } else {
            let sb_len = self.scrollback.len();
            let offset = self.viewport_offset.min(sb_len);
            (sb_len - offset) + view_row
        }
    }

    pub fn scroll_viewport(&mut self, delta: isize) {
        if self.alt_active {
            return;
        }
        let max_off = self.scrollback.len() as isize;
        let next = (self.viewport_offset as isize + delta).clamp(0, max_off) as usize;
        if next != self.viewport_offset {
            self.viewport_offset = next;
            self.mark_all_dirty();
        }
    }

    pub fn reset_viewport(&mut self) {
        if self.viewport_offset != 0 {
            self.viewport_offset = 0;
            self.mark_all_dirty();
        }
    }

    #[inline]
    pub fn put_char(&mut self, ch: char) {
        let width = UnicodeWidthChar::width(ch).unwrap_or(1);
        if width == 0 {
            return;
        }
        if self.cursor.pending_wrap && self.auto_wrap {
            self.cursor.pending_wrap = false;
            self.cursor.col = 0;
            self.newline();
        }
        if width == 2 && self.cursor.col + 1 >= self.cols {
            if self.auto_wrap {
                // Blank trailing column before wrapping wide glyph.
                let idx = self.cursor.row * self.cols + self.cursor.col;
                self.active_cells_mut()[idx] = Cell::blank_with_bg(self.cursor.bg);
                self.mark_row_dirty(self.cursor.row);
                self.cursor.col = 0;
                self.newline();
            } else {
                return;
            }
        }

        let mut flags = self.cursor.flags;
        if width == 2 {
            flags |= CellFlags::WIDE;
        }
        let col = self.cursor.col.min(self.cols - 1);
        let row = self.cursor.row.min(self.rows - 1);
        let cols = self.cols;
        let fg = self.cursor.fg;
        let bg = self.cursor.bg;

        {
            let cells = self.active_cells_mut();
            let idx = row * cols + col;
            cells[idx] = Cell { ch, fg, bg, flags };
            if width == 2 && col + 1 < cols {
                cells[idx + 1] = Cell {
                    ch: ' ',
                    fg,
                    bg,
                    flags: CellFlags::WIDE_CONT,
                };
            }
        }
        self.mark_row_dirty(row);

        let advance = width.max(1);
        if col + advance >= cols {
            if self.auto_wrap {
                self.cursor.col = cols - 1;
                self.cursor.pending_wrap = true;
            } else {
                self.cursor.col = cols - 1;
            }
        } else {
            self.cursor.col = col + advance;
            self.cursor.pending_wrap = false;
        }
    }

    pub fn carriage_return(&mut self) {
        self.cursor.col = 0;
        self.cursor.pending_wrap = false;
    }

    pub fn backspace(&mut self) {
        if self.cursor.pending_wrap {
            self.cursor.pending_wrap = false;
            return;
        }
        if self.cursor.col > 0 {
            self.cursor.col -= 1;
        }
    }

    pub fn tab(&mut self) {
        self.cursor.pending_wrap = false;
        let mut next = self.cursor.col + 1;
        while next < self.cols && !self.tab_stops.get(next).copied().unwrap_or(false) {
            next += 1;
        }
        self.cursor.col = next.min(self.cols - 1);
    }

    pub fn newline(&mut self) {
        self.cursor.pending_wrap = false;
        if self.cursor.row == self.bottom_margin {
            self.scroll_up_region(self.top_margin, self.bottom_margin, 1, !self.alt_active && self.top_margin == 0);
        } else if self.cursor.row + 1 < self.rows {
            self.cursor.row += 1;
        }
    }

    pub fn reverse_index(&mut self) {
        self.cursor.pending_wrap = false;
        if self.cursor.row == self.top_margin {
            self.scroll_down_region(self.top_margin, self.bottom_margin, 1);
        } else if self.cursor.row > 0 {
            self.cursor.row -= 1;
        }
    }

    pub fn scroll_up_region(&mut self, top: usize, bottom: usize, count: usize, push_history: bool) {
        let top = top.min(self.rows.saturating_sub(1));
        let bottom = bottom.min(self.rows.saturating_sub(1));
        if top > bottom || count == 0 {
            return;
        }
        let region_h = bottom - top + 1;
        let n = count.min(region_h);
        let cols = self.cols;
        let blank = Cell::blank_with_bg(self.cursor.bg);

        if push_history && !self.alt_active && self.max_scrollback > 0 {
            for r in top..top + n {
                let start = r * cols;
                let line = self.cells[start..start + cols].to_vec();
                if self.scrollback.len() >= self.max_scrollback {
                    self.scrollback.pop_front();
                }
                self.scrollback.push_back(line);
                if self.viewport_offset > 0 && self.viewport_offset < self.max_scrollback {
                    self.viewport_offset += 1;
                }
            }
        }

        let cells = self.active_cells_mut();
        for r in top..=bottom.saturating_sub(n) {
            let dst = r * cols;
            let src = (r + n) * cols;
            cells.copy_within(src..src + cols, dst);
        }
        for r in (bottom + 1 - n)..=bottom {
            let start = r * cols;
            cells[start..start + cols].fill(blank);
        }
        for r in top..=bottom {
            self.mark_row_dirty(r);
        }
    }

    pub fn scroll_down_region(&mut self, top: usize, bottom: usize, count: usize) {
        let top = top.min(self.rows.saturating_sub(1));
        let bottom = bottom.min(self.rows.saturating_sub(1));
        if top > bottom || count == 0 {
            return;
        }
        let region_h = bottom - top + 1;
        let n = count.min(region_h);
        let cols = self.cols;
        let blank = Cell::blank_with_bg(self.cursor.bg);
        let cells = self.active_cells_mut();
        for r in (top + n..=bottom).rev() {
            let dst = r * cols;
            let src = (r - n) * cols;
            cells.copy_within(src..src + cols, dst);
        }
        for r in top..top + n {
            let start = r * cols;
            cells[start..start + cols].fill(blank);
        }
        for r in top..=bottom {
            self.mark_row_dirty(r);
        }
    }

    pub fn insert_lines(&mut self, count: usize) {
        if self.cursor.row < self.top_margin || self.cursor.row > self.bottom_margin {
            return;
        }
        self.scroll_down_region(self.cursor.row, self.bottom_margin, count);
    }

    pub fn delete_lines(&mut self, count: usize) {
        if self.cursor.row < self.top_margin || self.cursor.row > self.bottom_margin {
            return;
        }
        self.scroll_up_region(self.cursor.row, self.bottom_margin, count, false);
    }

    pub fn insert_chars(&mut self, count: usize) {
        let cols = self.cols;
        let row = self.cursor.row;
        let col = self.cursor.col.min(cols - 1);
        let n = count.min(cols - col);
        let blank = Cell::blank_with_bg(self.cursor.bg);
        let start = row * cols;
        let cells = self.active_cells_mut();
        if col + n < cols {
            cells.copy_within(start + col..start + cols - n, start + col + n);
        }
        cells[start + col..start + col + n].fill(blank);
        self.mark_row_dirty(row);
    }

    pub fn delete_chars(&mut self, count: usize) {
        let cols = self.cols;
        let row = self.cursor.row;
        let col = self.cursor.col.min(cols - 1);
        let n = count.min(cols - col);
        let blank = Cell::blank_with_bg(self.cursor.bg);
        let start = row * cols;
        let cells = self.active_cells_mut();
        if col + n < cols {
            cells.copy_within(start + col + n..start + cols, start + col);
        }
        cells[start + cols - n..start + cols].fill(blank);
        self.mark_row_dirty(row);
    }

    pub fn erase_chars(&mut self, count: usize) {
        let cols = self.cols;
        let row = self.cursor.row;
        let col = self.cursor.col.min(cols - 1);
        let n = count.min(cols - col);
        let blank = Cell::blank_with_bg(self.cursor.bg);
        let start = row * cols + col;
        self.active_cells_mut()[start..start + n].fill(blank);
        self.mark_row_dirty(row);
    }

    pub fn erase_in_line(&mut self, mode: u16) {
        let cols = self.cols;
        let row = self.cursor.row.min(self.rows - 1);
        let col = self.cursor.col.min(cols - 1);
        let start = row * cols;
        let blank = Cell::blank_with_bg(self.cursor.bg);
        let cells = self.active_cells_mut();
        match mode {
            0 => cells[start + col..start + cols].fill(blank),
            1 => cells[start..=start + col].fill(blank),
            2 => cells[start..start + cols].fill(blank),
            _ => return,
        }
        self.mark_row_dirty(row);
    }

    pub fn erase_in_display(&mut self, mode: u16) {
        let cols = self.cols;
        let rows = self.rows;
        let row = self.cursor.row.min(rows - 1);
        let col = self.cursor.col.min(cols - 1);
        let blank = Cell::blank_with_bg(self.cursor.bg);
        match mode {
            0 => {
                let cells = self.active_cells_mut();
                let start = row * cols + col;
                cells[start..rows * cols].fill(blank);
                for r in row..rows {
                    self.mark_row_dirty(r);
                }
            }
            1 => {
                let cells = self.active_cells_mut();
                let end = row * cols + col;
                cells[0..=end].fill(blank);
                for r in 0..=row {
                    self.mark_row_dirty(r);
                }
            }
            2 => {
                self.active_cells_mut().fill(blank);
                self.mark_all_dirty();
            }
            3 => {
                self.active_cells_mut().fill(blank);
                if !self.alt_active {
                    self.scrollback.clear();
                    self.viewport_offset = 0;
                }
                self.mark_all_dirty();
            }
            _ => {}
        }
    }

    pub fn set_cursor_pos(&mut self, row: usize, col: usize) {
        let min_row = if self.origin_mode { self.top_margin } else { 0 };
        let max_row = if self.origin_mode {
            self.bottom_margin
        } else {
            self.rows - 1
        };
        let target_row = min_row.saturating_add(row).min(max_row);
        self.cursor.row = target_row;
        self.cursor.col = col.min(self.cols - 1);
        self.cursor.pending_wrap = false;
    }

    pub fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        let t = top.min(self.rows.saturating_sub(1));
        let b = bottom.min(self.rows.saturating_sub(1));
        if t < b {
            self.top_margin = t;
            self.bottom_margin = b;
        } else {
            self.top_margin = 0;
            self.bottom_margin = self.rows.saturating_sub(1);
        }
        self.set_cursor_pos(0, 0);
    }

    pub fn save_cursor(&mut self) {
        if self.alt_active {
            self.saved_alt_cursor = self.cursor;
        } else {
            self.saved_cursor = self.cursor;
        }
    }

    pub fn restore_cursor(&mut self) {
        let saved = if self.alt_active {
            self.saved_alt_cursor
        } else {
            self.saved_cursor
        };
        self.cursor = saved;
        self.cursor.row = self.cursor.row.min(self.rows - 1);
        self.cursor.col = self.cursor.col.min(self.cols - 1);
        self.cursor.pending_wrap = false;
    }

    pub fn enter_alt_screen(&mut self, save_cursor: bool) {
        if save_cursor {
            self.saved_cursor = self.cursor;
        }
        if !self.alt_active {
            self.alt_active = true;
            self.alt_cells.fill(Cell::blank());
            self.viewport_offset = 0;
            self.cursor.col = 0;
            self.cursor.row = 0;
            self.cursor.pending_wrap = false;
            self.top_margin = 0;
            self.bottom_margin = self.rows - 1;
            self.mark_all_dirty();
        }
    }

    pub fn leave_alt_screen(&mut self, restore_cursor: bool) {
        if self.alt_active {
            self.alt_active = false;
            self.top_margin = 0;
            self.bottom_margin = self.rows - 1;
            if restore_cursor {
                self.cursor = self.saved_cursor;
                self.cursor.row = self.cursor.row.min(self.rows - 1);
                self.cursor.col = self.cursor.col.min(self.cols - 1);
            }
            self.cursor.pending_wrap = false;
            self.mark_all_dirty();
        }
    }

    pub fn reset(&mut self) {
        self.alt_active = false;
        self.cells.fill(Cell::blank());
        self.alt_cells.fill(Cell::blank());
        self.cursor = CursorState::new();
        self.saved_cursor = CursorState::new();
        self.saved_alt_cursor = CursorState::new();
        self.top_margin = 0;
        self.bottom_margin = self.rows - 1;
        self.cursor_visible = true;
        self.bracketed_paste = false;
        self.app_cursor_keys = false;
        self.mouse_mode = 0;
        self.origin_mode = false;
        self.auto_wrap = true;
        self.viewport_offset = 0;
        self.tab_stops = Self::default_tab_stops(self.cols);
        self.mark_all_dirty();
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.max(2);
        let new_rows = new_rows.max(1);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }
        let copy_cols = self.cols.min(new_cols);
        let copy_rows = self.rows.min(new_rows);

        let mut next_cells = vec![Cell::blank(); new_cols * new_rows];
        let mut next_alt = vec![Cell::blank(); new_cols * new_rows];

        for r in 0..copy_rows {
            let old_s = r * self.cols;
            let new_s = r * new_cols;
            next_cells[new_s..new_s + copy_cols]
                .copy_from_slice(&self.cells[old_s..old_s + copy_cols]);
            next_alt[new_s..new_s + copy_cols]
                .copy_from_slice(&self.alt_cells[old_s..old_s + copy_cols]);
        }

        // Resize scrollback rows to match new column count so slice access stays uniform.
        if new_cols != self.cols {
            for line in &mut self.scrollback {
                line.resize(new_cols, Cell::blank());
            }
        }

        self.cols = new_cols;
        self.rows = new_rows;
        self.cells = next_cells;
        self.alt_cells = next_alt;
        self.dirty_rows = vec![true; new_rows];
        self.full_dirty = true;
        self.top_margin = 0;
        self.bottom_margin = new_rows - 1;
        self.cursor.col = self.cursor.col.min(new_cols - 1);
        self.cursor.row = self.cursor.row.min(new_rows - 1);
        self.cursor.pending_wrap = false;
        self.tab_stops = Self::default_tab_stops(new_cols);
    }

    pub fn row_to_string(&self, view_row: usize) -> String {
        if view_row >= self.rows {
            return String::new();
        }
        let slice = self.visible_row(view_row);
        let mut s = String::with_capacity(self.cols);
        for c in slice {
            if !c.flags.contains(CellFlags::WIDE_CONT) {
                s.push(c.ch);
            }
        }
        s
    }
}
