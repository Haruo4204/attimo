//! Which running program is a game, and which of its windows to record.
//!
//! A program is a game when the user added it, when the bundled list names it (`assets/games.tsv`,
//! 11,000 entries built from Discord's public list by way of Capcove, MIT), or when it runs from a
//! game store's library folder. It is recorded only while it has a real window, and only that
//! window is ever handed to the capture code. Nothing here opens or touches the game's process.

use anyhow::Result;
use replayed_events::process::{PresenceSink, WatchHandle};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

/// `file name \t path suffix or empty \t game`, sorted by file name.
static CATALOG: &str = include_str!("../assets/games.tsv");

const POLL: Duration = Duration::from_millis(2_000);

/// Names that say nothing about which program it is: trusted only with a matching path.
const GENERIC: &[&str] = &[
    "game.exe", "launcher.exe", "client.exe", "main.exe", "app.exe", "start.exe", "play.exe",
    "player.exe", "nw.exe", "engine.exe", "setup.exe", "update.exe", "updater.exe", "test.exe",
    "server.exe", "editor.exe", "javaw.exe", "java.exe",
];

/// Parts of names that mark a helper shipped in a game's folder.
const HELPERS: &[&str] = &[
    "launcher", "crash", "setup", "install", "redist", "update", "helper", "report", "webview",
    "cefprocess", "anticheat", "easyanti", "battleye", "beservice", "vrserver", "config",
];

/// Things game stores sell or install that are not games.
const NOT_GAMES: &[&str] = &[
    "wallpaper_engine", "steamvr", "steamworks shared", "steam controller configs", "blender",
    "obs studio", "lossless scaling", "aseprite", "godot engine", "3dmark", "soundpad",
    "voicemod", "fps monitor", "displayfusion", "borderless gaming", "rpg maker", "krita",
    "sharex", "launcher", "epic online services", "directxredist", "riot client", "unrealengine",
];

/// Folders whose children are one game each.
const LIBRARIES: &[&str] = &[
    "/steamapps/common/", "/epic games/", "/riot games/", "/xboxgames/", "/gog galaxy/games/",
    "/gog games/", "/ubisoft game launcher/games/", "/ea games/", "/origin games/",
];

/// A program the user added by picking its executable.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CustomGame {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Default)]
pub struct GameRules {
    pub custom: Vec<CustomGame>,
    /// Names of games that must not be recorded.
    pub disabled: Vec<String>,
}

impl GameRules {
    pub fn is_disabled(&self, game: &str) -> bool {
        self.disabled.iter().any(|name| name.eq_ignore_ascii_case(game))
    }
}

/// Lower case with forward slashes, without the drive (`C:`) or volume (`\Device\HarddiskVolume3`),
/// so a picked path and a running image path compare equal.
fn normal(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    if let Some(rest) = path.strip_prefix("/device/") {
        return rest.find('/').map_or(String::new(), |at| rest[at..].to_string());
    }
    match path.as_bytes() {
        [_, b':', ..] => path[2..].to_string(),
        _ => path,
    }
}

fn catalog(file: &str, path: &str) -> Option<&'static str> {
    // Binary search over the sorted text for the first line of `file`.
    let bytes = CATALOG.as_bytes();
    let line_start = |at: usize| bytes[..at].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let (mut lo, mut hi) = (0, bytes.len());
    while lo < hi {
        let start = line_start(lo + (hi - lo) / 2);
        let line = CATALOG[start..].split('\n').next().unwrap_or("");
        if line.split('\t').next().unwrap_or("") < file {
            lo = start + line.len() + 1;
        } else {
            hi = start;
        }
    }
    let mut bare = None;
    for line in CATALOG.get(lo..)?.split('\n') {
        let mut cells = line.split('\t');
        let (Some(name), Some(suffix), Some(game)) = (cells.next(), cells.next(), cells.next()) else { break };
        if name != file {
            break;
        }
        if suffix.is_empty() {
            bare = Some(game);
        } else if path.strip_suffix(suffix).is_some_and(|rest| rest.ends_with('/')) {
            return Some(game);
        }
    }
    bare.filter(|_| !GENERIC.contains(&file))
}

/// The game folder's own name when the path is inside a store library. `path` keeps its case.
fn library_folder(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let lower = path.to_lowercase();
    let file = lower.rsplit('/').next()?;
    if HELPERS.iter().any(|part| file.contains(part)) || lower.len() != path.len() {
        return None;
    }
    let at = LIBRARIES.iter().find_map(|lib| lower.find(lib).map(|at| at + lib.len()))?;
    let (folder, rest) = path[at..].split_once('/')?;
    let known = NOT_GAMES.iter().any(|name| folder.to_lowercase().starts_with(name));
    (!known && !rest.is_empty()).then(|| folder.to_string())
}

/// The game this executable is, or `None`.
fn identify(file: &str, path: &str, rules: &GameRules) -> Option<String> {
    let full = normal(path);
    if let Some(game) = rules.custom.iter().find(|game| normal(&game.path) == full) {
        return Some(game.name.clone());
    }
    catalog(&file.to_lowercase(), &full).map(str::to_string).or_else(|| library_folder(path))
}

/// A folder name Windows accepts for this game.
pub fn folder_name(game: &str) -> String {
    let cleaned: String = game
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(80).collect();
    let name = name.trim_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    match name {
        "" => "Unknown game".to_string(),
        _ if reserved => format!("{name} game"),
        _ => name.to_string(),
    }
}

/// What the detector sees, for the settings screen.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Detected {
    /// The game that is running and allowed to be recorded.
    pub game: Option<String>,
    /// Running games the user switched off.
    pub ignored: Vec<String>,
    /// The recorded game's window handle, to find the screen it is on.
    pub window: Option<isize>,
}

/// Watches for games. The rules can change at any time and apply at the next look.
#[derive(Debug, Default)]
pub struct GameDetector {
    rules: RwLock<GameRules>,
    version: AtomicU64,
    detected: Mutex<Detected>,
    only_pid: Option<u32>,
}

impl GameDetector {
    pub fn new(rules: GameRules) -> Arc<Self> {
        Arc::new(Self { rules: RwLock::new(rules), ..Self::default() })
    }

    /// Watches a single process, whatever else runs: the app's own recording test.
    pub fn for_process(name: &str, path: &str, pid: u32) -> Arc<Self> {
        let custom = vec![CustomGame { name: name.into(), path: path.into() }];
        let rules = RwLock::new(GameRules { custom, ..Default::default() });
        Arc::new(Self { rules, only_pid: Some(pid), ..Self::default() })
    }

    pub fn set_rules(&self, rules: GameRules) {
        *self.rules.write().unwrap_or_else(|p| p.into_inner()) = rules;
        self.version.fetch_add(1, Ordering::SeqCst);
    }

    pub fn detected(&self) -> Detected {
        self.detected.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub(crate) fn start(self: &Arc<Self>, sink: PresenceSink) -> Result<WatchHandle> {
        #[cfg(windows)]
        {
            let mut scan = scan::Scan::new(Arc::clone(self));
            replayed_events::process::spawn_poll(POLL, sink, move || scan.poll())
        }
        #[cfg(not(windows))]
        {
            let _ = (sink, POLL);
            anyhow::bail!("game detection needs Windows")
        }
    }
}

#[cfg(windows)]
mod scan {
    use super::*;
    use replayed_capture::target::GameWindow;
    use replayed_capture::windows_list::{app_windows, image_path, is_alive, visible_area, AppWindow};
    use replayed_events::process::{running_processes, PresenceChange, WatchedGame};
    use std::collections::HashMap;

    enum Kind {
        Other,
        Game(String),
        /// Java itself: a game only when it opened a game library's window (Minecraft).
        Java,
    }

    pub(super) struct Scan {
        detector: Arc<GameDetector>,
        version: u64,
        known: HashMap<u32, (String, Kind)>,
        current: Option<(WatchedGame, GameWindow)>,
    }

    impl Scan {
        pub(super) fn new(detector: Arc<GameDetector>) -> Self {
            Self { detector, version: 0, known: HashMap::new(), current: None }
        }

        pub(super) fn poll(&mut self) -> Vec<PresenceChange> {
            let running = match running_processes() {
                Ok(running) => running,
                Err(err) => {
                    // Not seeing is not the same as the game having closed.
                    tracing::debug!("could not list processes: {err:#}");
                    return Vec::new();
                }
            };
            let rules = self.detector.rules.read().unwrap_or_else(|p| p.into_inner()).clone();
            let version = self.detector.version.load(Ordering::SeqCst);
            if version != self.version {
                self.version = version;
                self.known.clear();
            }
            // Only programs that were not there at the last look are examined.
            let mut known = std::mem::take(&mut self.known);
            for (file, pid) in running {
                if self.detector.only_pid.is_some_and(|only| only != pid) {
                    continue;
                }
                let entry = match known.remove(&pid) {
                    Some(entry) if entry.0 == file => entry,
                    _ => {
                        let kind = classify(&file, pid, &rules);
                        (file, kind)
                    }
                };
                self.known.insert(pid, entry);
            }

            let windows = if self.known.values().any(|(_, kind)| !matches!(kind, Kind::Other)) {
                app_windows()
            } else {
                Vec::new()
            };
            let games: Vec<(&AppWindow, String)> = windows
                .iter()
                .filter_map(|w| Some((w, self.game_of(w)?)))
                .collect();
            let mut ignored: Vec<String> = games.iter().map(|(_, name)| name.clone())
                .filter(|name| rules.is_disabled(name)).collect();
            ignored.sort();
            ignored.dedup();
            // `max_by_key` keeps the last of equals; reversed, that is the topmost window.
            let best = |pid: Option<u32>| {
                games.iter().rev()
                    .filter(|(w, name)| !rules.is_disabled(name) && pid.is_none_or(|pid| pid == w.window.pid))
                    .max_by_key(|(w, _)| w.area)
            };

            let mut changes = Vec::new();
            if let Some((game, window)) = &self.current {
                let allowed = matches!(self.known.get(&window.pid), Some((_, kind)) if !matches!(kind, Kind::Other))
                    && !rules.is_disabled(&game.name);
                // A splash screen gives way to the real window: follow the game to it.
                let outgrown = || visible_area(*window).is_some_and(|area| {
                    best(Some(window.pid)).is_some_and(|(w, _)| w.window != *window && w.area > area + area / 2)
                });
                if !allowed || !is_alive(*window) || outgrown() {
                    changes.push(PresenceChange::Stopped(game.clone()));
                    self.current = None;
                }
            }
            if self.current.is_none() {
                if let Some((w, name)) = best(None) {
                    let file = self.known.get(&w.window.pid).map_or("", |(file, _)| file.as_str());
                    let mut game = WatchedGame::by_process(name.clone(), file);
                    game.instance = Some((w.window.pid, w.window.hwnd));
                    changes.push(PresenceChange::Started(game.clone()));
                    self.current = Some((game, w.window));
                }
            }
            *self.detector.detected.lock().unwrap_or_else(|p| p.into_inner()) = Detected {
                game: self.current.as_ref().map(|(game, _)| game.name.clone()),
                ignored,
                window: self.current.as_ref().map(|(_, window)| window.hwnd),
            };
            changes
        }

        fn game_of(&self, window: &AppWindow) -> Option<String> {
            match &self.known.get(&window.window.pid)?.1 {
                Kind::Other => None,
                Kind::Game(name) => Some(name.clone()),
                Kind::Java => matches!(window.class.as_str(), "GLFW30" | "LWJGL" | "SDL_app")
                    .then(|| "Minecraft".to_string()),
            }
        }
    }

    fn classify(file: &str, pid: u32, rules: &GameRules) -> Kind {
        let Some(path) = image_path(pid) else { return Kind::Other };
        match identify(file, &path, rules) {
            Some(game) => Kind::Game(game),
            None if file.eq_ignore_ascii_case("javaw.exe") => Kind::Java,
            None => Kind::Other,
        }
    }

    impl Drop for Scan {
        fn drop(&mut self) {
            *self.detector.detected.lock().unwrap_or_else(|p| p.into_inner()) = Detected::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(path: &str) -> Option<String> {
        identify(path.rsplit('\\').next().unwrap(), path, &GameRules::default())
    }

    #[test]
    fn games_are_recognised_by_list_and_by_store_folder() {
        assert_eq!(id(r"\Device\HarddiskVolume3\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe").as_deref(), Some("Counter-Strike 2"));
        assert_eq!(id(r"\Device\HarddiskVolume3\Steam\steamapps\common\Ultrapool Demo\game.exe").as_deref(), Some("Ultrapool Demo"));
    }

    #[test]
    fn everything_else_is_not_a_game() {
        for path in [
            r"\Device\HarddiskVolume3\Windows\explorer.exe",
            r"\Device\HarddiskVolume3\Program Files\Google\Chrome\Application\chrome.exe",
            r"\Device\HarddiskVolume3\tools\game.exe",
            r"\Device\HarddiskVolume3\elsewhere\notcs2.exe",
            r"\Device\HarddiskVolume3\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe",
            r"\Device\HarddiskVolume3\Steam\steamapps\common\Some Game\UnityCrashHandler64.exe",
            r"\Device\HarddiskVolume3\Steam\steam.exe",
            r"\Device\HarddiskVolume3\Users\me\AppData\Local\Discord\app-1.0\Discord.exe",
        ] {
            assert_eq!(id(path), None, "{path}");
        }
    }

    #[test]
    fn the_catalog_search_finds_every_line() {
        let mut last = "";
        for line in CATALOG.split('\n') {
            let cells: Vec<&str> = line.split('\t').collect();
            assert!(cells.len() == 3 && cells[0] >= last, "{line}");
            last = cells[0];
            let path = format!("/games/{}", if cells[1].is_empty() { cells[0] } else { cells[1] });
            if !GENERIC.contains(&cells[0]) {
                assert!(catalog(cells[0], &path).is_some(), "{line}");
            }
        }
        assert_eq!(catalog("zzzz-no-such-game.exe", "/zzzz-no-such-game.exe"), None);
        assert_eq!(catalog("", "/"), None);
    }

    #[test]
    fn an_added_program_matches_its_exact_path_on_any_volume_name() {
        let rules = GameRules {
            custom: vec![CustomGame { name: "Mine".into(), path: r"D:\Games\My Game\Run.exe".into() }],
            disabled: vec!["mine".into()],
        };
        let at = |path| identify("run.exe", path, &rules);
        assert_eq!(at(r"\Device\HarddiskVolume7\Games\My Game\run.exe").as_deref(), Some("Mine"));
        assert_eq!(at(r"\Device\HarddiskVolume7\Other\My Game\run.exe"), None);
        assert!(rules.is_disabled("Mine"));
    }

    #[test]
    fn folder_names_are_safe() {
        for (game, folder) in [
            ("Counter-Strike 2", "Counter-Strike 2"), ("Tom Clancy's: Siege / X", "Tom Clancy's Siege X"),
            (r"..\..\evil", "evil"), ("...", "Unknown game"), ("CON", "CON game"), ("Trailing. ", "Trailing"),
        ] {
            assert_eq!(folder_name(game).trim_start_matches(['.', ' ']), folder, "{game}");
        }
    }
}
