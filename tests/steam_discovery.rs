use respect2mania::steam::{installation_from_roots, manual_installation, parse_keyvalues, ASSET_DIRECTORY};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("respect2mania-steam-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn install(root: &Path, folder: &str, app_id: &str) -> PathBuf {
    let steamapps = root.join("steamapps");
    let aa = steamapps.join("common").join(folder).join(ASSET_DIRECTORY);
    fs::create_dir_all(aa.join("StandaloneWindows64")).unwrap();
    fs::write(aa.join("catalog.bin"), []).unwrap();
    fs::write(steamapps.join("appmanifest_960170.acf"), format!(r#""AppState" {{ "appID" "{app_id}" "installdir" "{folder}" }}"#)).unwrap();
    aa.canonicalize().unwrap()
}
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}

#[test]
fn modern_legacy_and_stale_libraries() {
    let temp = TempDir::new();
    let steam = temp.0.join("Steam Root");
    let stale = temp.0.join("Invalid Library");
    let valid = temp.0.join("External Library");
    let backup = temp.0.join("Legacy Library");
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::create_dir_all(steam.join("config")).unwrap();
    install(&stale, "Wrong application", "345");
    let target = install(&valid, "本地 DJMAX", "960170");
    let fallback = install(&backup, "Legacy DJMAX", "960170");
    let config = format!("\u{feff}// External libraries\n\"libraryfolders\" {{ \"0\" {{ \"path\" {} }} \"1\" {{ \"path\" {} \"apps\" {{ \"960170\" \"0\" }} }} }}", quoted(&stale), quoted(&valid));
    fs::write(steam.join("steamapps/libraryfolders.vdf"), config).unwrap();
    fs::write(steam.join("config/libraryfolders.vdf"), format!("\"LibraryFolders\" {{ \"2\" {} }}", quoted(&backup))).unwrap();
    let found = installation_from_roots([steam.clone()]).unwrap();
    assert_eq!(found.aa, target);
    assert_eq!(manual_installation(&valid.join("steamapps")).unwrap().aa, target);
    assert_eq!(manual_installation(found.game_directory()).unwrap().aa, target);
    assert_eq!(manual_installation(&target).unwrap().aa, target);
    fs::remove_file(target.join("catalog.bin")).unwrap();
    assert_eq!(installation_from_roots([steam]).unwrap().aa, fallback);
}

#[test]
fn escaped_windows_paths_and_utf16() {
    let vdf = r#""LibraryFolders" { "1" "D:\\Games\\Steam Library" }"#;
    let check = |data: &[u8]| {
        let parsed = parse_keyvalues(data).unwrap();
        assert_eq!(parsed.get("libraryfolders").unwrap().get("1").unwrap().text(), Some(r"D:\Games\Steam Library"));
    };
    check(vdf.as_bytes());
    let mut le = vec![0xff, 0xfe];
    let mut be = vec![0xfe, 0xff];
    for unit in vdf.encode_utf16() { le.extend(unit.to_le_bytes()); be.extend(unit.to_be_bytes()); }
    check(&le);
    check(&be);
}

#[test]
fn malformed_keyvalues_rejected() {
    for data in [b"\"x\" {".as_slice(), b"\"x\" \"".as_slice(), b"}".as_slice(), &[0xff, 0xfe, 0]] {
        assert!(parse_keyvalues(data).is_err());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn auto_locate_finds_packaged_and_legacy_steam_installations() {
    use std::process::Command;

    let temp = TempDir::new();
    for (name, root) in [
        ("flatpak-share", ".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ("flatpak-data", ".var/app/com.valvesoftware.Steam/data/Steam"),
        ("flatpak-lower", ".var/app/com.valvesoftware.Steam/data/steam"),
        ("snap-common", "snap/steam/common/.local/share/Steam"),
        ("snap-lower", "snap/steam/common/.local/share/steam"),
        ("snap-current", "snap/steam/current/.local/share/steam"),
        ("debian-legacy", ".steam"),
    ] {
        let home = temp.0.join(name);
        let expected = install(&home.join(root), "DJMAX 本地", "960170");
        let output = Command::new(env!("CARGO_BIN_EXE_respect2mania"))
            .arg("--locate")
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("xdg-data"))
            .output().unwrap();
        assert!(output.status.success(), "{name}: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim_end(), expected.to_str().unwrap());
    }
}

#[cfg(unix)]
#[test]
fn manual_locate_follows_a_linked_steamapps_directory() {
    use std::{os::unix::fs::symlink, process::Command};

    let temp = TempDir::new();
    let root = temp.0.join("Steam");
    let game = install(&root, "DJMAX 本地", "960170");
    let storage = temp.0.join("Relocated Steam Library");
    fs::rename(root.join("steamapps"), &storage).unwrap();
    symlink(&storage, root.join("steamapps")).unwrap();
    let expected = storage.join(game.strip_prefix(root.join("steamapps")).unwrap());

    assert_eq!(manual_installation(&root.join("steamapps")).unwrap().aa, expected);
    let output = Command::new(env!("CARGO_BIN_EXE_respect2mania"))
        .args(["--locate", "steamapps"])
        .current_dir(&root)
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim_end(), expected.to_str().unwrap());
}
