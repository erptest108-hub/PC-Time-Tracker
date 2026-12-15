//! Helpers that work out an app's identity and whether it looks like a game.
//! Everything here is pure string logic, so it's easy to test and extend.

/// Folder fragments that almost always mean "this is an installed game".
const GAME_MARKERS: &[&str] = &[
    "\\steamapps\\common\\",
    "\\gog games\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\xboxgames\\",
    "\\epic games\\",
];

/// The file name part of a path, lowercased. Used as the unique key for an app.
/// "C:\Games\Hades\Hades.exe" -> "hades.exe"
pub fn exe_key(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_lowercase()
}

/// True if the install path looks like a game library (Steam, Epic, GOG, EA, Xbox...).
pub fn is_game_path(path: &str) -> bool {
    let p = path.to_lowercase().replace('/', "\\");
    // The Epic Games *launcher* lives under "Epic Games\Launcher" - it isn't a game.
    if p.contains("\\epic games\\launcher\\") {
        return false;
    }
    GAME_MARKERS.iter().any(|m| p.contains(m))
}

/// A friendly name. For Steam installs we use the game's folder name
/// ("...\steamapps\common\Hades\Hades.exe" -> "Hades"), otherwise the exe name.
pub fn display_name(path: &str, exe: &str) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).collect();
    if let Some(i) = parts.iter().position(|p| p.eq_ignore_ascii_case("common")) {
        if i > 0 && parts[i - 1].eq_ignore_ascii_case("steamapps") && i + 1 < parts.len() {
            return parts[i + 1].to_string();
        }
    }
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => exe.to_string(),
    }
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
    fn detects_common_game_libraries() {
        assert!(is_game_path(r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe"));
        assert!(is_game_path(r"C:\Program Files\Epic Games\Fortnite\FortniteGame.exe"));
        assert!(!is_game_path(r"C:\Program Files\Epic Games\Launcher\Portal\Binaries\EpicGamesLauncher.exe"));
        assert!(!is_game_path(r"C:\Program Files\Google\Chrome\chrome.exe"));
    }

    #[test]
    fn steam_games_use_folder_name() {
        assert_eq!(
            display_name(r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe", "hades.exe"),
            "Hades"
        );
        assert_eq!(display_name(r"C:\Tools\notepad.exe", "notepad.exe"), "Notepad");
    }
}
