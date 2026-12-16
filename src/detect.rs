//! Works out what a program is called and whether it is a game.
//!
//! quick_name()   pure string logic: known games, install folder, file name.
//! resolve_name() also asks Windows for the program's ProductName (one PowerShell
//!                call per NEW program; the result is stored in the database).

use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// (fragment of the lowercase path, display name). The first match wins.
/// This is what turns "Client-Win64-Shipping.exe" into "Wuthering Waves".
const KNOWN_GAMES: &[(&str, &str)] = &[
    ("wuthering waves", "Wuthering Waves"),
    ("genshinimpact", "Genshin Impact"),
    ("yuanshen", "Genshin Impact"),
    ("starrail", "Honkai: Star Rail"),
    ("zenless zone zero", "Zenless Zone Zero"),
    ("honkai impact 3", "Honkai Impact 3rd"),
    ("valorant", "VALORANT"),
    ("league of legends", "League of Legends"),
    ("fortnite", "Fortnite"),
    ("minecraft", "Minecraft"),
    ("elden ring", "Elden Ring"),
    ("cyberpunk 2077", "Cyberpunk 2077"),
    ("marvel rivals", "Marvel Rivals"),
    ("hogwarts legacy", "Hogwarts Legacy"),
    ("r5apex", "Apex Legends"),
    ("pubg", "PUBG: Battlegrounds"),
    ("roblox", "Roblox"),
    ("osu!", "osu!"),
];

/// Install folders that mean "this is a game library".
const GAME_LIBRARIES: &[&str] = &[
    "\\steamapps\\common\\",
    "\\gog games\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\xboxgames\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\rockstar games\\",
];

/// Paths inside game libraries that are launchers, not games.
const NOT_GAMES: &[&str] = &["\\epic games\\launcher\\", "\\riot client\\", "\\gog galaxy\\galaxyclient"];

/// Folder names that say nothing about the program; skipped when naming.
const GENERIC_FOLDERS: &[&str] = &[
    "target", "debug", "release", "out", "dist", "app",
    "binaries", "win64", "win32", "x64", "x86", "bin", "bin64", "client", "content", "shipping",
    "game", "games", "release", "retail", "build", "engine", "saved", "data", "application",
    "program files", "program files (x86)", "programdata", "users", "appdata", "local", "locallow",
    "roaming", "programs", "steamapps", "common", "gog games", "epic games", "riot games", "ea games",
    "xboxgames", "windows", "system32", "syswow64", "downloads", "desktop", "documents", "temp", "tmp",
];

/// ProductName values that are too vague to use as a name.
const GENERIC_PRODUCTS: &[&str] = &[
    "", "client", "game", "shipping", "launcher", "unreal engine", "unity", "unity player", "application", "windows",
];

/// Windows shell processes: never counted and hidden from the Apps list.
const SYSTEM_EXES: &[&str] = &[
    "explorer.exe", "searchhost.exe", "searchapp.exe", "shellexperiencehost.exe",
    "startmenuexperiencehost.exe", "applicationframehost.exe", "textinputhost.exe", "sihost.exe",
    "runtimebroker.exe", "lockapp.exe", "ctfmon.exe", "dwm.exe", "taskmgr.exe", "widgets.exe",
    "shellhost.exe", "logonui.exe", "winlogon.exe", "csrss.exe",
];

fn norm(path: &str) -> String {
    path.to_lowercase().replace('/', "\\")
}

/// File name part of a path, lowercased: "C:\Games\Hades\Hades.exe" -> "hades.exe"
pub fn exe_key(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

pub fn is_system_exe(exe: &str) -> bool {
    let e = exe.to_lowercase();
    // Never track the tracker itself (including downloaded copies named "pc-time-tracker (4).exe").
    e.starts_with("pc-time-tracker") || e.starts_with("pc_time_tracker") || SYSTEM_EXES.contains(&e.as_str())
}

/// Browsers, chat, media and everyday tools. Going fullscreen does not make these games.
const KNOWN_APPS: &[&str] = &[
    "chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "vivaldi.exe",
    "discord.exe", "spotify.exe", "vlc.exe", "teams.exe", "ms-teams.exe", "zoom.exe", "slack.exe",
    "code.exe", "notepad.exe", "windowsterminal.exe", "steam.exe", "steamwebhelper.exe",
    "obs64.exe", "obs.exe",
];

pub fn is_known_app(exe: &str) -> bool {
    KNOWN_APPS.contains(&exe.to_lowercase().as_str())
}

/// True if the install path looks like a game (library, known title, or Unreal shipping build).
pub fn is_game_path(path: &str) -> bool {
    let p = norm(path);
    if NOT_GAMES.iter().any(|m| p.contains(*m)) {
        return false;
    }
    KNOWN_GAMES.iter().any(|(k, _)| p.contains(*k))
        || GAME_LIBRARIES.iter().any(|m| p.contains(*m))
        || (p.contains("\\binaries\\win64\\") && p.ends_with("-win64-shipping.exe"))
}

fn is_game_library(path: &str) -> bool {
    let p = norm(path);
    !NOT_GAMES.iter().any(|m| p.contains(*m)) && GAME_LIBRARIES.iter().any(|m| p.contains(*m))
}

fn known_name(path: &str) -> Option<String> {
    let p = norm(path);
    KNOWN_GAMES.iter().find(|(k, _)| p.contains(*k)).map(|(_, n)| n.to_string())
}

/// "Client-Win64-Shipping.exe" -> "Client", "hades.exe" -> "Hades"
pub fn clean_stem(exe: &str) -> String {
    let mut s = if exe.to_lowercase().ends_with(".exe") {
        exe[..exe.len() - 4].to_string()
    } else {
        exe.to_string()
    };
    let lower = s.to_lowercase();
    for suf in ["-win64-shipping", "-win64", "-shipping", "_x64"] {
        if lower.ends_with(suf) && s.len() > suf.len() {
            s.truncate(s.len() - suf.len());
            break;
        }
    }
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => exe.to_string(),
    }
}

/// The nearest folder name that actually says something about the program.
/// "...\Wuthering Waves Game\Client\Binaries\Win64\Client-Win64-Shipping.exe" -> "Wuthering Waves Game"
pub fn folder_hint(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    parts[..parts.len() - 1]
        .iter()
        .rev()
        .find(|p| {
            let l = p.to_lowercase();
            !(l.ends_with(':') || l.ends_with(".exe") || l.starts_with("app-") || GENERIC_FOLDERS.contains(&l.as_str()))
        })
        .map(|p| p.to_string())
}

/// Fast, offline name. Used for migrations and as a fallback.
pub fn quick_name(path: &str, exe: &str) -> String {
    if let Some(n) = known_name(path) {
        return n;
    }
    if path.is_empty() {
        return clean_stem(exe);
    }
    folder_hint(path).unwrap_or_else(|| clean_stem(exe))
}

fn good_product(raw: &str) -> Option<String> {
    let clean: String = raw.chars().filter(|c| *c != '®' && *c != '™').collect();
    let clean = clean.trim().to_string();
    let l = clean.to_lowercase();
    let generic = clean.is_empty()
        || GENERIC_PRODUCTS.contains(&l.as_str())
        || (l.starts_with("microsoft") && l.contains("windows"));
    if generic { None } else { Some(clean) }
}

/// Asks Windows for the ProductName and FileDescription of an exe (PowerShell, no window).
fn version_names(path: &str) -> (String, String) {
    let script = format!(
        "$v = (Get-Item -LiteralPath '{}' -ErrorAction Stop).VersionInfo; Write-Output $v.ProductName; Write-Output $v.FileDescription",
        path.replace('\'', "''")
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script.as_str()])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(out) = out else {
        return (String::new(), String::new());
    };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut lines = text.lines().map(|l| l.trim().to_string());
    (lines.next().unwrap_or_default(), lines.next().unwrap_or_default())
}

/// Best name for a NEW program. Game libraries prefer the folder name; everything else
/// prefers the program's own ProductName.
pub fn resolve_name(path: &str, exe: &str) -> String {
    if let Some(n) = known_name(path) {
        return n;
    }
    if path.is_empty() {
        return clean_stem(exe);
    }
    if is_game_library(path) {
        if let Some(h) = folder_hint(path) {
            return h;
        }
    }
    let (product, description) = version_names(path);
    if let Some(p) = good_product(&product).or_else(|| good_product(&description)) {
        return p;
    }
    folder_hint(path).unwrap_or_else(|| clean_stem(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_key_takes_file_name() {
        assert_eq!(exe_key(r"C:\Games\Hades\Hades.exe"), "hades.exe");
        assert_eq!(exe_key("chrome.exe"), "chrome.exe");
    }

    #[test]
    fn wuthering_waves_is_named_and_is_a_game() {
        let p = r"C:\Program Files\Wuthering Waves\Wuthering Waves Game\Client\Binaries\Win64\Client-Win64-Shipping.exe";
        assert!(is_game_path(p));
        assert_eq!(quick_name(p, "client-win64-shipping.exe"), "Wuthering Waves");
    }

    #[test]
    fn unreal_shipping_builds_are_games_without_a_known_name() {
        let p = r"D:\Games\SomeIndie\SomeIndie\Binaries\Win64\SomeIndie-Win64-Shipping.exe";
        assert!(is_game_path(p));
        assert_eq!(quick_name(p, "someindie-win64-shipping.exe"), "SomeIndie");
    }

    #[test]
    fn launchers_are_not_games() {
        assert!(!is_game_path(r"C:\Program Files\Epic Games\Launcher\Portal\Binaries\EpicGamesLauncher.exe"));
        assert!(!is_game_path(r"C:\Riot Games\Riot Client\RiotClientServices.exe"));
        assert!(!is_game_path(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
    }

    #[test]
    fn steam_games_use_folder_name() {
        let p = r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe";
        assert!(is_game_path(p));
        assert_eq!(quick_name(p, "hades.exe"), "Hades");
    }

    #[test]
    fn normal_programs_are_named_from_folder_or_file() {
        assert_eq!(quick_name(r"C:\Windows\System32\notepad.exe", "notepad.exe"), "Notepad");
        assert_eq!(quick_name(r"C:\Program Files\Google\Chrome\Application\chrome.exe", "chrome.exe"), "Chrome");
        assert_eq!(clean_stem("Client-Win64-Shipping.exe"), "Client");
    }

    #[test]
    fn system_processes_are_recognised() {
        assert!(is_system_exe("Explorer.exe"));
        assert!(!is_system_exe("chrome.exe"));
    }
}
