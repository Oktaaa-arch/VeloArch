/// Fast zero-regex scanner returning an `http://` or `https://` URL covering `col` in `line`.
pub fn url_at_col(line: &str, col: usize) -> Option<String> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &line[i..];
        let scheme_len = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            i += 1;
            continue;
        };
        let start = i;
        let mut end = i + scheme_len;
        while end < bytes.len() {
            let b = bytes[end];
            if b.is_ascii_whitespace()
                || matches!(b, b'<' | b'>' | b'"' | b'\'' | b'`' | b'{' | b'}' | b'|' | b'^')
            {
                break;
            }
            end += 1;
        }
        // Trim common trailing punctuation.
        while end > start + scheme_len
            && matches!(bytes[end - 1], b'.' | b',' | b';' | b':' | b')' | b']' | b'!' | b'?')
        {
            end -= 1;
        }
        if col >= start && col < end && end > start + scheme_len {
            return Some(line[start..end].to_string());
        }
        i = end.max(i + 1);
    }
    None
}
