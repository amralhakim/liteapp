use crate::config::icons_dir;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
struct IconCandidate {
    url: String,
    declared_size: u32,
    rel_priority: u32,
}

#[derive(Debug, Default)]
pub struct SiteMetadata {
    pub title: Option<String>,
    pub icon_path: String,
    pub icon_data_url: String,
}

/// Fetches the website HTML once, parses `<title>`, `<link rel="apple-touch-icon|icon">`,
/// and `<link rel="manifest">` icons directly from the site, and downloads the sharpest valid
/// PNG/ICO icon as a native Windows `.ico` file.
pub fn fetch_site_metadata(slug: &str, url: &str, host: &str) -> SiteMetadata {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .redirects(5)
        .build();

    let mut base_url = url.to_string();
    let mut title = None;
    let mut candidates: Vec<IconCandidate> = Vec::new();
    let mut manifest_urls: Vec<String> = Vec::new();

    if let Ok(resp) = agent
        .get(url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .set("Accept-Language", "en-US,en;q=0.9")
        .call()
    {
        base_url = resp.get_url().to_string();
        let html = read_capped(resp.into_reader(), 262_144);
        title = parse_title(&html);
        let (links, manifests) = parse_html_icons(&html, &base_url);
        candidates.extend(links);
        manifest_urls.extend(manifests);
    }

    // Parse web app manifest(s) for high-res PWA icons (192/256/512 PNG)
    for m_url in manifest_urls.into_iter().take(2) {
        if let Ok(resp) = agent
            .get(&m_url)
            .set("User-Agent", USER_AGENT)
            .set("Accept", "application/manifest+json,application/json,*/*")
            .call()
        {
            let m_base = resp.get_url().to_string();
            let raw = read_capped(resp.into_reader(), 131_072);
            candidates.extend(parse_manifest_icons(&raw, &m_base));
        }
    }

    // Standard direct icon paths on the site itself
    let origin = extract_origin(&base_url).unwrap_or_else(|| format!("https://{}", host));
    for (path, prio, size) in [
        ("/apple-touch-icon.png", 60, 180),
        ("/apple-touch-icon-precomposed.png", 55, 180),
        ("/favicon.ico", 25, 32),
    ] {
        candidates.push(IconCandidate {
            url: format!("{}{}", origin, path),
            declared_size: size,
            rel_priority: prio,
        });
    }

    // Deduplicate and rank candidates: prefer larger sizes & crisp apple-touch/manifest PNGs
    candidates.sort_by(|a, b| {
        size_rank(b.declared_size)
            .cmp(&size_rank(a.declared_size))
            .then_with(|| b.rel_priority.cmp(&a.rel_priority))
    });

    let mut seen = HashSet::new();
    let mut best: Option<(u32, Vec<u8>, bool)> = None; // (score, raw_bytes, is_png)

    for cand in candidates {
        if !seen.insert(cand.url.clone()) {
            continue;
        }
        let lower = cand.url.to_lowercase();
        // Windows .ico expects PNG or ICO payloads — skip SVG/WebP/data URLs here
        if lower.starts_with("data:") || lower.ends_with(".svg") || lower.contains(".svg?") {
            continue;
        }
        if let Some((bytes, is_png, dim)) = download_valid_icon(&agent, &cand.url) {
            let score = score_downloaded_icon(dim, is_png);
            let is_better = match &best {
                Some((best_score, _, _)) => score > *best_score,
                None => true,
            };
            if is_better {
                best = Some((score, bytes, is_png));
            }
            // Stop early once we have a razor-sharp 128–512px PNG directly from the site
            if is_png && (128..=512).contains(&dim) {
                break;
            }
        }
        if seen.len() >= 10 && best.is_some() {
            break;
        }
    }

    // Last-resort fallback only if the site blocked scraping or exposed no valid PNG/ICO
    if best.is_none() {
        let s2_url = format!("https://www.google.com/s2/favicons?domain={}&sz=256", host);
        if let Some((bytes, is_png, dim)) = download_valid_icon(&agent, &s2_url) {
            best = Some((score_downloaded_icon(dim, is_png), bytes, is_png));
        }
    }

    let (icon_path, icon_data_url) = match best {
        Some((_, bytes, is_png)) => save_icon_bytes(slug, &bytes, is_png),
        None => (String::new(), String::new()),
    };

    SiteMetadata {
        title,
        icon_path,
        icon_data_url,
    }
}

fn read_capped(mut reader: impl Read, max_bytes: usize) -> String {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    while out.len() < max_bytes {
        let want = (max_bytes - out.len()).min(buf.len());
        match reader.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_origin(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let rest = &url[scheme_end + 3..];
    let authority_end = rest.find(&['/', '?', '#'][..]).unwrap_or(rest.len());
    Some(format!("{}://{}", &url[..scheme_end], &rest[..authority_end]))
}

fn resolve_url(href: &str, base_url: &str) -> Option<String> {
    let h = decode_html_entities(href.trim());
    if h.is_empty() {
        return None;
    }
    if h.starts_with("http://") || h.starts_with("https://") {
        return Some(h);
    }
    let origin = extract_origin(base_url)?;
    let scheme = origin.split("://").next().unwrap_or("https");
    if h.starts_with("//") {
        return Some(format!("{}:{}", scheme, h));
    }
    if h.starts_with('/') {
        return Some(format!("{}{}", origin, h));
    }
    // Relative path against base directory
    let clean_base = base_url.split(&['?', '#'][..]).next().unwrap_or(base_url);
    let dir = match clean_base.rfind('/') {
        Some(idx) if idx >= origin.len() => &clean_base[..=idx],
        _ => return Some(format!("{}/{}", origin, h)),
    };
    Some(format!("{}{}", dir, h))
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#x2F;", "/")
}

fn parse_title(html: &str) -> Option<String> {
    let lower = html.to_lowercase();
    let start = lower.find("<title")?;
    let gt = lower[start..].find('>')? + start + 1;
    let end = lower[gt..].find("</title>")? + gt;
    let clean = decode_html_entities(html[gt..end].trim());
    let short = clean
        .split(&['|', '—', '–'][..])
        .next()
        .unwrap_or(&clean)
        .trim();
    if short.is_empty() || short.len() > 48 {
        None
    } else {
        Some(short.to_string())
    }
}

fn parse_html_icons(html: &str, base_url: &str) -> (Vec<IconCandidate>, Vec<String>) {
    let mut icons = Vec::new();
    let mut manifests = Vec::new();
    let lower = html.to_lowercase();
    let mut cursor = 0;

    while let Some(rel_idx) = lower[cursor..].find("<link") {
        let start = cursor + rel_idx;
        let next_char = lower.as_bytes().get(start + 5).copied().unwrap_or(b' ');
        if !matches!(next_char, b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>') {
            cursor = start + 5;
            continue;
        }
        let Some(end_rel) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..=start + end_rel];
        cursor = start + end_rel + 1;

        let Some(rel_val) = extract_attr(tag, "rel") else {
            continue;
        };
        let rel_l = rel_val.to_lowercase();
        let Some(href_val) = extract_attr(tag, "href") else {
            continue;
        };
        let Some(abs_url) = resolve_url(&href_val, base_url) else {
            continue;
        };

        if rel_l.split_whitespace().any(|t| t == "manifest") {
            manifests.push(abs_url);
            continue;
        }

        let is_apple = rel_l.contains("apple-touch-icon");
        let is_icon = rel_l.split_whitespace().any(|t| t == "icon");
        if !is_apple && !is_icon {
            continue;
        }

        let declared_size = extract_attr(tag, "sizes")
            .map(|s| parse_max_size(&s))
            .unwrap_or(if is_apple { 180 } else { 0 });
        let type_val = extract_attr(tag, "type")
            .unwrap_or_default()
            .to_lowercase();
        if type_val.contains("svg") {
            continue;
        }

        let mut rel_priority = if is_apple {
            70
        } else if type_val.contains("png") {
            65
        } else {
            45
        };
        if abs_url.to_lowercase().contains(".png") {
            rel_priority += 10;
        }

        icons.push(IconCandidate {
            url: abs_url,
            declared_size,
            rel_priority,
        });
    }

    (icons, manifests)
}

fn parse_manifest_icons(raw: &str, manifest_url: &str) -> Vec<IconCandidate> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(arr) = val.get("icons").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(src) = item.get("src").and_then(|v| v.as_str()) else {
            continue;
        };
        let mime = item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        if mime.contains("svg") || mime.contains("webp") {
            continue;
        }
        let purpose = item
            .get("purpose")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        // Prefer standard icons over maskable-only icons when sizes match
        let is_maskable_only = purpose == "maskable";
        let declared_size = item
            .get("sizes")
            .and_then(|v| v.as_str())
            .map(parse_max_size)
            .unwrap_or(0);
        if let Some(abs_url) = resolve_url(src, manifest_url) {
            out.push(IconCandidate {
                url: abs_url,
                declared_size,
                rel_priority: if is_maskable_only { 55 } else { 80 },
            });
        }
    }
    out
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_lowercase();
    let needle = format!("{}=", name);
    let mut search_from = 0;
    while let Some(pos) = lower[search_from..].find(&needle) {
        let idx = search_from + pos;
        let prev = if idx > 0 {
            lower.as_bytes()[idx - 1]
        } else {
            b' '
        };
        if !matches!(prev, b' ' | b'\t' | b'\n' | b'\r') {
            search_from = idx + needle.len();
            continue;
        }
        let val_start = idx + needle.len();
        let rest = tag[val_start..].trim_start();
        let mut chars = rest.chars();
        let first = chars.next()?;
        if first == '"' || first == '\'' {
            let after_quote = &rest[first.len_utf8()..];
            let end = after_quote.find(first)?;
            return Some(after_quote[..end].to_string());
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(rest.len());
            return Some(rest[..end].to_string());
        }
    }
    None
}

fn parse_max_size(sizes: &str) -> u32 {
    let mut best = 0u32;
    for part in sizes.split_whitespace() {
        let p = part.to_lowercase();
        if let Some(w_str) = p.split('x').next() {
            if let Ok(w) = w_str.parse::<u32>() {
                best = best.max(w);
            }
        }
    }
    best
}

fn size_rank(dim: u32) -> u32 {
    match dim {
        128..=256 => 1000 + dim,
        257..=512 => 900 - (dim - 256) / 8,
        64..=127 => 700 + dim,
        32..=63 => 400 + dim,
        16..=31 => 200 + dim,
        0 => 300, // Unknown size — try it (could be 180px apple-touch-icon)
        _ => 100,
    }
}

fn score_downloaded_icon(dim: u32, is_png: bool) -> u32 {
    size_rank(dim) + if is_png { 40 } else { 0 }
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && bytes.starts_with(&[0x89, b'P', b'N', b'G']) && &bytes[12..16] == b"IHDR"
    {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    None
}

fn ico_max_dimension(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 22 || !bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return None;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut best = 0u32;
    for i in 0..count {
        let off = 6 + i * 16;
        if off + 2 > bytes.len() {
            break;
        }
        let w = if bytes[off] == 0 { 256 } else { bytes[off] as u32 };
        let h = if bytes[off + 1] == 0 {
            256
        } else {
            bytes[off + 1] as u32
        };
        best = best.max(w.max(h));
    }
    Some(best)
}

fn download_valid_icon(agent: &ureq::Agent, url: &str) -> Option<(Vec<u8>, bool, u32)> {
    let resp = agent
        .get(url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "image/png,image/x-icon,image/*,*/*;q=0.5")
        .call()
        .ok()?;
    let mut bytes = Vec::new();
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 8192];
    const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if bytes.len() + n > MAX_ICON_BYTES {
                    return None;
                }
                bytes.extend_from_slice(&buf[..n]);
            }
            Err(_) => return None,
        }
    }
    if bytes.len() < 64 {
        return None;
    }
    if let Some((w, h)) = png_dimensions(&bytes) {
        let dim = w.max(h);
        if dim < 16 {
            return None;
        }
        return Some((bytes, true, dim));
    }
    if let Some(dim) = ico_max_dimension(&bytes) {
        if dim < 16 {
            return None;
        }
        return Some((bytes, false, dim));
    }
    None
}

fn save_icon_bytes(slug: &str, bytes: &[u8], is_png: bool) -> (String, String) {
    let ico_path = icons_dir().join(format!("{}.ico", slug));
    if is_png {
        let ico_bytes = wrap_png_as_ico(bytes);
        if fs::write(&ico_path, &ico_bytes).is_ok() {
            let data_url = format!("data:image/png;base64,{}", b64_encode(bytes));
            return (ico_path.to_string_lossy().to_string(), data_url);
        }
    } else if fs::write(&ico_path, bytes).is_ok() {
        let data_url = format!("data:image/x-icon;base64,{}", b64_encode(bytes));
        return (ico_path.to_string_lossy().to_string(), data_url);
    }
    (String::new(), String::new())
}

/// Wraps a raw PNG byte buffer into a valid Windows Vista+ PNG-compressed `.ico` container.
fn wrap_png_as_ico(png: &[u8]) -> Vec<u8> {
    let (w, h) = if let Some((width, height)) = png_dimensions(png) {
        (
            if width >= 256 { 0u8 } else { width as u8 },
            if height >= 256 { 0u8 } else { height as u8 },
        )
    } else {
        (0u8, 0u8)
    };

    let mut out = Vec::with_capacity(22 + png.len());
    // ICONDIR
    out.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01, 0x00]);
    // ICONDIRENTRY
    out.push(w);
    out.push(h);
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bit count
    out.extend_from_slice(&(png.len() as u32).to_le_bytes()); // size
    out.extend_from_slice(&22u32.to_le_bytes()); // offset
    out.extend_from_slice(png);
    out
}

fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn desktop_shortcut_path(name: &str) -> PathBuf {
    let user = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(user)
        .join("Desktop")
        .join(format!("{}.lnk", sanitize_filename(name)))
}

pub fn start_menu_shortcut_path(name: &str) -> PathBuf {
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("LiteApp")
        .join(format!("{}.lnk", sanitize_filename(name)))
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

#[allow(dead_code)]
pub fn create_shortcut(
    lnk_path: &Path,
    exe_path: &Path,
    args: &str,
    icon_path: &str,
    description: &str,
) {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let esc = |s: &str| s.replace('\'', "''");
    let icon_line = if !icon_path.is_empty() && Path::new(icon_path).exists() {
        format!("$s.IconLocation = '{},0';", esc(icon_path))
    } else {
        format!("$s.IconLocation = '{},0';", esc(&exe_path.to_string_lossy()))
    };
    let ps = format!(
        "$w = New-Object -ComObject WScript.Shell; \
         $s = $w.CreateShortcut('{}'); \
         $s.TargetPath = '{}'; \
         $s.Arguments = '{}'; \
         $s.WorkingDirectory = '{}'; \
         $s.Description = '{}'; \
         {} \
         $s.Save()",
        esc(&lnk_path.to_string_lossy()),
        esc(&exe_path.to_string_lossy()),
        esc(args),
        esc(&exe_path
            .parent()
            .unwrap_or(Path::new("."))
            .to_string_lossy()),
        esc(description),
        icon_line
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn remove_shortcuts(name: &str) {
    let _ = fs::remove_file(desktop_shortcut_path(name));
    let _ = fs::remove_file(start_menu_shortcut_path(name));
}

pub fn open_external_url(url: &str) {
    let _ = Command::new("cmd.exe")
        .args(["/C", "start", "", url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}
