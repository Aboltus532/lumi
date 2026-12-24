//! Which game is running, from any launcher, and how long it has been played.
//!
//! Only names, paths and window sizes are looked at here (pictures are made by `capture.rs`, with consent). Lumi never opens a game's memory or lists
//! its modules, which anti-cheat systems would rightly dislike.

use crate::steam;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Launchers and helpers that live in game folders but are not games.
const HELPERS: [&str; 24] = [
    "steam", "steamwebhelper", "epicgameslauncher", "epicwebhelper", "galaxyclient", "riotclientservices", "riotclientux",
    "battle.net", "agent", "ubisoftconnect", "upc", "eadesktop", "crashhandler", "unitycrashhandler64", "unitycrashhandler32",
    "crashreportclient", "crashpad_handler", "easyanticheat", "easyanticheat_eos", "beservice", "launcher", "wallpaper32", "wallpaper64", "vgtray",
];
/// Programs that fill the screen without being games.
const FULLSCREEN: [&str; 30] = [
    "explorer", "chrome", "msedge", "firefox", "opera", "browser", "brave", "vivaldi", "yandex", "vlc", "mpc-hc64", "mpc-hc", "mpv", "potplayermini64",
    "powerpnt", "winword", "excel", "acrobat", "code", "devenv", "obs64", "photoshop", "blender", "applicationframehost", "searchhost", "lockapp",
    "discord", "telegram", "lumi", "mstsc",
];
/// Folders whose subfolders are games, for launchers without readable lists.
const GAME_ROOTS: [&str; 6] =
    ["\\steamapps\\common\\", "\\epic games\\", "\\gog games\\", "\\riot games\\", "\\xboxgames\\", "\\ubisoft game launcher\\games\\"];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Program {
    path: PathBuf,
    /// Lower case file name with extension.
    exe: String,
    title: String,
    /// Its window is in front and covers the whole screen.
    fullscreen: bool,
}

impl Program {
    fn stem(&self) -> &str {
        self.exe.strip_suffix(".exe").unwrap_or(&self.exe)
    }
}

/// What launchers and Windows know about installed games.
#[derive(Default)]
struct Known {
    dirs: Vec<(String, String)>,
    exes: Vec<String>,
}

fn lower(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Returns the game's exe and name, if this program is a game.
fn recognise(p: &Program, known: &Known, added: &[String], ignored: &[String]) -> Option<String> {
    if ignored.contains(&p.exe) {
        return None;
    }
    let title = || (!p.title.trim().is_empty()).then(|| p.title.trim().to_owned());
    let own_name = || product_name(&p.path).or_else(title).unwrap_or_else(|| p.stem().to_owned());
    if added.contains(&p.exe) {
        return Some(own_name());
    }
    let path = lower(&p.path);
    if HELPERS.contains(&p.stem()) || ["redist", "installer", "setup", "crash"].iter().any(|w| p.stem().contains(w)) {
        return None;
    }
    if let Some((_, name)) = known.dirs.iter().find(|(dir, _)| path.starts_with(dir.as_str())) {
        return Some(name.clone());
    }
    for root in GAME_ROOTS {
        if let Some(at) = path.find(root) {
            // The path keeps its original case for display; `lower` never changes ASCII lengths.
            let shown = p.path.to_string_lossy().replace('/', "\\");
            let folder = shown.get(at + root.len()..).and_then(|rest| rest.split_once('\\'));
            if let Some((folder, _)) = folder.filter(|(f, _)| !["launcher", "directxredist"].contains(&f.to_lowercase().as_str())) {
                return Some(folder.to_owned());
            }
            return None;
        }
    }
    if FULLSCREEN.contains(&p.stem()) {
        return None;
    }
    // Minecraft is an ordinary Java program; only its window gives it away.
    if p.stem() == "javaw" {
        return p.title.starts_with("Minecraft").then(|| "Minecraft".to_owned());
    }
    let system = path.contains("\\windows\\");
    (known.exes.contains(&path) || (p.fullscreen && !system)).then(own_name)
}

#[cfg(windows)]
mod system {
    use super::*;
    use windows::{
        core::{BOOL, PCWSTR, PWSTR},
        Win32::{
            Foundation::{CloseHandle, HWND, LPARAM, RECT},
            Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
            Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
            System::{
                Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
                Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
            },
            UI::WindowsAndMessaging::{
                EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            },
        },
    };
    use winreg::{enums::*, RegKey};

    fn path_of(pid: u32) -> Option<PathBuf> {
        unsafe {
            // The weakest right there is: enough for the path, useless for anything else.
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(process);
            ok.ok()?;
            Some(String::from_utf16_lossy(&buf[..len as usize]).into())
        }
    }

    fn pid_of(window: HWND) -> u32 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        pid
    }

    fn title_of(window: HWND) -> String {
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(window, &mut buf) };
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }

    fn covers_screen(window: HWND) -> bool {
        unsafe {
            let mut rect = RECT::default();
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            GetWindowRect(window, &mut rect).is_ok() && GetMonitorInfoW(monitor, &mut info).as_bool() && {
                let m = info.rcMonitor;
                rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
            }
        }
    }

    /// Titles of visible windows by process.
    fn titles() -> HashMap<u32, String> {
        unsafe extern "system" fn each(window: HWND, param: LPARAM) -> BOOL {
            let map = unsafe { &mut *(param.0 as *mut HashMap<u32, String>) };
            if unsafe { IsWindowVisible(window) }.as_bool() {
                let title = title_of(window);
                if !title.is_empty() {
                    map.entry(pid_of(window)).or_insert(title);
                }
            }
            true.into()
        }
        let mut map = HashMap::new();
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut map as *mut _ as isize)) };
        map
    }

    /// Every process: id and lower case file name.
    fn processes() -> Vec<(u32, String)> {
        let mut all = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                all.push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase()));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        all
    }

    /// The largest visible window of a program.
    pub fn window_of(exe: &str) -> Option<GameWindow> {
        unsafe extern "system" fn each(window: HWND, param: LPARAM) -> BOOL {
            let all = unsafe { &mut *(param.0 as *mut Vec<(HWND, u32, i64)>) };
            let mut r = RECT::default();
            if unsafe { IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut r).is_ok() } {
                all.push((window, pid_of(window), (r.right - r.left) as i64 * (r.bottom - r.top) as i64));
            }
            true.into()
        }
        let pids: Vec<u32> = processes().into_iter().filter(|(_, name)| name == exe).map(|(pid, _)| pid).collect();
        let mut windows: Vec<(HWND, u32, i64)> = Vec::new();
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut windows as *mut _ as isize)) };
        let (window, _, _) = windows.into_iter().filter(|(_, pid, _)| pids.contains(pid)).max_by_key(|(_, _, area)| *area)?;
        let front = unsafe { GetForegroundWindow() };
        Some(GameWindow {
            handle: window.0 as isize,
            front: !front.is_invalid() && pids.contains(&pid_of(front)),
            minimized: unsafe { IsIconic(window) }.as_bool(),
        })
    }

    pub(super) fn programs() -> Vec<Program> {
        let mut titles = titles();
        let front = unsafe { GetForegroundWindow() };
        let full = if !front.is_invalid() && covers_screen(front) { pid_of(front) } else { 0 };
        let mut all = Vec::new();
        for (pid, exe) in processes() {
            // Without a window it is a service or a helper, not something being played.
            if let Some(title) = titles.remove(&pid) {
                let path = path_of(pid).unwrap_or_else(|| exe.clone().into());
                all.push(Program { path, exe, title, fullscreen: pid == full && pid != 0 });
            }
        }
        all
    }

    pub fn product_name(path: &Path) -> Option<String> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let file = wide(&path.to_string_lossy());
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None);
            if size == 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            GetFileVersionInfoW(PCWSTR(file.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
            let query = |key: &str| {
                let key = wide(key);
                let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
                VerQueryValueW(data.as_ptr().cast(), PCWSTR(key.as_ptr()), &mut at, &mut len).as_bool().then_some((at, len as usize))
            };
            let (at, len) = query("\\VarFileInfo\\Translation")?;
            if len < 4 {
                return None;
            }
            let lang = std::slice::from_raw_parts(at.cast::<u16>(), 2);
            let (at, len) = query(&format!("\\StringFileInfo\\{:04x}{:04x}\\ProductName", lang[0], lang[1]))?;
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(at.cast::<u16>(), len));
            let name = name.trim_matches(['\0', ' ']).to_owned();
            // Engines leave their own placeholders here.
            let placeholder = ["", "BootstrapPackagedGame", "UnrealGame", "Unreal Engine", "Microsoft® Windows® Operating System"];
            (!placeholder.contains(&name.as_str())).then_some(name)
        }
    }

    pub(super) fn known() -> Known {
        let mut dirs = steam::install_dirs();
        let epic = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_default().join("Epic/EpicGamesLauncher/Data/Manifests");
        for e in fs::read_dir(epic).into_iter().flatten().flatten() {
            let Some(v) = fs::read(e.path()).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
            if let (Some(dir), Some(name)) = (v["InstallLocation"].as_str(), v["DisplayName"].as_str()) {
                dirs.push((dir.into(), name.into()));
            }
        }
        if let Ok(gog) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\GOG.com\\Games") {
            for key in gog.enum_keys().flatten().filter_map(|k| gog.open_subkey(k).ok()) {
                if let (Ok(dir), Ok(name)) = (key.get_value::<String, _>("path"), key.get_value::<String, _>("gameName")) {
                    dirs.push((dir.into(), name));
                }
            }
        }
        // Everything the Windows game bar has ever taken for a game.
        let mut exes = Vec::new();
        if let Ok(store) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("System\\GameConfigStore\\Children") {
            for key in store.enum_keys().flatten().filter_map(|k| store.open_subkey(k).ok()) {
                if let Ok(exe) = key.get_value::<String, _>("MatchedExeFullPath") {
                    exes.push(lower(Path::new(&exe)));
                }
            }
        }
        let dirs = dirs
            .into_iter()
            .map(|(d, n)| (format!("{}\\", lower(&d).trim_end_matches('\\')), n))
            .filter(|(d, _)| d.len() > 4) // never a whole drive
            .collect();
        Known { dirs, exes }
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;
    pub(super) fn programs() -> Vec<Program> {
        Vec::new()
    }
    pub fn product_name(_: &Path) -> Option<String> {
        None
    }
    pub fn window_of(_: &str) -> Option<GameWindow> {
        None
    }
    pub(super) fn known() -> Known {
        Known::default()
    }
}

use system::product_name;
pub use system::window_of;

pub struct GameWindow {
    pub handle: isize,
    /// The user is in this program right now.
    pub front: bool,
    pub minimized: bool,
}

/// Programs with a window, so the user can mark one as a game: (exe, title).
pub fn windowed_programs() -> Vec<(String, String)> {
    let mut all: Vec<_> = system::programs()
        .into_iter()
        .filter(|p| !lower(&p.path).contains("\\windows\\") && p.stem() != "lumi")
        .map(|p| (p.exe, p.title))
        .collect();
    all.sort();
    all.dedup_by(|a, b| a.0 == b.0);
    all
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Playing {
    pub exe: String,
    pub name: String,
    pub session_minutes: u64,
    pub total_minutes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Started(Playing),
    /// A long session goes on.
    StillPlaying(Playing),
    Finished(Playing),
}

#[derive(Default, Serialize, Deserialize)]
struct Stats {
    name: String,
    seconds: u64,
}

struct Session {
    exe: String,
    name: String,
    started: Instant,
    seen: Instant,
    counted: Instant,
    remarked: Instant,
    announced: bool,
}

#[derive(Default)]
struct State {
    known: Known,
    loaded: Option<Instant>,
    session: Option<Session>,
    stats: BTreeMap<String, Stats>,
}

#[derive(Default)]
pub struct Tracker {
    file: PathBuf,
    state: Mutex<State>,
}

/// A game must stay this long to count, so launchers and splash screens pass unnoticed.
const SETTLE: Duration = Duration::from_secs(10);
/// And must be gone this long to be over: games restart themselves and change resolution.
const GONE: Duration = Duration::from_secs(20);

impl Tracker {
    pub fn new(file: PathBuf) -> Self {
        let stats = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, state: Mutex::new(State { stats, ..Default::default() }) }
    }

    pub fn current(&self) -> Option<Playing> {
        let s = self.state.lock().unwrap();
        s.session.as_ref().filter(|x| x.announced).map(|x| playing(x, &s.stats))
    }

    /// Games Lumi has ever seen running, most played first: (exe, name).
    pub fn seen(&self) -> Vec<(String, String)> {
        let s = self.state.lock().unwrap();
        let mut all: Vec<_> = s.stats.iter().map(|(exe, st)| (st.seconds, exe.clone(), st.name.clone())).collect();
        all.sort_by(|a, b| b.0.cmp(&a.0));
        all.into_iter().map(|(_, exe, name)| (exe, name)).collect()
    }

    /// Looks at the system once; call every few seconds.
    pub fn poll(&self, every_minutes: u32, added: &[String], ignored: &[String]) -> Vec<Event> {
        let programs = system::programs();
        let mut s = self.state.lock().unwrap();
        // Launchers' lists change rarely.
        if s.loaded.is_none_or(|t| t.elapsed() > Duration::from_secs(600)) {
            s.known = system::known();
            s.loaded = Some(Instant::now());
        }
        let mut found: Vec<(String, String, bool)> = programs
            .iter()
            .filter_map(|p| recognise(p, &s.known, added, ignored).map(|name| (p.exe.clone(), name, p.fullscreen)))
            .collect();
        // The game in front wins, otherwise the one already being played.
        let current = s.session.as_ref().map(|x| x.exe.clone());
        found.sort_by_key(|(exe, _, front)| (!front, Some(exe) != current.as_ref()));
        let game = found.into_iter().next().map(|(exe, name, _)| (exe, name));
        let events = s.step(Instant::now(), game, every_minutes);
        if !events.is_empty() {
            let _ = serde_json::to_vec_pretty(&s.stats).map(|b| fs::write(&self.file, b));
        }
        events
    }
}

fn playing(x: &Session, stats: &BTreeMap<String, Stats>) -> Playing {
    Playing {
        exe: x.exe.clone(),
        name: x.name.clone(),
        session_minutes: x.seen.duration_since(x.started).as_secs() / 60,
        total_minutes: stats.get(&x.exe).map_or(0, |s| s.seconds / 60),
    }
}

impl State {
    fn step(&mut self, now: Instant, game: Option<(String, String)>, every_minutes: u32) -> Vec<Event> {
        let mut events = Vec::new();
        let same = matches!((&self.session, &game), (Some(x), Some((exe, _))) if x.exe == *exe);
        if let Some(x) = self.session.as_mut() {
            if same {
                x.seen = now;
                if !x.announced && now - x.started >= SETTLE {
                    x.announced = true;
                    events.push(Event::Started(playing(x, &self.stats)));
                }
                if x.announced {
                    let stats = self.stats.entry(x.exe.clone()).or_default();
                    stats.name = x.name.clone();
                    let whole = (now - x.counted).as_secs();
                    stats.seconds += whole;
                    x.counted += Duration::from_secs(whole);
                    let pause = Duration::from_secs(every_minutes as u64 * 60);
                    if every_minutes > 0 && now - x.remarked >= pause {
                        x.remarked = now;
                        events.push(Event::StillPlaying(playing(x, &self.stats)));
                    }
                }
            } else if game.is_some() || now - x.seen >= GONE {
                if x.announced {
                    events.push(Event::Finished(playing(x, &self.stats)));
                }
                self.session = None;
            }
        }
        if let (None, Some((exe, name))) = (&self.session, game) {
            self.session = Some(Session { exe, name, started: now, seen: now, counted: now, remarked: now, announced: false });
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(path: &str, title: &str, fullscreen: bool) -> Program {
        let exe = path.rsplit('\\').next().unwrap().to_lowercase();
        Program { path: path.into(), exe, title: title.into(), fullscreen }
    }

    #[test]
    fn games_are_told_from_other_programs() {
        let known = Known {
            dirs: vec![("d:\\lib\\steamapps\\common\\dota 2 beta\\".into(), "Dota 2".into())],
            exes: vec!["d:\\old\\heroes3.exe".into()],
        };
        let is = |path: &str, title: &str, full: bool| recognise(&program(path, title, full), &known, &["mytool.exe".into()], &["film.exe".into()]);
        for (path, title, full, name) in [
            ("D:\\lib\\steamapps\\common\\dota 2 beta\\game\\bin\\win64\\dota2.exe", "Dota 2", false, "Dota 2"),
            ("C:\\Riot Games\\VALORANT\\live\\VALORANT.exe", "VALORANT", false, "VALORANT"),
            ("C:\\XboxGames\\Forza Horizon 5\\Content\\ForzaHorizon5.exe", "FH5", false, "Forza Horizon 5"),
            ("D:\\old\\heroes3.exe", "Heroes III", false, "Heroes III"),
            ("C:\\java\\bin\\javaw.exe", "Minecraft 1.21", false, "Minecraft"),
            ("E:\\Indie\\cat.exe", "Cat Quest", true, "Cat Quest"),
            ("E:\\x\\mytool.exe", "My", false, "My"),
        ] {
            assert_eq!(is(path, title, full).as_deref(), Some(name), "{path}");
        }
        for (path, full) in [
            ("C:\\Program Files (x86)\\Steam\\steam.exe", false),
            ("C:\\Program Files\\Epic Games\\Launcher\\Portal\\EpicGamesLauncher.exe", true),
            ("D:\\lib\\steamapps\\common\\dota 2 beta\\UnityCrashHandler64.exe", false),
            ("C:\\Program Files\\Google\\Chrome\\chrome.exe", true),
            ("C:\\Windows\\System32\\bubbles.scr.exe", true),
            ("C:\\java\\bin\\javaw.exe", true),
            ("E:\\Indie\\cat.exe", false),
            ("E:\\v\\film.exe", true),
        ] {
            assert_eq!(is(path, "x", full), None, "{path}");
        }
    }

    #[test]
    fn session_starts_continues_and_ends_once() {
        let (mut s, t0) = (State::default(), Instant::now());
        let game = || Some(("g.exe".to_owned(), "G".to_owned()));
        let at = |sec| t0 + Duration::from_secs(sec);
        assert!(s.step(at(0), game(), 1).is_empty());
        assert!(matches!(&s.step(at(10), game(), 1)[..], [Event::Started(p)] if p.name == "G"));
        for sec in (15..60).step_by(5) {
            assert!(s.step(at(sec), game(), 1).is_empty());
        }
        assert!(matches!(&s.step(at(60), game(), 1)[..], [Event::StillPlaying(p)] if p.session_minutes == 1));
        // A short disappearance is not the end.
        assert!(s.step(at(65), None, 1).is_empty() && s.step(at(70), game(), 1).is_empty());
        assert!(s.step(at(75), None, 1).is_empty());
        assert!(matches!(&s.step(at(91), None, 1)[..], [Event::Finished(p)] if p.total_minutes == 1));
        assert!(s.step(at(100), None, 1).is_empty());
        // A splash screen that closes quickly is never announced.
        assert!(s.step(at(200), game(), 1).is_empty() && s.step(at(230), None, 1).is_empty());
    }

    /// Counts only: `cargo test -- --ignored this_computer`.
    #[test]
    #[ignore]
    fn this_computer_lists() {
        let k = system::known();
        println!("{} game folders, {} known exes, {} windows", k.dirs.len(), k.exes.len(), windowed_programs().len());
        assert!(!windowed_programs().is_empty());
    }
}
