//! Minimal JSON writing (keeps the crate dependency-free).

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn hex(h: (i32, i32)) -> String {
    format!("[{},{}]", h.0, h.1)
}

pub fn hexes(v: &[(i32, i32)]) -> String {
    format!(
        "[{}]",
        v.iter().map(|&h| hex(h)).collect::<Vec<_>>().join(",")
    )
}
