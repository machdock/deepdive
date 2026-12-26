//! A rough count of what Gemini costs. Google does not tell a program how much credit is left, so the user says once
//! how much they loaded, and from then on the tokens Google reports are counted against it. It is an estimate only.
use crate::json::J;
use std::path::PathBuf;
use std::sync::Mutex;

type R<T> = Result<T, String>;
/// Dollars for a million tokens in and out, as listed for the Live model in December 2026, and what one dollar counts here: the credit is kept in US dollars.
const IN: f64 = 0.75;
const OUT: f64 = 4.50;
/// The part of the tokens in that Google had kept from the turn before costs much less.
const KEPT: f64 = 0.04;
const DOLLAR: f64 = 1.0;
/// What was loaded and what is used up since, both in dollars.
static STATE: Mutex<Option<(f64, f64)>> = Mutex::new(None);

fn file() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_credit.txt"))).unwrap_or("deepdive_credit.txt".into()) }
fn read(text: &str) -> Option<(f64, f64)> {
    let mut n = text.split_whitespace().map(|w| w.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0));
    Some((n.next()??, n.next()??))
}
fn state() -> Option<(f64, f64)> {
    let mut s = STATE.lock().unwrap();
    if s.is_none() { *s = std::fs::read_to_string(file()).ok().and_then(|t| read(&t)); }
    *s
}
fn keep(v: (f64, f64)) -> R<()> {
    *STATE.lock().unwrap() = Some(v);
    std::fs::write(file(), format!("{:.4} {:.6}", v.0, v.1)).map_err(|e| format!("Ich kann das Guthaben nicht speichern: {e}"))
}
/// The amount the user typed, such as 12 or 12,50 or 16.74 CHF.
pub fn amount(text: &str) -> R<f64> {
    let t = text.trim().trim_start_matches("USD").trim_start_matches('$').trim_end_matches("USD").trim_end_matches('$').trim().replace(',', ".");
    let ok = !t.is_empty() && t.len() <= 8 && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.matches('.').count() <= 1;
    match t.parse::<f64>() { Ok(v) if ok && v <= 10_000.0 => Ok(v), _ => Err("Schreib nur den Betrag in US-Dollar, zum Beispiel 12 oder 16.74".into()) }
}
/// The user loaded this much: the count starts again from here.
pub fn load(text: &str) -> R<f64> { let v = amount(text)?; keep((v, 0.0))?; Ok(v) }
/// About how many dollars are left, if the user has said what they loaded.
pub fn left() -> Option<f64> { state().map(|(loaded, used)| (loaded - used).max(0.0)) }
fn price(tokens_in: f64, kept: f64, tokens_out: f64) -> f64 { let kept = kept.min(tokens_in); ((tokens_in - kept) * IN + kept * KEPT + tokens_out * OUT) / 1e6 * DOLLAR }
/// Counts what one answer of Google used, from its usageMetadata. Both ways of naming the answer's tokens are read.
pub fn used(u: &J) {
    let n = |k: &str| match u.get(k) { Some(J::Num(v)) if v.is_finite() && *v > 0.0 => *v, _ => 0.0 };
    let cost = price(n("promptTokenCount"), n("cachedContentTokenCount"), n("responseTokenCount") + n("candidatesTokenCount") + n("thoughtsTokenCount"));
    if cost <= 0.0 { return }
    if let Some((loaded, spent)) = state() { let _ = keep((loaded, spent + cost)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_amounts_and_refuses_the_rest() {
        assert_eq!(amount("12"), Ok(12.0));
        assert_eq!(amount(" 12,50 USD "), Ok(12.5));
        assert_eq!(amount("$16.74"), Ok(16.74));
        assert_eq!(amount("0"), Ok(0.0));
        for bad in ["", "abc", "-5", "1e9", "12.5.1", "99999", "12 13", "12 €", "NaN", "inf", "0x10", "١٢"] { assert!(amount(bad).is_err(), "{bad}"); }
    }
    #[test]
    fn reads_its_file_and_refuses_a_broken_one() {
        assert_eq!(read("12.0000 0.250000"), Some((12.0, 0.25)));
        for bad in ["", "12", "a b", "-1 0", "NaN 1", "1 inf"] { assert_eq!(read(bad), None, "{bad}"); }
    }
    #[test]
    fn a_million_tokens_each_way_cost_what_the_list_says() {
        assert!((price(1e6, 0.0, 1e6) - (0.75 + 4.50) * DOLLAR).abs() < 1e-9);
        assert!((price(1e6, 1e6, 0.0) - 0.04 * DOLLAR).abs() < 1e-9 && price(10.0, 99.0, 0.0) > 0.0);
        assert_eq!(price(0.0, 0.0, 0.0), 0.0);
    }
}
