//! Finds the Steam installation, its libraries and the installed games.
use crate::{ffi::*, R};
use std::{fs, path::{Path, PathBuf}, process::Command};

pub struct Game { pub id: u32, pub name: String, pub dir: PathBuf }

/// All `"key" "value"` pairs of a Valve KeyValues file, ignoring nesting.
fn pairs(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in text.lines() {
        let (mut toks, mut cur, mut inside, mut esc) = (vec![], String::new(), false, false);
        for c in line.chars() {
            if esc { cur.push(c); esc = false; }
            else if inside && c == '\\' { esc = true; }
            else if c == '"' {
                if inside { toks.push(std::mem::take(&mut cur)); }
                inside = !inside;
            } else if inside { cur.push(c); }
        }
        if toks.len() >= 2 { let v = toks.remove(1); out.push((toks.remove(0).to_lowercase(), v)); }
    }
    out
}

fn root() -> R<PathBuf> {
    let (sub, val) = (wide("Software\\Valve\\Steam"), wide("SteamPath"));
    let mut buf = [0u16; 1024];
    let mut n = (buf.len() * 2) as u32;
    // HKEY_CURRENT_USER, RRF_RT_REG_SZ
    let rc = unsafe { RegGetValueW(0x80000001u32 as i32 as isize, sub.as_ptr(), val.as_ptr(), 2, std::ptr::null_mut(), buf.as_mut_ptr(), &mut n) };
    if rc != 0 { return Err("Steam is not installed for this user".into()); }
    let end = buf.iter().position(|c| *c == 0).unwrap_or(0);
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..end])))
}

pub fn games() -> R<Vec<Game>> {
    let vdf = root()?.join("steamapps/libraryfolders.vdf");
    let text = fs::read_to_string(&vdf).map_err(|e| format!("{}: {e}", vdf.display()))?;
    let mut out = vec![];
    for (_, lib) in pairs(&text).into_iter().filter(|p| p.0 == "path") {
        let apps = Path::new(&lib).join("steamapps");
        let Ok(rd) = fs::read_dir(&apps) else { continue }; // drive not connected
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().to_string();
            if !f.starts_with("appmanifest_") || !f.ends_with(".acf") { continue }
            let kv = pairs(&fs::read_to_string(e.path()).unwrap_or_default());
            let get = |k: &str| kv.iter().find(|p| p.0 == k).map(|p| p.1.clone());
            if let (Some(id), Some(name), Some(dir)) = (get("appid").and_then(|s| s.parse().ok()), get("name"), get("installdir")) {
                out.push(Game { id, name, dir: apps.join("common").join(dir) });
            }
        }
    }
    out.sort_by_key(|g| g.name.to_lowercase());
    Ok(out)
}

fn parse_allowed(text: &str) -> Vec<u32> {
    text.lines().filter_map(|l| l.split('#').next()?.trim().parse().ok()).collect()
}

pub fn anticheat(dir: &Path, depth: u32) -> bool {
    fs::read_dir(dir).map(|rd| rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.starts_with("easyanticheat") || n.starts_with("battleye") || n.starts_with("beservice")
            || (depth > 0 && e.path().is_dir() && anticheat(&e.path(), depth - 1))
    })).unwrap_or(false)
}

/// Why a game must not be controlled, or None if it may be.
pub fn blocked(g: &Game) -> Option<String> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("allowed_games.txt");
    if !parse_allowed(&fs::read_to_string(&file).unwrap_or_default()).contains(&g.id) {
        return Some("not in allowed_games.txt".into());
    }
    anticheat(&g.dir, 3).then(|| "ships anti-cheat software".into())
}

/// Finds a game by app id or part of its name, and checks that it may be controlled.
pub fn find(q: &str) -> R<Game> {
    let low = q.to_lowercase();
    let mut hits: Vec<Game> = games()?.into_iter()
        .filter(|g| q.parse() == Ok(g.id) || g.name.to_lowercase().contains(&low)).collect();
    match hits.len() {
        0 => Err(format!("no installed game matches '{q}'")),
        1 => {
            let g = hits.remove(0);
            match blocked(&g) { Some(why) => Err(format!("{} is blocked: {why}", g.name)), None => Ok(g) }
        }
        _ => Err(format!("'{q}' matches several games: {}", hits.iter().map(|g| g.name.as_str()).collect::<Vec<_>>().join(", "))),
    }
}

pub fn launch(g: &Game) -> R<()> {
    Command::new(root()?.join("steam.exe")).args(["-applaunch", &g.id.to_string()])
        .spawn().map(|_| ()).map_err(|e| format!("cannot start Steam: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vdf() {
        let p = pairs("\"0\"\n{\n\t\"path\"\t\t\"F:\\\\SteamLibrary\"\n\t\"Name\" \"A \\\"B\\\"\"\n}");
        assert_eq!(p, vec![("path".into(), "F:\\SteamLibrary".into()), ("name".into(), "A \"B\"".into())]);
    }
    #[test]
    fn allowed() { assert_eq!(parse_allowed("# x\n12 # a\n\n34\nfoo"), vec![12, 34]); }
}
