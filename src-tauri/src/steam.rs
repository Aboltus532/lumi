//! Steam on this computer: installed games, playtime, the running game, launching.
//! Reads Steam's own local files and never touches the account or the network.

use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

/// Valve's text key-value format.
#[derive(Debug, Default)]
pub struct Vdf {
    values: HashMap<String, String>,
    children: Vec<(String, Vdf)>,
}

impl Vdf {
    pub fn parse(text: &str) -> Self {
        let mut tokens = Vec::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    let mut s = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => match chars.next() {
                                Some('n') => s.push('\n'),
                                Some('t') => s.push('\t'),
                                Some(other) => s.push(other),
                                None => break,
                            },
                            '"' => break,
                            c => s.push(c),
                        }
                    }
                    tokens.push(Some(s));
                }
                '{' => tokens.push(None),
                '}' => tokens.push(Some("\u{0}end".into())),
                '/' if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
                _ => {}
            }
        }
        Self::build(&mut tokens.into_iter(), 0)
    }

    fn build(tokens: &mut std::vec::IntoIter<Option<String>>, depth: usize) -> Self {
        let mut node = Self::default();
        while let Some(Some(key)) = tokens.next() {
            if key == "\u{0}end" {
                break;
            }
            match tokens.next() {
                Some(None) if depth < 64 => node.children.push((key, Self::build(tokens, depth + 1))),
                Some(Some(value)) if value != "\u{0}end" => {
                    node.values.insert(key.to_lowercase(), value);
                }
                _ => break,
            }
        }
        node
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.values.get(&key.to_lowercase()).map(String::as_str)
    }

    fn child(&self, key: &str) -> Option<&Vdf> {
        self.children.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Game {
    pub id: u32,
    pub name: String,
    pub size: u64,
    pub playtime_minutes: u64,
    /// Unix time, 0 when never played.
    pub last_played: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Library {
    pub installed: bool,
    pub games: Vec<Game>,
    pub running: Option<u32>,
}

#[cfg(windows)]
mod registry {
    use windows::{
        core::{w, PCWSTR},
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ},
    };

    const KEY: PCWSTR = w!("Software\\Valve\\Steam");

    pub fn steam_path() -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let status = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, KEY, w!("SteamPath"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
        };
        let len = buf.iter().position(|c| *c == 0)?;
        (status.is_ok() && len > 0).then(|| String::from_utf16_lossy(&buf[..len]))
    }

    pub fn running_app() -> u32 {
        let mut id = 0u32;
        let mut size = 4u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                w!("RunningAppID"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut id as *mut u32).cast()),
                Some(&mut size),
            )
        };
        if status.is_ok() { id } else { 0 }
    }
}

#[cfg(not(windows))]
mod registry {
    pub fn steam_path() -> Option<String> {
        None
    }
    pub fn running_app() -> u32 {
        0
    }
}

fn read_vdf(path: &Path) -> Option<Vdf> {
    fs::read(path).ok().map(|b| Vdf::parse(&String::from_utf8_lossy(&b)))
}

fn root() -> Option<PathBuf> {
    registry::steam_path().map(PathBuf::from).filter(|p| p.is_dir())
}

pub fn running() -> Option<u32> {
    Some(registry::running_app()).filter(|id| *id != 0)
}

pub fn library() -> Library {
    match root() {
        Some(root) => Library { installed: true, games: games(&root), running: running() },
        None => Library { installed: false, games: vec![], running: None },
    }
}

/// Install folder and name of every game, to recognise a running one by its path.
pub fn install_dirs() -> Vec<(PathBuf, String)> {
    root().map(|r| scan(&r).1).unwrap_or_default()
}

fn games(root: &Path) -> Vec<Game> {
    scan(root).0
}

fn scan(root: &Path) -> (Vec<Game>, Vec<(PathBuf, String)>) {
    let mut dirs = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    if let Some(v) = read_vdf(&root.join("steamapps/libraryfolders.vdf")) {
        if let Some(list) = v.child("libraryfolders") {
            folders.extend(list.children.iter().filter_map(|(_, f)| f.get("path")).map(PathBuf::from));
        }
    }
    let played = playtimes(root);
    let mut games: HashMap<u32, Game> = HashMap::new();
    for folder in folders {
        for entry in fs::read_dir(folder.join("steamapps")).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Some(v) = read_vdf(&entry.path()) else { continue };
            let Some(app) = v.child("AppState") else { continue };
            let (Some(id), Some(name)) = (app.get("appid").and_then(|s| s.parse().ok()), app.get("name")) else { continue };
            // Shared runtimes live next to games but are not games.
            if id == 228_980 || name.starts_with("Proton ") || name.starts_with("Steam Linux Runtime") {
                continue;
            }
            if let Some(dir) = app.get("installdir") {
                dirs.push((folder.join("steamapps/common").join(dir), name.to_owned()));
            }
            let (playtime_minutes, last_played) = played.get(&id).copied().unwrap_or_default();
            let size = app.get("SizeOnDisk").and_then(|s| s.parse().ok()).unwrap_or(0);
            games.insert(id, Game { id, name: name.into(), size, playtime_minutes, last_played });
        }
    }
    let mut games: Vec<Game> = games.into_values().collect();
    games.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| a.name.cmp(&b.name)));
    (games, dirs)
}

/// (minutes, last played) per app for the account that used Steam last on this computer.
fn playtimes(root: &Path) -> HashMap<u32, (u64, u64)> {
    let newest = fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("config/localconfig.vdf"))
        .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max();
    let Some(v) = newest.and_then(|(_, p)| read_vdf(&p)) else { return HashMap::new() };
    let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"].iter().try_fold(&v, |n, k| n.child(k));
    let Some(apps) = apps else { return HashMap::new() };
    let num = |v: &Vdf, k| v.get(k).and_then(|s| s.parse().ok()).unwrap_or(0);
    apps.children.iter().filter_map(|(id, a)| Some((id.parse().ok()?, (num(a, "Playtime"), num(a, "LastPlayed"))))).collect()
}

/// Cover art from Steam's local cache.
pub fn cover(id: u32) -> Option<Vec<u8>> {
    let dir = root()?.join("appcache/librarycache");
    let old = dir.join(format!("{id}_library_600x900.jpg"));
    if old.is_file() {
        return fs::read(old).ok();
    }
    let mut found: Vec<PathBuf> = Vec::new();
    let mut stack = vec![(dir.join(id.to_string()), 0)];
    while let Some((dir, depth)) = stack.pop() {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() && depth < 2 {
                stack.push((path, depth + 1));
            } else {
                found.push(path);
            }
        }
    }
    ["library_600x900", "library_capsule", "header"]
        .iter()
        .find_map(|want| found.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(want))))
        .and_then(|p| fs::read(p).ok())
}

pub fn launch(id: u32) -> Result<(), String> {
    open::that_detached(format!("steam://rungameid/{id}")).map_err(|e| format!("Не удалось обратиться к Steam: {e}"))
}

/// Finds an installed game by id or by a part of its name, ignoring case and punctuation.
pub fn find<'a>(games: &'a [Game], query: &str) -> Option<&'a Game> {
    let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let q = norm(query);
    if q.is_empty() {
        return None;
    }
    games.iter().find(|g| norm(&g.name) == q || g.id.to_string() == q).or_else(|| games.iter().find(|g| norm(&g.name).contains(&q)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vdf_nesting_escapes_and_case() {
        let v = Vdf::parse("\"Root\"\n{\n \"Path\" \"D:\\\\Games\" // note\n \"a\" { \"b\" { \"C\" \"1\" } }\n \"d\" \"2\"\n}");
        let r = v.child("root").unwrap();
        assert_eq!(r.get("path"), Some("D:\\Games"));
        assert_eq!(r.child("a").unwrap().child("b").unwrap().get("c"), Some("1"));
        assert_eq!(r.get("d"), Some("2"));
        Vdf::parse("\"broken\" {"); // must not panic
        Vdf::parse("} } \"x\"");
    }

    #[test]
    fn library_is_read_from_all_folders() {
        let root = std::env::temp_dir().join(format!("lumi-steam-{}", std::process::id()));
        let second = root.join("second");
        fs::create_dir_all(root.join("steamapps")).unwrap();
        fs::create_dir_all(second.join("steamapps")).unwrap();
        fs::create_dir_all(root.join("userdata/1/config")).unwrap();
        let path = second.display().to_string().replace('\\', "\\\\");
        fs::write(root.join("steamapps/libraryfolders.vdf"), format!("\"libraryfolders\" {{ \"1\" {{ \"path\" \"{path}\" }} }}")).unwrap();
        let app = |id: u32, name: &str| format!("\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"SizeOnDisk\" \"5\" }}");
        fs::write(root.join("steamapps/appmanifest_228980.acf"), app(228_980, "Steamworks Common Redistributables")).unwrap();
        fs::write(root.join("steamapps/appmanifest_570.acf"), app(570, "Dota 2")).unwrap();
        fs::write(second.join("steamapps/appmanifest_620.acf"), app(620, "Portal 2")).unwrap();
        fs::write(
            root.join("userdata/1/config/localconfig.vdf"),
            "\"UserLocalConfigStore\" { \"Software\" { \"valve\" { \"Steam\" { \"apps\" { \"620\" { \"LastPlayed\" \"9\" \"Playtime\" \"61\" } } } } } }",
        )
        .unwrap();
        let g = games(&root);
        assert_eq!(g.iter().map(|g| g.id).collect::<Vec<_>>(), [620, 570]);
        assert_eq!((g[0].playtime_minutes, g[0].last_played, g[0].size), (61, 9, 5));
        assert_eq!(find(&g, "portal").unwrap().id, 620);
        assert_eq!(find(&g, "DOTA2").unwrap().id, 570);
        assert!(find(&g, "half-life").is_none() && find(&g, " ").is_none());
        fs::remove_dir_all(root).unwrap();
    }

    /// Counts only, no names: `cargo test -- --ignored this_computer`.
    #[test]
    #[ignore]
    fn this_computer_library() {
        let l = library();
        let covers = l.games.iter().filter(|g| cover(g.id).is_some()).count();
        println!("{} games, {} with playtime, {} covers", l.games.len(), l.games.iter().filter(|g| g.playtime_minutes > 0).count(), covers);
        assert!(!l.installed || !l.games.is_empty());
    }
}
