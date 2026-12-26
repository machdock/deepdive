//! The words of the window in six languages. The German text is the key; a text without an entry stays German.
#[path = "words.rs"]
mod words;
use std::{collections::HashMap, path::PathBuf, sync::{atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst}, OnceLock}};

pub const CODES: [&str; 6] = ["DE", "EN", "FR", "ES", "IT", "PT"];
const NONE: usize = usize::MAX;
static NOW: AtomicUsize = AtomicUsize::new(NONE);
static READ: AtomicU64 = AtomicU64::new(0);

#[link(name = "kernel32")]
extern "system" { fn GetUserDefaultUILanguage() -> u16; fn GetTickCount64() -> u64; }

fn file() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_language.txt"))).unwrap_or("deepdive_language.txt".into()) }
/// The language Windows shows itself in, if it is one of ours. English for all others.
fn of_windows() -> usize { match unsafe { GetUserDefaultUILanguage() } & 0x3FF { 0x07 => 0, 0x0C => 2, 0x0A => 3, 0x10 => 4, 0x16 => 5, _ => 1 } }
/// The chosen language. The tools run in their own process, so they look into the file again every two seconds.
pub fn now() -> usize {
    let (n, t) = (NOW.load(SeqCst), unsafe { GetTickCount64() });
    if n != NONE && t < READ.load(SeqCst) + 2000 { return n }
    // DEEPDIVE_LANG names a language for tests.
    let n = std::env::var("DEEPDIVE_LANG").ok().or_else(|| std::fs::read_to_string(file()).ok()).and_then(|c| CODES.iter().position(|k| *k == c.trim())).unwrap_or_else(|| if n == NONE { of_windows() } else { n });
    NOW.store(n, SeqCst);
    READ.store(t, SeqCst);
    n
}
/// Takes the next language and remembers it for the next start.
pub fn next() {
    let n = (now() + 1) % CODES.len();
    NOW.store(n, SeqCst);
    READ.store(unsafe { GetTickCount64() }, SeqCst);
    let _ = std::fs::write(file(), CODES[n]);
}
fn table() -> &'static HashMap<&'static str, &'static [&'static str; 6]> {
    static T: OnceLock<HashMap<&'static str, &'static [&'static str; 6]>> = OnceLock::new();
    T.get_or_init(|| words::WORDS.iter().map(|w| (w[0], w)).collect())
}
/// A text of the window in the chosen language.
pub fn t<'a>(de: &'a str) -> &'a str { let n = now(); if n == 0 { return de } table().get(de).map_or(de, |w| w[n]) }
/// Like `t`, for messages that may carry details: each line by itself, and before a colon only the part in front of it.
pub fn say(de: &str) -> String {
    if now() == 0 || table().contains_key(de) { return t(de).into() }
    de.split('\n').map(|line| match (table().get(line), line.split_once(": ")) {
        (Some(w), _) => w[now()].to_string(),
        (None, Some((head, rest))) if table().contains_key(head) => format!("{}: {rest}", t(head)),
        _ => line.to_string(),
    }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_text_is_whole_in_every_language() {
        for w in words::WORDS { for x in w { assert!(!x.is_empty() && x.matches("{}").count() == w[0].matches("{}").count(), "{}", w[0]); } }
        assert!(words::WORDS.len() > 150 && table().len() == words::WORDS.len());
    }
    #[test]
    fn messages_with_details_are_translated_in_front() {
        NOW.store(1, SeqCst);
        READ.store(u64::MAX / 2, SeqCst);
        assert_eq!(t("Bereit"), "Ready");
        assert_eq!(t("Das gibt es nicht"), "Das gibt es nicht");
        assert_eq!(say("Der Key lässt sich nicht speichern: disk full"), "The key cannot be saved: disk full");
        assert_eq!(say("Gemini hat die Verbindung beendet.\nGoogle: 1011 internal"), "Gemini closed the connection.\nGoogle: 1011 internal");
        assert_eq!(say("Sprache: Deutsch"), "Language: English");
        NOW.store(0, SeqCst);
        assert_eq!(say("Bereit"), "Bereit");
    }
}
