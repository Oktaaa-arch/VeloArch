use bitflags::bitflags;
use velo_config::{indexed_color, ThemePalette};

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct CellFlags: u16 {
        const BOLD      = 1 << 0;
        const DIM       = 1 << 1;
        const ITALIC    = 1 << 2;
        const UNDERLINE = 1 << 3;
        const INVERSE   = 1 << 4;
        const STRIKE    = 1 << 5;
        const WIDE      = 1 << 6;
        const WIDE_CONT = 1 << 7;
        const HIDDEN    = 1 << 8;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    DefaultFg,
    DefaultBg,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    pub fn to_rgba(self, palette: &ThemePalette, is_fg: bool) -> [f32; 4] {
        match self {
            Color::DefaultFg => palette.foreground,
            Color::DefaultBg => palette.background,
            Color::Indexed(idx) => indexed_color(idx, palette),
            Color::Rgb(r, g, b) => [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                if is_fg { 1.0 } else { 1.0 },
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: CellFlags,
}

impl Default for Cell {
    fn default() -> Self {
        Self::blank()
    }
}

impl Cell {
    pub const fn blank() -> Self {
        Self {
            ch: ' ',
            fg: Color::DefaultFg,
            bg: Color::DefaultBg,
            flags: CellFlags::empty(),
        }
    }

    pub const fn blank_with_bg(bg: Color) -> Self {
        Self {
            ch: ' ',
            fg: Color::DefaultFg,
            bg,
            flags: CellFlags::empty(),
        }
    }

    pub fn resolved_colors(&self, palette: &ThemePalette) -> ([f32; 4], [f32; 4]) {
        let mut fg = self.fg.to_rgba(palette, true);
        let mut bg = self.bg.to_rgba(palette, false);
        if self.flags.contains(CellFlags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if self.flags.contains(CellFlags::DIM) {
            fg[0] *= 0.65;
            fg[1] *= 0.65;
            fg[2] *= 0.65;
        }
        if self.flags.contains(CellFlags::HIDDEN) {
            fg = bg;
        }
        (fg, bg)
    }
}
