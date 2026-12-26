//! Standing orders: "whenever X happens, do Y". They lie in a small file next to the program, so that the tools and the window both know them.
use std::path::PathBuf;

fn file() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_orders.txt"))).unwrap_or("deepdive_orders.txt".into()) }
pub fn orders() -> Option<String> { std::fs::read_to_string(file()).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
pub fn set(o: &str) -> crate::R<()> {
    if o.trim().is_empty() { end(); return Ok(()) }
    std::fs::write(file(), o.trim()).map_err(|e| format!("cannot keep the orders: {e}"))
}
pub fn end() { let _ = std::fs::remove_file(file()); }

/// A coarse look at the screen, 64 by 36 spots, to notice that something changed. The top strip is left out: the program's own cloud moves there.
pub fn sight() -> Option<Vec<u8>> {
    let (w, h) = crate::win::screen();
    let d = crate::eye::grab([0, 0, w, h]).ok()?;
    let b = d.bytes();
    let mut v = Vec::with_capacity(64 * 32 * 3);
    for j in 4..36 { for i in 0..64 {
        let at = (((j * h / 36 + h / 72) * w + i * w / 64 + w / 128) * 4) as usize;
        v.extend_from_slice(b.get(at..at + 3)?);
    } }
    Some(v)
}
/// Two spots that changed clearly are enough, one alone may be a blinking text mark.
pub fn changed(a: &[u8], b: &[u8]) -> bool { a.len() != b.len() || a.chunks(3).zip(b.chunks(3)).filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 24)).count() >= 2 }

/// For looking at a run afterwards: only written when DEEPDIVE_LOG names a file.
pub fn log(s: &str) {
    use std::io::Write;
    if let Some(f) = std::env::var_os("DEEPDIVE_LOG") { if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(f) { let _ = writeln!(f, "{} {s}", crate::guard::now() / 100 % 100000); } }
}

/// Words that make a wish a standing order, so it is kept even if the brain forgets to.
pub fn standing(t: &str) -> bool {
    let t = t.to_lowercase();
    ["immer wenn", "immer, wenn", "jedes mal", "jedesmal", "immer sobald", "whenever", "every time", "each time", "always when"].iter().any(|w| t.contains(w))
}
pub fn add(t: &str) {
    let t = t.trim();
    let all = match orders() { Some(o) if o.contains(t) => return, Some(o) => format!("{o}\n{t}"), None => t.to_string() };
    let _ = set(&all);
}
#[cfg(test)]
mod tests {
    #[test]
    fn knows_standing_orders() {
        assert!(super::standing("Immer wenn die Lampe rot ist, klick auf Quittieren"));
        assert!(!super::standing("Klick auf Quittieren"));
    }
}
