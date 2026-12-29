pub mod cell;
pub mod grid;
pub mod layout;
pub mod parser;
pub mod selection;
pub mod url;

pub use cell::{Cell, CellFlags, Color};
pub use grid::{CursorState, TerminalGrid};
pub use layout::{DividerRect, PaneLayout, PaneRect, SplitDir};
pub use parser::{TermEvent, TermState};
pub use selection::{GridPoint, Selection};
pub use url::url_at_col;

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine;

    #[test]
    fn sgr_truecolor_and_indexed() {
        let mut t = TermState::new(40, 10, 100);
        t.feed(b"\x1b[38;2;12;34;56;48;5;200;1mHi\x1b[0m!");
        let row = t.grid.row_slice(0);
        assert_eq!(row[0].ch, 'H');
        assert_eq!(row[0].fg, Color::Rgb(12, 34, 56));
        assert_eq!(row[0].bg, Color::Indexed(200));
        assert!(row[0].flags.contains(CellFlags::BOLD));
        assert_eq!(row[2].ch, '!');
        assert_eq!(row[2].fg, Color::DefaultFg);
    }

    #[test]
    fn alt_screen_preserves_primary() {
        let mut t = TermState::new(20, 5, 50);
        t.feed(b"Primary");
        t.feed(b"\x1b[?1049hAltMode");
        assert!(t.grid.is_alt_screen());
        assert!(t.grid.row_to_string(0).starts_with("AltMode"));
        t.feed(b"\x1b[?1049l");
        assert!(!t.grid.is_alt_screen());
        assert!(t.grid.row_to_string(0).starts_with("Primary"));
    }

    #[test]
    fn scrollback_and_viewport_offset() {
        let mut t = TermState::new(20, 3, 50);
        t.feed(b"line0\r\nline1\r\nline2\r\nline3\r\nline4");
        assert_eq!(t.grid.scrollback_len(), 2);
        assert!(t.grid.row_to_string(0).starts_with("line2"));
        t.grid.scroll_viewport(2);
        assert_eq!(t.grid.viewport_offset(), 2);
        assert!(t.grid.row_to_string(0).starts_with("line0"));
        t.grid.scroll_viewport(-2);
        assert!(t.grid.row_to_string(0).starts_with("line2"));
    }

    #[test]
    fn osc52_emits_clipboard_event() {
        let payload = BASE64.encode("hello arch");
        let seq = format!("\x1b]52;c;{payload}\x07");
        let mut t = TermState::new(20, 5, 10);
        let (_, events) = t.feed(seq.as_bytes());
        assert_eq!(events, vec![TermEvent::ClipboardSet("hello arch".into())]);
    }

    #[test]
    fn dsr_returns_cursor_position() {
        let mut t = TermState::new(40, 10, 10);
        let (resp, _) = t.feed(b"\x1b[4;7H\x1b[6n");
        assert_eq!(resp, b"\x1b[4;7R");
    }

    #[test]
    fn url_hit_testing() {
        let line = "open https://archlinuxarm.org/packages?q=rust). now";
        assert_eq!(
            url_at_col(line, 10).as_deref(),
            Some("https://archlinuxarm.org/packages?q=rust")
        );
        assert!(url_at_col(line, 0).is_none());
        assert!(url_at_col(line, 48).is_none());
    }

    #[test]
    fn selection_extracts_multiline() {
        let mut t = TermState::new(10, 4, 20);
        t.feed(b"abcdef\r\nghij");
        let mut sel = Selection::default();
        sel.start_at(0, 2);
        sel.update_to(1, 2);
        assert_eq!(sel.extract_text(&t.grid), "cdef\nghi");
    }

    #[test]
    fn selection_word_and_drag_handles() {
        let mut t = TermState::new(20, 4, 20);
        t.feed(b"hello world\r\narch linux");
        let mut sel = Selection::default();
        sel.select_word_at(&t.grid, 0, 7);
        assert_eq!(sel.extract_text(&t.grid), "world");

        // Drag start handle down past end handle (handles cross over: (0,10)..=(1,9)).
        sel.set_start(1, 9);
        assert_eq!(sel.extract_text(&t.grid), "d\narch linux");
        sel.set_end(1, 0);
        assert_eq!(sel.extract_text(&t.grid), "arch linux");
    }

    #[test]
    fn split_pane_layout_and_close() {
        let mut layout = PaneLayout::single(1);
        assert!(layout.split_pane(1, 2, SplitDir::Horizontal));
        assert!(layout.split_pane(2, 3, SplitDir::Vertical));
        assert_eq!(layout.pane_ids(), vec![1, 2, 3]);

        let (rects, divs) = layout.compute_rects(1000.0, 600.0, 4.0);
        assert_eq!(rects.len(), 3);
        assert_eq!(divs.len(), 2);
        assert_eq!(layout.pane_at(1000.0, 600.0, 4.0, 100.0, 100.0), Some(1));
        assert_eq!(layout.pane_at(1000.0, 600.0, 4.0, 700.0, 100.0), Some(2));
        assert_eq!(layout.pane_at(1000.0, 600.0, 4.0, 700.0, 450.0), Some(3));

        assert!(layout.close_pane(2));
        assert_eq!(layout.pane_ids(), vec![1, 3]);
        assert!(layout.close_pane(3));
        assert_eq!(layout.pane_ids(), vec![1]);
        assert!(!layout.close_pane(1));
    }
}
