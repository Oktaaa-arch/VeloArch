use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePalette {
    pub name: &'static str,
    pub background: [f32; 4],
    pub foreground: [f32; 4],
    pub cursor: [f32; 4],
    pub selection_bg: [f32; 4],
    pub pane_border: [f32; 4],
    pub pane_border_active: [f32; 4],
    pub ansi: [[f32; 4]; 16],
}

pub const fn hex_rgba(hex: u32, alpha: f32) -> [f32; 4] {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;
    [r, g, b, alpha]
}

pub const fn rgb_f32(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

pub const AYU_DARK_SLATE: ThemePalette = ThemePalette {
    name: "ayu",
    background: hex_rgba(0x0f1419, 1.0),
    foreground: hex_rgba(0xe6b450, 1.0),
    cursor: hex_rgba(0xf29718, 0.95),
    selection_bg: hex_rgba(0x253340, 0.85),
    pane_border: hex_rgba(0x1c242c, 1.0),
    pane_border_active: hex_rgba(0x39bae6, 1.0),
    ansi: [
        hex_rgba(0x000000, 1.0), // 0 black
        hex_rgba(0xff3333, 1.0), // 1 red
        hex_rgba(0xc2d94c, 1.0), // 2 green
        hex_rgba(0xf29718, 1.0), // 3 yellow
        hex_rgba(0x39bae6, 1.0), // 4 blue
        hex_rgba(0xff7733, 1.0), // 5 magenta
        hex_rgba(0x4cbf99, 1.0), // 6 cyan
        hex_rgba(0xffffff, 1.0), // 7 white
        hex_rgba(0x475266, 1.0), // 8 bright black
        hex_rgba(0xff6666, 1.0), // 9 bright red
        hex_rgba(0xdbe66f, 1.0), // 10 bright green
        hex_rgba(0xe6b450, 1.0), // 11 bright yellow
        hex_rgba(0x59c2ff, 1.0), // 12 bright blue
        hex_rgba(0xff9966, 1.0), // 13 bright magenta
        hex_rgba(0x95e6cb, 1.0), // 14 bright cyan
        hex_rgba(0xffffff, 1.0), // 15 bright white
    ],
};

pub const TOKYO_NIGHT: ThemePalette = ThemePalette {
    name: "tokyonight",
    background: hex_rgba(0x1a1b26, 1.0),
    foreground: hex_rgba(0xc0caf5, 1.0),
    cursor: hex_rgba(0xc0caf5, 0.90),
    selection_bg: hex_rgba(0x33467c, 0.72),
    pane_border: hex_rgba(0x292e42, 1.0),
    pane_border_active: hex_rgba(0x7aa2f7, 1.0),
    ansi: [
        hex_rgba(0x15161e, 1.0), // 0 black
        hex_rgba(0xf7768e, 1.0), // 1 red
        hex_rgba(0x9ece6a, 1.0), // 2 green
        hex_rgba(0xe0af68, 1.0), // 3 yellow
        hex_rgba(0x7aa2f7, 1.0), // 4 blue
        hex_rgba(0xbb9af7, 1.0), // 5 magenta
        hex_rgba(0x7dcfff, 1.0), // 6 cyan
        hex_rgba(0xa9b1d6, 1.0), // 7 white
        hex_rgba(0x414868, 1.0), // 8 bright black
        hex_rgba(0xf7768e, 1.0), // 9 bright red
        hex_rgba(0x9ece6a, 1.0), // 10 bright green
        hex_rgba(0xe0af68, 1.0), // 11 bright yellow
        hex_rgba(0x7aa2f7, 1.0), // 12 bright blue
        hex_rgba(0xbb9af7, 1.0), // 13 bright magenta
        hex_rgba(0x7dcfff, 1.0), // 14 bright cyan
        hex_rgba(0xc0caf5, 1.0), // 15 bright white
    ],
};

pub const CATPPUCCIN_MOCHA: ThemePalette = ThemePalette {
    name: "catppuccin",
    background: hex_rgba(0x1e1e2e, 1.0),
    foreground: hex_rgba(0xcdd6f4, 1.0),
    cursor: hex_rgba(0xf5e0dc, 0.90),
    selection_bg: hex_rgba(0x45475a, 0.78),
    pane_border: hex_rgba(0x313244, 1.0),
    pane_border_active: hex_rgba(0xcba6f7, 1.0),
    ansi: [
        hex_rgba(0x45475a, 1.0),
        hex_rgba(0xf38ba8, 1.0),
        hex_rgba(0xa6e3a1, 1.0),
        hex_rgba(0xf9e2af, 1.0),
        hex_rgba(0x89b4fa, 1.0),
        hex_rgba(0xf5c2e7, 1.0),
        hex_rgba(0x94e2d5, 1.0),
        hex_rgba(0xbac2de, 1.0),
        hex_rgba(0x585b70, 1.0),
        hex_rgba(0xf38ba8, 1.0),
        hex_rgba(0xa6e3a1, 1.0),
        hex_rgba(0xf9e2af, 1.0),
        hex_rgba(0x89b4fa, 1.0),
        hex_rgba(0xf5c2e7, 1.0),
        hex_rgba(0x94e2d5, 1.0),
        hex_rgba(0xa6adc8, 1.0),
    ],
};

pub const GRUVBOX_DARK: ThemePalette = ThemePalette {
    name: "gruvbox",
    background: hex_rgba(0x282828, 1.0),
    foreground: hex_rgba(0xebdbb2, 1.0),
    cursor: hex_rgba(0xfe8019, 0.90),
    selection_bg: hex_rgba(0x504945, 0.80),
    pane_border: hex_rgba(0x3c3836, 1.0),
    pane_border_active: hex_rgba(0xfabd2f, 1.0),
    ansi: [
        hex_rgba(0x282828, 1.0),
        hex_rgba(0xcc241d, 1.0),
        hex_rgba(0x98971a, 1.0),
        hex_rgba(0xd79921, 1.0),
        hex_rgba(0x458588, 1.0),
        hex_rgba(0xb16286, 1.0),
        hex_rgba(0x689d6a, 1.0),
        hex_rgba(0xa89984, 1.0),
        hex_rgba(0x928374, 1.0),
        hex_rgba(0xfb4934, 1.0),
        hex_rgba(0xb8bb26, 1.0),
        hex_rgba(0xfabd2f, 1.0),
        hex_rgba(0x83a598, 1.0),
        hex_rgba(0xd3869b, 1.0),
        hex_rgba(0x8ec07c, 1.0),
        hex_rgba(0xebdbb2, 1.0),
    ],
};

pub fn resolve_theme(name: &str) -> &'static ThemePalette {
    match name.trim().to_ascii_lowercase().as_str() {
        "ayu" | "ayu-dark" | "ayu-dark-slate" => &AYU_DARK_SLATE,
        "tokyonight" | "tokyo-night" => &TOKYO_NIGHT,
        "catppuccin" | "catppuccin-mocha" | "mocha" => &CATPPUCCIN_MOCHA,
        "gruvbox" | "gruvbox-dark" => &GRUVBOX_DARK,
        _ => &AYU_DARK_SLATE,
    }
}

/// Resolves an xterm-256 color index into RGBA `[f32; 4]`.
pub fn indexed_color(idx: u8, palette: &ThemePalette) -> [f32; 4] {
    if idx < 16 {
        return palette.ansi[idx as usize];
    }
    if idx >= 232 {
        let gray = 8u8.saturating_add((idx - 232).saturating_mul(10));
        return rgb_f32(gray, gray, gray);
    }
    let c = idx - 16;
    let r = c / 36;
    let g = (c / 6) % 6;
    let b = c % 6;
    let conv = |v: u8| -> u8 { if v == 0 { 0 } else { 55 + v * 40 } };
    rgb_f32(conv(r), conv(g), conv(b))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    Block,
    Beam,
    Underline,
}

impl Default for CursorStyle {
    fn default() -> Self {
        Self::Block
    }
}
