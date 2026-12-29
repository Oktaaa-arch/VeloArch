use crate::cell::CellFlags;
use crate::grid::TerminalGrid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GridPoint {
    pub abs_row: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Selection {
    pub start: Option<GridPoint>,
    pub end: Option<GridPoint>,
    pub active: bool,
}

impl Selection {
    pub fn start_at(&mut self, abs_row: usize, col: usize) {
        let p = GridPoint { abs_row, col };
        self.start = Some(p);
        self.end = Some(p);
        self.active = true;
    }

    pub fn update_to(&mut self, abs_row: usize, col: usize) {
        if self.active {
            self.end = Some(GridPoint { abs_row, col });
        }
    }

    pub fn set_start(&mut self, abs_row: usize, col: usize) {
        self.start = Some(GridPoint { abs_row, col });
        if self.end.is_none() {
            self.end = self.start;
        }
        self.active = true;
    }

    pub fn set_end(&mut self, abs_row: usize, col: usize) {
        self.end = Some(GridPoint { abs_row, col });
        if self.start.is_none() {
            self.start = self.end;
        }
        self.active = true;
    }

    /// Selects the contiguous non-whitespace token covering `(abs_row, col)`, or that single cell on whitespace.
    pub fn select_word_at(&mut self, grid: &TerminalGrid, abs_row: usize, col: usize) {
        let cols = grid.cols();
        if cols == 0 {
            return;
        }
        let c = col.min(cols - 1);
        let Some(row) = grid.absolute_row(abs_row) else {
            self.start_at(abs_row, c);
            return;
        };
        let is_blank = |idx: usize| row[idx].ch.is_whitespace() || row[idx].ch == '\0';
        if is_blank(c) {
            self.start_at(abs_row, c);
            return;
        }
        let mut s = c;
        while s > 0 && !is_blank(s - 1) {
            s -= 1;
        }
        let mut e = c;
        while e + 1 < cols && !is_blank(e + 1) {
            e += 1;
        }
        self.start = Some(GridPoint { abs_row, col: s });
        self.end = Some(GridPoint { abs_row, col: e });
        self.active = true;
    }

    pub fn select_all_visible(&mut self, grid: &TerminalGrid) {
        let cols = grid.cols();
        let rows = grid.rows();
        if cols == 0 || rows == 0 {
            return;
        }
        let top_abs = grid.view_to_abs_row(0);
        let bot_abs = grid.view_to_abs_row(rows - 1);
        self.start = Some(GridPoint {
            abs_row: top_abs,
            col: 0,
        });
        self.end = Some(GridPoint {
            abs_row: bot_abs,
            col: cols - 1,
        });
        self.active = true;
    }

    pub fn clear(&mut self) {
        self.start = None;
        self.end = None;
        self.active = false;
    }

    pub fn normalized(&self) -> Option<(GridPoint, GridPoint)> {
        let a = self.start?;
        let b = self.end?;
        if a <= b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    pub fn contains(&self, abs_row: usize, col: usize) -> bool {
        let Some((s, e)) = self.normalized() else {
            return false;
        };
        let p = GridPoint { abs_row, col };
        p >= s && p <= e
    }

    pub fn extract_text(&self, grid: &TerminalGrid) -> String {
        let Some((s, e)) = self.normalized() else {
            return String::new();
        };
        let cols = grid.cols();
        let mut out = String::new();
        for r in s.abs_row..=e.abs_row {
            let Some(row) = grid.absolute_row(r) else {
                continue;
            };
            let start_c = if r == s.abs_row {
                s.col.min(cols.saturating_sub(1))
            } else {
                0
            };
            let end_c = if r == e.abs_row {
                e.col.min(cols.saturating_sub(1))
            } else {
                cols.saturating_sub(1)
            };
            let mut line = String::new();
            for cell in &row[start_c..=end_c] {
                if !cell.flags.contains(CellFlags::WIDE_CONT) {
                    line.push(cell.ch);
                }
            }
            out.push_str(line.trim_end());
            if r < e.abs_row {
                out.push('\n');
            }
        }
        out
    }
}
