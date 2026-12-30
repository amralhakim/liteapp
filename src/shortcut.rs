use crate::config::icons_dir;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Download a crisp 128px PNG favicon for `host` and wrap it as a native Windows `.ico` file.
/// Returns `(ico_path_string, base64_png_data_url)`.
pub fn fetch_and_save_icon(slug: &str, host: &str) -> (String, String) {
    let ico_path = icons_dir().join(format!("{}.ico", slug));
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(4))
        .build();

    let s2_url = format!("https://www.google.com/s2/favicons?domain={}&sz=128", host);
    if let Ok(resp) = agent.get(&s2_url).call() {
        let mut bytes = Vec::new();
        if resp.into_reader().read_to_end(&mut bytes).is_ok() && bytes.len() > 64 {
            let is_png = bytes.starts_with(&[0x89, b'P', b'N', b'G']);
            if is_png {
                let ico_bytes = wrap_png_as_ico(&bytes);
                if fs::write(&ico_path, &ico_bytes).is_ok() {
                    let data_url = format!("data:image/png;base64,{}", b64_encode(&bytes));
                    return (ico_path.to_string_lossy().to_string(), data_url);
                }
            } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
                if fs::write(&ico_path, &bytes).is_ok() {
                    let data_url = format!("data:image/x-icon;base64,{}", b64_encode(&bytes));
                    return (ico_path.to_string_lossy().to_string(), data_url);
                }
            }
        }
    }

    // Fallback: direct /favicon.ico
    let direct = format!("https://{}/favicon.ico", host);
    if let Ok(resp) = agent.get(&direct).call() {
        let mut bytes = Vec::new();
        if resp.into_reader().read_to_end(&mut bytes).is_ok() && bytes.len() > 64 {
            if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                let ico_bytes = wrap_png_as_ico(&bytes);
                if fs::write(&ico_path, &ico_bytes).is_ok() {
                    let data_url = format!("data:image/png;base64,{}", b64_encode(&bytes));
                    return (ico_path.to_string_lossy().to_string(), data_url);
                }
            } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
                if fs::write(&ico_path, &bytes).is_ok() {
                    let data_url = format!("data:image/x-icon;base64,{}", b64_encode(&bytes));
                    return (ico_path.to_string_lossy().to_string(), data_url);
                }
            }
        }
    }

    (String::new(), String::new())
}

/// Wraps a raw PNG byte buffer into a valid Windows Vista+ PNG-compressed `.ico` container.
fn wrap_png_as_ico(png: &[u8]) -> Vec<u8> {
    let (w, h) = if png.len() >= 24 && &png[12..16] == b"IHDR" {
        let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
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

/// Quick HTML `<title>` fetch with 2.5s timeout.
pub fn fetch_page_title(url: &str) -> Option<String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(2500))
        .build();
    let resp = agent
        .get(url)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .call()
        .ok()?;
    let mut buf = vec![0u8; 16384];
    let n = resp.into_reader().read(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf[..n]);
    let lower = text.to_lowercase();
    let start = lower.find("<title")?;
    let gt = lower[start..].find('>')? + start + 1;
    let end = lower[gt..].find("</title>")? + gt;
    let raw = text[gt..end].trim();
    // Clean common suffixes like " - Play Chess Online"
    let clean = raw
        .replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'");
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
