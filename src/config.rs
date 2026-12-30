use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub slug: String,
    pub name: String,
    pub url: String,
    pub host: String,
    #[serde(default)]
    pub eco_gpu: bool,
    #[serde(default = "default_true")]
    pub adblock: bool,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub icon_path: String,
    #[serde(default)]
    pub icon_data_url: String,
    #[serde(default)]
    pub created_at: u64,
}

fn default_true() -> bool {
    true
}
fn default_width() -> u32 {
    1240
}
fn default_height() -> u32 {
    820
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct AppRegistry {
    pub apps: Vec<AppEntry>,
}

pub fn base_dir() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(local).join("LiteApp");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn icons_dir() -> PathBuf {
    let dir = base_dir().join("icons");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn profiles_dir() -> PathBuf {
    let dir = base_dir().join("profiles");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn profile_dir_for(slug: &str) -> PathBuf {
    let dir = profiles_dir().join(slug);
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn registry_path() -> PathBuf {
    base_dir().join("apps.json")
}

pub fn load_registry() -> AppRegistry {
    let path = registry_path();
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_registry(reg: &AppRegistry) {
    let path = registry_path();
    if let Ok(json) = serde_json::to_string_pretty(reg) {
        let _ = fs::write(path, json);
    }
}

pub fn normalize_url(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{}", trimmed)
    };
    let host = extract_host(&with_scheme);
    (with_scheme, host)
}

pub fn extract_host(url: &str) -> String {
    let without_scheme = url
        .split("://")
        .nth(1)
        .unwrap_or(url);
    let authority = without_scheme
        .split(&['/', '?', '#'][..])
        .next()
        .unwrap_or(without_scheme);
    let host_no_port = authority.split(':').next().unwrap_or(authority);
    host_no_port.to_lowercase()
}

pub fn root_domain(host: &str) -> String {
    let clean = host.strip_prefix("www.").unwrap_or(host);
    let parts: Vec<&str> = clean.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        clean.to_string()
    }
}

pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "webapp".to_string()
    } else {
        trimmed
    }
}

pub fn pretty_name_from_host(host: &str) -> String {
    let clean = host.strip_prefix("www.").unwrap_or(host);
    let first = clean.split('.').next().unwrap_or(clean);
    let mut chars = first.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "Web App".to_string(),
    }
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
