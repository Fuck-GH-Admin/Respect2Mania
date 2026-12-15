//! Steam installation discovery, ported from steam.py.
//! Read-only; never starts Steam or changes game files.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "960170";
pub const ASSET_DIRECTORY: &str = "DJMAX RESPECT V_Data/StreamingAssets/aa";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub aa: PathBuf,
    pub manifest: Option<PathBuf>,
}

impl Installation {
    pub fn game_directory(&self) -> &Path {
        if self.aa.ends_with(ASSET_DIRECTORY) {
            self.aa.ancestors().nth(3).unwrap_or(&self.aa)
        } else {
            &self.aa
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(entries) => entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Text(String),
}

fn lex(input: &str) -> io::Result<Vec<Token>> {
    let mut chars = input.chars().peekable();
    let mut out = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\n' || c == '\r' { break; }
                }
            }
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut value = String::new();
                let mut closed = false;
                while let Some(ch) = chars.next() {
                    match ch {
                        '"' => { closed = true; break; }
                        '\\' => match chars.next() {
                            Some(next @ ('\\' | '"')) => value.push(next),
                            Some(next) => { value.push('\\'); value.push(next); }
                            None => break,
                        },
                        ch => value.push(ch),
                    }
                }
                if !closed { return Err(invalid("Unterminated Steam KeyValues string")); }
                out.push(Token::Text(value));
            }
            c => {
                let mut value = String::from(c);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || matches!(next, '{' | '}' | '"') { break; }
                    value.push(chars.next().expect("peeked character"));
                }
                out.push(Token::Text(value));
            }
        }
    }
    Ok(out)
}

fn section(tokens: &mut impl Iterator<Item = Token>, depth: usize) -> io::Result<Value> {
    if depth > 64 { return Err(invalid("Steam KeyValues nesting limit exceeded")); }
    let mut entries: Vec<(String, Value)> = Vec::new();
    loop {
        match tokens.next() {
            None if depth == 0 => return Ok(Value::Object(entries)),
            None => return Err(invalid("Unclosed Steam KeyValues section")),
            Some(Token::Close) if depth > 0 => return Ok(Value::Object(entries)),
            Some(Token::Text(key)) => {
                let value = match tokens.next() {
                    Some(Token::Open) => section(tokens, depth + 1)?,
                    Some(Token::Text(s)) => Value::Text(s),
                    _ => return Err(invalid("Invalid Steam KeyValues value")),
                };
                // Preserve insertion order and last-value-wins semantics.
                let key = key.to_ascii_lowercase();
                if let Some(entry) = entries.iter_mut().find(|(k, _)| k == &key) {
                    entry.1 = value;
                } else {
                    entries.push((key, value));
                }
            }
            _ => return Err(invalid("Invalid Steam KeyValues structure")),
        }
    }
}

pub fn parse_keyvalues(bytes: &[u8]) -> io::Result<Value> {
    let input = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let body = &bytes[2..];
        if body.len() % 2 != 0 { return Err(invalid("Truncated UTF-16")); }
        let units: Vec<u16> = body.chunks_exact(2).map(|b| {
            if little { u16::from_le_bytes([b[0], b[1]]) }
            else { u16::from_be_bytes([b[0], b[1]]) }
        }).collect();
        String::from_utf16(&units).map_err(|_| invalid("Invalid UTF-16"))?
    } else {
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        std::str::from_utf8(body).map_err(|_| invalid("Invalid UTF-8"))?.to_owned()
    };
    section(&mut lex(&input)?.into_iter(), 0)
}

fn read_keyvalues(path: &Path) -> io::Result<Value> {
    parse_keyvalues(&fs::read(path)?)
}

pub fn has_catalog(aa: &Path) -> bool {
    aa.join("catalog.bin").is_file() && aa.join("StandaloneWindows64").is_dir()
}

fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn expand_home(path: &Path) -> PathBuf {
    if let Ok(relative) = path.strip_prefix("~") {
        if let Some(home) = home() { return home.join(relative); }
    }
    path.to_owned()
}

#[cfg(windows)]
fn platform_roots() -> Vec<PathBuf> {
    use winreg::{enums::*, RegKey};

    let mut roots = Vec::new();
    let locations = [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", KEY_READ, &["SteamPath", "SteamExe"][..]),
        (HKEY_LOCAL_MACHINE, r"Software\Valve\Steam", KEY_READ | KEY_WOW64_32KEY, &["InstallPath"][..]),
        (HKEY_LOCAL_MACHINE, r"Software\Valve\Steam", KEY_READ | KEY_WOW64_64KEY, &["InstallPath"][..]),
    ];
    for (hive, subkey, flags, names) in locations {
        if let Ok(entry) = RegKey::predef(hive).open_subkey_with_flags(subkey, flags) {
            for &name in names {
                if let Ok(value) = entry.get_value::<String, _>(name) {
                    let value = value.trim().trim_matches('"');
                    if value.is_empty() { continue; }
                    let expanded = expand_windows_vars(value);
                    let path = PathBuf::from(expanded);
                    if name == "SteamExe" {
                        if let Some(parent) = path.parent() { roots.push(parent.to_owned()); }
                    } else { roots.push(path); }
                }
            }
        }
    }
    for key in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
        if let Some(value) = env::var_os(key) { roots.push(PathBuf::from(value).join("Steam")); }
    }
    roots
}

#[cfg(windows)]
fn expand_windows_vars(value: &str) -> String {
    let mut output = String::new();
    let mut remaining = value;
    while let Some(start) = remaining.find('%') {
        output.push_str(&remaining[..start]);
        let tail = &remaining[start + 1..];
        if let Some(end) = tail.find('%') {
            let key = &tail[..end];
            match env::var(key) {
                Ok(s) => output.push_str(&s),
                Err(_) => { output.push('%'); output.push_str(key); output.push('%'); }
            }
            remaining = &tail[end + 1..];
        } else {
            output.push_str(&remaining[start..]);
            return output;
        }
    }
    output.push_str(remaining);
    output
}

#[cfg(not(windows))]
fn platform_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(data) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        let data = PathBuf::from(data);
        roots.extend([data.join("Steam"), data.join("steam")]);
    }
    if let Some(home) = home() {
        if roots.is_empty() {
            roots.extend([home.join(".local/share/Steam"), home.join(".local/share/steam")]);
        }
        for relative in [
            ".steam/root", ".steam/steam", ".steam/debian-installation", ".local/share/Steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            ".var/app/com.valvesoftware.Steam/.steam/root",
            ".var/app/com.valvesoftware.Steam/.steam/steam",
            "snap/steam/common/.local/share/Steam", "snap/steam/current/.local/share/Steam",
            ".steam", ".local/share/steam",
            ".var/app/com.valvesoftware.Steam/.local/share/steam",
            ".var/app/com.valvesoftware.Steam/data/Steam",
            ".var/app/com.valvesoftware.Steam/data/steam",
            "snap/steam/common/.local/share/steam", "snap/steam/current/.local/share/steam",
        ] { roots.push(home.join(relative)); }
    }
    roots
}

fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut result = vec![root.to_owned()];
    for file in ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"] {
        let Ok(config) = read_keyvalues(&root.join(file)) else { continue };
        let Some(Value::Object(entries)) = config.get("libraryfolders") else { continue };
        for (number, entry) in entries {
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) { continue; }
            let Some(path) = entry.get("path").and_then(Value::text).or_else(|| entry.text()) else { continue };
            let library = PathBuf::from(path);
            if !library.is_absolute() { continue; }
            result.push(library);
            #[cfg(not(windows))]
            if let Some(host_path) = path.strip_prefix("/run/host/") {
                result.push(Path::new("/").join(host_path));
            }
        }
    }
    result
}

fn read_manifest(manifest: &Path) -> io::Result<Option<Installation>> {
    let config = read_keyvalues(manifest)?;
    let Some(state) = config.get("appstate") else { return Ok(None) };
    if state.get("appid").and_then(Value::text) != Some(APP_ID) { return Ok(None); }
    let Some(folder) = state.get("installdir").and_then(Value::text) else { return Ok(None) };
    if folder.is_empty() || folder == "." || folder == ".." ||
        folder.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0')) { return Ok(None); }
    let Some(parent) = manifest.parent() else { return Ok(None) };
    let aa = parent.join("common").join(folder).join(ASSET_DIRECTORY);
    if !has_catalog(&aa) { return Ok(None); }
    Ok(Some(Installation { aa: aa.canonicalize()?, manifest: Some(manifest.to_owned()) }))
}

pub fn installation_from_roots(roots: impl IntoIterator<Item = PathBuf>) -> Option<Installation> {
    let mut checked = HashSet::new();
    let mut steam_roots = HashSet::new();
    for root in roots {
        let Ok(root) = expand_home(&root).canonicalize() else { continue };
        if !steam_roots.insert(root.clone()) { continue; }
        for library in libraries(&root) {
            let Ok(library) = library.canonicalize() else { continue };
            if !checked.insert(library.clone()) { continue; }
            let manifest = library.join("steamapps").join(format!("appmanifest_{APP_ID}.acf"));
            if let Ok(Some(installation)) = read_manifest(&manifest) { return Some(installation); }
        }
    }
    None
}

pub fn find_installation() -> Option<Installation> {
    installation_from_roots(platform_roots())
}

pub fn manual_installation(folder: &Path) -> io::Result<Installation> {
    let requested = expand_home(folder);
    let path = requested.canonicalize()?;
    for relative in ["", "aa", "StreamingAssets/aa", ASSET_DIRECTORY] {
        let candidate = path.join(relative);
        if has_catalog(&candidate) {
            return Ok(Installation { aa: candidate.canonicalize()?, manifest: None });
        }
    }
    // Keep the selected path in case steamapps is a link to a differently named directory.
    let root = [&requested, &path].into_iter()
        .find(|candidate| candidate.file_name().and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("steamapps")))
        .and_then(|steamapps| steamapps.parent())
        .map(|parent| if parent.as_os_str().is_empty() { Path::new(".") } else { parent })
        .unwrap_or(&path);
    installation_from_roots([root.to_owned()]).ok_or_else(|| io::Error::new(
        io::ErrorKind::NotFound, "请选择 DJMAX RESPECT V 游戏目录、aa 资源目录或 Steam 安装目录。"))
}
