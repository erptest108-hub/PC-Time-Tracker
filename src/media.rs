//! Pictures for games and apps: custom covers, cover lookup (Steam, then SteamGridDB),
//! and program icons. Network access happens only when the user clicks "Find cover online".
//! Requests go through PowerShell to public endpoints; nothing else leaves this PC.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const COVER_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];

pub fn media_dir(data_dir: &Path) -> PathBuf {
    let d = data_dir.join("media");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn cover_path(data_dir: &Path, id: i64) -> Option<PathBuf> {
    let d = data_dir.join("media");
    COVER_EXTS
        .iter()
        .map(|e| d.join(format!("cover_{id}.{e}")))
        .find(|p| p.exists())
}

pub fn icon_path(data_dir: &Path, id: i64) -> PathBuf {
    media_dir(data_dir).join(format!("icon_{id}.png"))
}

pub fn remove_cover(data_dir: &Path, id: i64) {
    let d = data_dir.join("media");
    for e in COVER_EXTS {
        let _ = std::fs::remove_file(d.join(format!("cover_{id}.{e}")));
    }
}

/// Copies a user-chosen picture in as this game's cover.
pub fn import_cover(src: &Path, data_dir: &Path, id: i64) -> Result<PathBuf, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    if !COVER_EXTS.contains(&ext.as_str()) {
        return Err("Pick a PNG, JPG, WEBP or BMP image".into());
    }
    remove_cover(data_dir, id);
    let dest = media_dir(data_dir).join(format!("cover_{id}.{ext}"));
    std::fs::copy(src, &dest).map(|_| dest).map_err(|e| e.to_string())
}

/// file:// address the image loader understands (Windows paths with forward slashes).
pub fn uri(path: &Path) -> String {
    format!("file://{}", path.display().to_string().replace('\\', "/"))
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

fn run_ps(script: &str) -> Result<String, String> {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        Err(err.lines().next().unwrap_or("PowerShell failed").trim().to_string())
    }
}

/// Saves the program's own icon (from its .exe) as a PNG.
pub fn extract_icon(exe: &Path, out: &Path) -> Result<String, String> {
    let script = format!(
        "Add-Type -AssemblyName System.Drawing; \
         $i = [System.Drawing.Icon]::ExtractAssociatedIcon('{}'); \
         if ($i -eq $null) {{ throw 'no icon in this program' }}; \
         $i.ToBitmap().Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); 'ok'",
        ps_quote(&exe.display().to_string()),
        ps_quote(&out.display().to_string())
    );
    run_ps(&script)?;
    if out.exists() { Ok("icon".into()) } else { Err("no icon saved".into()) }
}

/// Steam store search. Refuses a match whose title is clearly a different game.
fn fetch_steam_cover(term: &str, out: &Path) -> Result<String, String> {
    let script = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $term = [uri]::EscapeDataString('{t}'); \
         $r = Invoke-RestMethod -UseBasicParsing -Uri ('https://store.steampowered.com/api/storesearch/?term=' + $term + '&l=english&cc=US'); \
         if (-not $r.items -or $r.items.Count -eq 0) {{ throw 'not on Steam' }}; \
         $it = $r.items[0]; \
         $want = ('{t}' -replace '[^A-Za-z0-9]', '').ToLower(); \
         $got = ($it.name -replace '[^A-Za-z0-9]', '').ToLower(); \
         if ($got -ne $want -and -not $got.Contains($want) -and -not $want.Contains($got)) {{ throw ('closest Steam match is ' + $it.name) }}; \
         try {{ Invoke-WebRequest -UseBasicParsing -Uri ('https://cdn.akamai.steamstatic.com/steam/apps/' + $it.id + '/library_600x900_2x.jpg') -OutFile '{o}' }} \
         catch {{ Invoke-WebRequest -UseBasicParsing -Uri ('https://cdn.akamai.steamstatic.com/steam/apps/' + $it.id + '/header.jpg') -OutFile '{o}' }}; \
         Write-Output $it.name",
        t = ps_quote(term),
        o = ps_quote(&out.display().to_string())
    );
    let name = run_ps(&script)?;
    if out.exists() { Ok(name) } else { Err("download failed".into()) }
}

/// SteamGridDB (free account + API key). Covers most games, including non-Steam ones.
fn steamgriddb_cover(term: &str, key: &str, out: &Path) -> Result<String, String> {
    let script = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $h = @{{ Authorization = 'Bearer {k}' }}; \
         $s = Invoke-RestMethod -UseBasicParsing -Headers $h -Uri ('https://www.steamgriddb.com/api/v2/search/autocomplete/' + [uri]::EscapeDataString('{t}')); \
         if (-not $s.data -or $s.data.Count -eq 0) {{ throw 'not found on SteamGridDB' }}; \
         $g = $s.data[0]; \
         $r = Invoke-RestMethod -UseBasicParsing -Headers $h -Uri ('https://www.steamgriddb.com/api/v2/grids/game/' + $g.id + '?dimensions=600x900&nsfw=false&humor=false'); \
         if (-not $r.data -or $r.data.Count -eq 0) {{ throw 'SteamGridDB has no portrait art for this game' }}; \
         Invoke-WebRequest -UseBasicParsing -Uri $r.data[0].url -OutFile '{o}'; \
         Write-Output $g.name",
        k = ps_quote(key),
        t = ps_quote(term),
        o = ps_quote(&out.display().to_string())
    );
    let name = run_ps(&script)?;
    if out.exists() { Ok(name) } else { Err("download failed".into()) }
}

/// Steam first; SteamGridDB when a key is set. Returns a label saying where the cover came from.
pub fn find_cover(term: &str, out: &Path, sgdb_key: &str) -> Result<String, String> {
    match fetch_steam_cover(term, out) {
        Ok(name) => Ok(format!("{name} (Steam)")),
        Err(steam_err) => {
            let key = sgdb_key.trim();
            if key.is_empty() {
                return Err(format!(
                    "{steam_err}. For games outside Steam, add a free SteamGridDB key in Appearance > Cover sources"
                ));
            }
            steamgriddb_cover(term, key, out).map(|name| format!("{name} (SteamGridDB)"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_addresses_use_forward_slashes() {
        assert_eq!(
            uri(Path::new(r"C:\Users\me\AppData\Roaming\PCTimeTracker\media\cover_1.png")),
            "file://C:/Users/me/AppData/Roaming/PCTimeTracker/media/cover_1.png"
        );
    }

    #[test]
    fn single_quotes_are_doubled_for_powershell() {
        assert_eq!(ps_quote("Baldur's Gate"), "Baldur''s Gate");
    }
}
