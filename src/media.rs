//! Media & artwork engine: app emblem rendering, Windows .exe icon extraction,
//! dominant color extraction, JPEG cover compression, and multi-source online
//! PC game cover discovery (SteamGridDB + Epic Games Store + Wikipedia + Steam CDN).

use eframe::egui::{self, pos2, Color32, Pos2, Shape, Stroke};
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const USER_AGENT: &str = "PCTimeTracker/1.5.1 (Windows Desktop Game Library)";

static COLOR_CACHE: Mutex<Option<HashMap<PathBuf, Color32>>> = Mutex::new(None);

#[derive(Clone, Debug)]
pub struct CoverCandidate {
    pub source: String,
    pub label: String,
    pub url: String,
}

pub fn media_dir(data_dir: &Path) -> PathBuf {
    let d = data_dir.join("media");
    let _ = fs::create_dir_all(&d);
    d
}

pub fn icon_path(data_dir: &Path, id: i64) -> PathBuf {
    media_dir(data_dir).join(format!("icon_{id}.png"))
}

pub fn cover_path(data_dir: &Path, id: i64) -> Option<PathBuf> {
    let dir = media_dir(data_dir);
    for ext in ["jpg", "png", "jpeg", "webp", "bmp"] {
        let p = dir.join(format!("cover_{id}.{ext}"));
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn remove_cover(data_dir: &Path, id: i64) {
    let dir = media_dir(data_dir);
    for ext in ["jpg", "png", "jpeg", "webp", "bmp"] {
        let p = dir.join(format!("cover_{id}.{ext}"));
        invalidate_color(&p);
        let _ = fs::remove_file(p);
    }
}

pub fn uri(path: &Path) -> String {
    format!("file://{}", path.to_string_lossy().replace('\\', "/"))
}

/// Decodes any image from its magic bytes and saves a compact JPEG, returning (width, height).
pub fn save_optimized_jpeg_dims(src: &Path, dst: &Path, max_w: u32, max_h: u32, quality: u8) -> Result<(u32, u32), String> {
    let bytes = fs::read(src).map_err(|e| format!("Read error: {e}"))?;
    if bytes.len() < 128 {
        return Err("Empty or invalid image response".to_string());
    }
    let img = image::load_from_memory(&bytes).map_err(|e| format!("Could not decode image: {e}"))?;
    let dims = (img.width(), img.height());
    let resized = if img.width() > max_w || img.height() > max_h {
        img.thumbnail(max_w, max_h)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut file = fs::File::create(dst).map_err(|e| e.to_string())?;
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, quality);
    enc.encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok(dims)
}

pub fn save_optimized_jpeg(src: &Path, dst: &Path, max_w: u32, max_h: u32, quality: u8) -> Result<(), String> {
    save_optimized_jpeg_dims(src, dst, max_w, max_h, quality).map(|_| ())
}

pub fn import_cover(src: &Path, data_dir: &Path, id: i64) -> Result<PathBuf, String> {
    remove_cover(data_dir, id);
    let out = media_dir(data_dir).join(format!("cover_{id}.jpg"));
    save_optimized_jpeg(src, &out, 600, 900, 88)?;
    Ok(out)
}

/// Renders a crisp 64x64 RGBA window/taskbar icon matching the PC Time Tracker chronometer emblem.
pub fn window_icon() -> egui::IconData {
    for candidate in ["logo.png", "icon.png", "assets/logo.png", "assets/icon.png"] {
        let p = Path::new(candidate);
        if p.exists() {
            if let Ok(bytes) = fs::read(p) {
                if let Ok(img) = image::load_from_memory(&bytes) {
                    let rgba = img.resize_exact(64, 64, image::imageops::FilterType::Lanczos3).to_rgba8();
                    return egui::IconData {
                        rgba: rgba.into_raw(),
                        width: 64,
                        height: 64,
                    };
                }
            }
        }
    }

    let w = 64u32;
    let h = 64u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let cx = 31.5_f32;
    let cy = 31.5_f32;

    for y in 0..h {
        for x in 0..w {
            let px = x as f32;
            let py = y as f32;
            let dx = (px - cx).abs() - 18.0;
            let dy = (py - cy).abs() - 18.0;
            let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - 12.0;

            let idx = ((y * w + x) * 4) as usize;
            if outside <= 0.5 {
                let alpha = ((0.5 - outside).clamp(0.0, 1.0) * 255.0) as u8;
                let dist = (px - cx).hypot(py - cy);
                let ang = (py - cy).atan2(px - cx);

                let mut col = [18u8, 22u8, 33u8, alpha];
                if (dist - 19.5).abs() <= 2.4 {
                    if ang > -1.6 && ang < 1.3 {
                        col = [88u8, 101u8, 242u8, alpha];
                    } else {
                        col = [56u8, 189u8, 248u8, alpha];
                    }
                }

                let on_v = (px - cx).abs() <= 1.7 && py >= cy - 12.5 && py <= cy + 1.5;
                let proj = (px - cx) * 0.86 + (py - cy) * (-0.5);
                let perp = (-(px - cx) * (-0.5) + (py - cy) * 0.86).abs();
                let on_h = perp <= 1.6 && proj >= -1.0 && proj <= 10.5;
                if on_v || on_h || dist <= 3.0 {
                    col = [248u8, 250u8, 252u8, alpha];
                }

                rgba[idx..idx + 4].copy_from_slice(&col);
            }
        }
    }

    egui::IconData { rgba, width: w, height: h }
}

pub fn paint_app_logo(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    accent: Color32,
    secondary: Color32,
    time: f32,
    animate: bool,
) {
    painter.circle_filled(center, radius, Color32::from_rgb(20, 24, 34));
    painter.circle_stroke(center, radius, Stroke::new(1.5_f32, Color32::from_white_alpha(30)));

    let ring_r = radius * 0.72;
    painter.circle_stroke(center, ring_r, Stroke::new(2.2_f32, Color32::from_white_alpha(26)));

    let steps = 28;
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * 0.68;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + sweep * (i as f32 / steps as f32);
            pos2(center.x + ring_r * a.cos(), center.y + ring_r * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(2.4_f32, accent)));

    let min_angle = if animate { -1.2 + time * 0.45 } else { -1.1 };
    let hr_angle: f32 = 0.35;
    painter.line_segment(
        [center, pos2(center.x + radius * 0.48 * min_angle.cos(), center.y + radius * 0.48 * min_angle.sin())],
        Stroke::new(1.8_f32, Color32::WHITE),
    );
    painter.line_segment(
        [center, pos2(center.x + radius * 0.36 * hr_angle.cos(), center.y + radius * 0.36 * hr_angle.sin())],
        Stroke::new(2.0_f32, secondary),
    );
    painter.circle_filled(center, 2.0, accent);
}

pub fn invalidate_color(path: &Path) {
    if let Ok(mut guard) = COLOR_CACHE.lock() {
        if let Some(map) = guard.as_mut() {
            map.remove(path);
        }
    }
}

pub fn dominant_color(path: &Path) -> Option<Color32> {
    if let Ok(mut guard) = COLOR_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        if let Some(&c) = map.get(path) {
            return Some(c);
        }
    }
    let bytes = fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.thumbnail(32, 32).to_rgb8();
    let (mut r_sum, mut g_sum, mut b_sum, mut weight_sum) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    for px in img.pixels() {
        let [r, g, b] = px.0;
        let max = r.max(g).max(b) as f32;
        let min = r.min(g).min(b) as f32;
        if max < 28.0 || min > 235.0 {
            continue;
        }
        let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
        let w = 0.25 + sat * sat * 2.5;
        r_sum += r as f32 * w;
        g_sum += g as f32 * w;
        b_sum += b as f32 * w;
        weight_sum += w;
    }
    if weight_sum <= 0.01 {
        return None;
    }
    let col = Color32::from_rgb(
        (r_sum / weight_sum).clamp(40.0, 250.0) as u8,
        (g_sum / weight_sum).clamp(40.0, 250.0) as u8,
        (b_sum / weight_sum).clamp(40.0, 250.0) as u8,
    );
    if let Ok(mut guard) = COLOR_CACHE.lock() {
        guard.get_or_insert_with(HashMap::new).insert(path.to_path_buf(), col);
    }
    Some(col)
}

pub fn extract_icon(exe: &Path, out: &Path) -> Result<String, String> {
    if !exe.exists() {
        return Err("Executable not found".to_string());
    }
    let ps = format!(
        "Add-Type -AssemblyName System.Drawing; \
         $ico = [System.Drawing.Icon]::ExtractAssociatedIcon('{}'); \
         if ($ico) {{ $bmp = $ico.ToBitmap(); $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); $ico.Dispose() }}",
        exe.to_string_lossy().replace('\'', "''"),
        out.to_string_lossy().replace('\'', "''")
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() && out.exists() {
        Ok("icon".to_string())
    } else {
        Err("No icon".to_string())
    }
}

fn curl_get(url: &str, bearer: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-sSL", "--ssl-no-revoke", "--max-time", "12", "-A", USER_AGENT]);
    if let Some(tok) = bearer {
        if !tok.trim().is_empty() {
            cmd.args(["-H", &format!("Authorization: Bearer {}", tok.trim())]);
        }
    }
    cmd.arg(url).creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err("Network request failed".to_string())
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Cleans executable, shipping binary, and launcher names into clean game titles
/// (e.g. "SilverPalaceGlobalLauncher.exe" -> "Silver Palace", "WutheringWaves.exe" -> "Wuthering Waves").
pub fn clean_search_term(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.to_lowercase().ends_with(".exe") {
        s.truncate(s.len() - 4);
    }
    for suffix in ["-Win64-Shipping", "_Win64_Shipping", "-Win64", "_Win64", "-x64", "_x64", "Shipping"] {
        if let Some(idx) = s.to_lowercase().find(&suffix.to_lowercase()) {
            s.truncate(idx);
        }
    }
    s = s.replace(['_', '-'], " ");

    // Split CamelCase before stripping trailing launcher words
    let mut spaced = String::with_capacity(s.len() + 8);
    let chars: Vec<char> = s.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0 && ch.is_uppercase() && chars[i - 1].is_lowercase() {
            spaced.push(' ');
        }
        spaced.push(ch);
    }

    let noise = ["launcher", "global", "client", "updater", "bootstrap", "patcher", "setup", "x64", "x86", "win64"];
    let mut words: Vec<&str> = spaced.split_whitespace().collect();
    while words.len() > 1 {
        let last = words.last().unwrap().to_lowercase();
        if noise.contains(&last.as_str()) {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

fn normalize_tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && *w != "the" && *w != "a" && *w != "of" && *w != "video" && *w != "game")
        .map(|w| w.to_string())
        .collect()
}

fn title_matches(query: &str, candidate_title: &str) -> bool {
    let q_toks = normalize_tokens(query);
    let c_toks = normalize_tokens(candidate_title);
    if q_toks.is_empty() || c_toks.is_empty() {
        return false;
    }
    let matched = q_toks.iter().filter(|qt| c_toks.iter().any(|ct| ct == *qt)).count();
    matched * 2 >= q_toks.len()
}

fn extract_json_numbers(json: &str, key: &str, limit: usize) -> Vec<String> {
    let needle = format!("\"{key}\":");
    let mut res = Vec::new();
    let mut idx = 0;
    while let Some(pos) = json[idx..].find(&needle) {
        let start = idx + pos + needle.len();
        let rest = json[start..].trim_start();
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && !res.contains(&digits) {
            res.push(digits);
            if res.len() >= limit {
                break;
            }
        }
        idx = start;
    }
    res
}

fn read_json_string_at(json: &str, start: usize) -> Option<(String, usize)> {
    let mut end = start;
    let bytes = json.as_bytes();
    while end < bytes.len() {
        if bytes[end] == b'"' && (end == start || bytes[end - 1] != b'\\') {
            break;
        }
        end += 1;
    }
    if end > start && end < bytes.len() {
        let val = json[start..end].replace("\\/", "/").replace("\\u0026", "&");
        Some((val, end + 1))
    } else {
        None
    }
}

fn extract_json_strings(json: &str, key: &str, limit: usize) -> Vec<String> {
    let needle = format!("\"{key}\":\"");
    let mut res = Vec::new();
    let mut idx = 0;
    while let Some(pos) = json[idx..].find(&needle) {
        let start = idx + pos + needle.len();
        if let Some((val, next)) = read_json_string_at(json, start) {
            if !res.contains(&val) {
                res.push(val);
                if res.len() >= limit {
                    break;
                }
            }
            idx = next;
        } else {
            idx = start;
        }
    }
    res
}

fn push_unique(list: &mut Vec<CoverCandidate>, cand: CoverCandidate) {
    if !cand.url.starts_with("http") {
        return;
    }
    if !list.iter().any(|existing| existing.url == cand.url) {
        list.push(cand);
    }
}

/// Searches SteamGridDB + Epic Games Store (Vertical OfferImageTall) + Wikipedia Game Key Art + Steam Store CDN.
pub fn search_covers(raw_term: &str, sgdb_key: &str) -> Result<Vec<CoverCandidate>, String> {
    let term = clean_search_term(raw_term);
    let q = url_encode(&term);
    let mut candidates = Vec::new();

    // 1. SteamGridDB (Vertical 600x900 grids when user supplies an API key)
    if !sgdb_key.trim().is_empty() {
        let search_url = format!("https://www.steamgriddb.com/api/v2/search/autocomplete/{q}");
        if let Ok(body) = curl_get(&search_url, Some(sgdb_key)) {
            for gid in extract_json_numbers(&body, "id", 2) {
                let grids_url = format!(
                    "https://www.steamgriddb.com/api/v2/grids/game/{gid}?dimensions=600x900,342x482&limit=8"
                );
                if let Ok(gbody) = curl_get(&grids_url, Some(sgdb_key)) {
                    for (i, u) in extract_json_strings(&gbody, "url", 8).into_iter().enumerate() {
                        push_unique(
                            &mut candidates,
                            CoverCandidate {
                                source: "SteamGridDB".to_string(),
                                label: format!("SGDB Vertical #{}", i + 1),
                                url: u,
                            },
                        );
                    }
                }
            }
        }
    }

    // 2. Epic Games Store GraphQL Catalog (Keyless official 1200x1600 vertical OfferImageTall)
    let egs_query = format!(
        "{{Catalog{{searchStore(keywords:\"{}\",category:\"games/edition/base|bundles/games\",count:4,country:\"US\",locale:\"en-US\"){{elements{{title keyImages{{type url}}}}}}}}}}",
        term.replace('"', "")
    );
    let egs_url = format!("https://graphql.epicgames.com/graphql?query={}", url_encode(&egs_query));
    if let Ok(ebody) = curl_get(&egs_url, None) {
        let mut idx = 0;
        while let Some(pos) = ebody[idx..].find("\"title\":\"") {
            let t_start = idx + pos + 9;
            let Some((title, after_title)) = read_json_string_at(&ebody, t_start) else {
                idx = t_start;
                continue;
            };
            let slice_end = ebody[after_title..].find("\"title\":\"").map(|p| after_title + p).unwrap_or(ebody.len());
            let block = &ebody[after_title..slice_end];
            if title_matches(&term, &title) {
                // Prioritize vertical OfferImageTall first
                let mut k_idx = 0;
                while let Some(kp) = block[k_idx..].find("\"type\":\"") {
                    let type_start = k_idx + kp + 8;
                    let Some((img_type, after_type)) = read_json_string_at(block, type_start) else {
                        k_idx = type_start;
                        continue;
                    };
                    if let Some(up) = block[after_type..].find("\"url\":\"") {
                        let u_start = after_type + up + 7;
                        if let Some((img_url, after_url)) = read_json_string_at(block, u_start) {
                            if img_type == "OfferImageTall" || img_type == "DieselStoreFrontTall" {
                                push_unique(
                                    &mut candidates,
                                    CoverCandidate {
                                        source: "Epic Games".to_string(),
                                        label: format!("{title} (Vertical)"),
                                        url: img_url,
                                    },
                                );
                            }
                            k_idx = after_url;
                            continue;
                        }
                    }
                    k_idx = after_type;
                }
            }
            idx = slice_end;
        }
    }

    // 3. Steam Store Search -> Verified 600x900 Vertical Capsules + Store Banners
    let steam_search = format!("https://store.steampowered.com/api/storesearch/?term={q}&l=english&cc=US");
    if let Ok(sbody) = curl_get(&steam_search, None) {
        let mut idx = 0;
        let mut count = 0;
        while let Some(pos) = sbody[idx..].find("\"name\":\"") {
            let n_start = idx + pos + 8;
            let Some((sname, after_name)) = read_json_string_at(&sbody, n_start) else {
                idx = n_start;
                continue;
            };
            let next_item = sbody[after_name..].find("\"name\":\"").map(|p| after_name + p).unwrap_or(sbody.len());
            let item_slice = &sbody[after_name..next_item];
            if title_matches(&term, &sname) {
                if let Some(appid) = extract_json_numbers(item_slice, "id", 1).into_iter().next() {
                    count += 1;
                    push_unique(
                        &mut candidates,
                        CoverCandidate {
                            source: "Steam Grid".to_string(),
                            label: format!("{sname} (600×900)"),
                            url: format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"),
                        },
                    );
                    push_unique(
                        &mut candidates,
                        CoverCandidate {
                            source: "Steam HD".to_string(),
                            label: format!("{sname} (HD)"),
                            url: format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900_2x.jpg"),
                        },
                    );
                    push_unique(
                        &mut candidates,
                        CoverCandidate {
                            source: "Steam Banner".to_string(),
                            label: format!("{sname} (Banner)"),
                            url: format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg"),
                        },
                    );
                    if count >= 2 {
                        break;
                    }
                }
            }
            idx = next_item;
        }
    }

    // 4. Wikipedia Official Game Infobox Key Art (Covers brand-new & standalone PC games like Silver Palace)
    let wiki_search = format!(
        "https://en.wikipedia.org/w/api.php?action=query&generator=search&gsrsearch={}%20video%20game&gsrlimit=4&prop=pageimages&piprop=original%7Cthumbnail&pithumbsize=900&format=json",
        q
    );
    if let Ok(wbody) = curl_get(&wiki_search, None) {
        let mut idx = 0;
        while let Some(pos) = wbody[idx..].find("\"title\":\"") {
            let t_start = idx + pos + 9;
            let Some((wtitle, after_title)) = read_json_string_at(&wbody, t_start) else {
                idx = t_start;
                continue;
            };
            let slice_end = wbody[after_title..].find("\"title\":\"").map(|p| after_title + p).unwrap_or(wbody.len());
            let block = &wbody[after_title..slice_end];
            if title_matches(&term, &wtitle) {
                for src_url in extract_json_strings(block, "source", 2) {
                    let lower = src_url.to_lowercase();
                    if !lower.ends_with(".svg") && !lower.contains("commons-logo") && !lower.contains("question_book") {
                        push_unique(
                            &mut candidates,
                            CoverCandidate {
                                source: "Official Key Art".to_string(),
                                label: format!("{wtitle} (Key Art)"),
                                url: src_url,
                            },
                        );
                        break;
                    }
                }
            }
            idx = slice_end;
        }
    }

    if candidates.is_empty() {
        Err(format!("No official game artwork found for '{term}'"))
    } else {
        Ok(candidates)
    }
}

/// Downloads a specific cover URL, validates it via magic bytes, and compresses it to <=600x900 JPEG.
pub fn download_cover_url(url: &str, out: &Path) -> Result<String, String> {
    let tmp = out.with_extension("dl");
    let status = Command::new("curl.exe")
        .args(["-sSLf", "--ssl-no-revoke", "--max-time", "12", "-A", USER_AGENT, "-o"])
        .arg(&tmp)
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() || !tmp.exists() {
        let _ = fs::remove_file(&tmp);
        return Err("Image unavailable from source".to_string());
    }
    let res = save_optimized_jpeg_dims(&tmp, out, 600, 900, 88);
    let _ = fs::remove_file(&tmp);
    res?;
    Ok("online artwork".to_string())
}

/// One-click best-match downloader: prioritizes true vertical (height > width) game covers first.
pub fn find_cover(term: &str, out: &Path, sgdb_key: &str) -> Result<String, String> {
    let list = search_covers(term, sgdb_key)?;
    let fallback_tmp = out.with_extension("fb.jpg");
    let mut fallback_source: Option<String> = None;

    for item in list {
        let probe = out.with_extension("probe");
        let ok = Command::new("curl.exe")
            .args(["-sSLf", "--ssl-no-revoke", "--max-time", "12", "-A", USER_AGENT, "-o"])
            .arg(&probe)
            .arg(&item.url)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok || !probe.exists() {
            let _ = fs::remove_file(&probe);
            continue;
        }
        if let Ok((w, h)) = save_optimized_jpeg_dims(&probe, out, 600, 900, 88) {
            let _ = fs::remove_file(&probe);
            // Ideal vertical poster (height >= width) -> accept immediately!
            if h >= w && h >= 280 {
                let _ = fs::remove_file(&fallback_tmp);
                return Ok(item.source);
            }
            // Otherwise keep the first valid banner/square image as backup if no portrait exists
            if fallback_source.is_none() && w >= 280 {
                let _ = fs::copy(out, &fallback_tmp);
                fallback_source = Some(item.source);
            }
        } else {
            let _ = fs::remove_file(&probe);
        }
    }

    if let Some(src) = fallback_source {
        if fallback_tmp.exists() {
            let _ = fs::rename(&fallback_tmp, out);
            return Ok(src);
        }
    }
    let _ = fs::remove_file(out);
    Err(format!("Could not find official cover for '{term}'"))
}