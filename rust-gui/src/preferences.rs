use respect2mania::note_design::NoteDesign;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const PALETTE_FILE: &str = "note-design.json";
const MAX_BYTES: u64 = 64 * 1024;
const SAVE_DELAY: Duration = Duration::from_millis(300);

pub(crate) fn config_directory() -> Option<PathBuf> {
    let absolute_env = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(windows) {
        absolute_env("APPDATA").or_else(|| absolute_env("LOCALAPPDATA"))
    } else if cfg!(target_os = "macos") {
        absolute_env("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute_env("XDG_CONFIG_HOME")
            .or_else(|| absolute_env("HOME").map(|home| home.join(".config")))
    };
    base.map(|base| base.join("Respect2Mania"))
}

pub(crate) struct NoteSettings {
    path: Option<PathBuf>,
    save_at: Option<Instant>,
}

impl NoteSettings {
    pub fn open(enabled: bool) -> (Self, io::Result<NoteDesign>) {
        let directory = enabled.then(config_directory).flatten();
        let settings = Self {
            path: directory.as_ref().map(|dir| dir.join(PALETTE_FILE)),
            save_at: None,
        };
        let design = match (settings.path.as_deref(), directory.as_deref()) {
            (Some(path), Some(directory)) => load_from(path, || read_legacy(directory)),
            _ => Ok(NoteDesign::default()),
        };
        (settings, design)
    }

    pub fn queue_save(&mut self) {
        if self.path.is_some() {
            self.save_at = Some(Instant::now() + SAVE_DELAY);
        }
    }

    pub fn remaining_delay(&self) -> Option<Duration> {
        self.save_at
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    pub fn flush(&mut self, design: &NoteDesign) -> io::Result<()> {
        if let (Some(_), Some(path)) = (self.save_at.take(), self.path.as_deref()) {
            save_at(path, design)?;
        }
        Ok(())
    }
}

fn read_small_file(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_BYTES {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Settings file is too large",
        ))
    } else {
        Ok(text)
    }
}

fn decode(json: &str) -> io::Result<NoteDesign> {
    let design: NoteDesign = serde_json::from_str(json)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    design.validate()?;
    Ok(design)
}

fn load_from(
    path: &Path,
    legacy: impl FnOnce() -> io::Result<Option<String>>,
) -> io::Result<NoteDesign> {
    match read_small_file(path) {
        Ok(json) => decode(&json),
        Err(error) if error.kind() == io::ErrorKind::NotFound => match legacy()? {
            Some(json) => decode(&json),
            None => Ok(NoteDesign::default()),
        },
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn read_legacy(_: &Path) -> io::Result<Option<String>> {
    const KEY: &str = r"Software\Respect2Mania\Respect2Mania";
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    match user
        .open_subkey(KEY)
        .and_then(|key| key.get_value("noteDesign"))
    {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(not(windows))]
fn read_legacy(directory: &Path) -> io::Result<Option<String>> {
    match read_small_file(&directory.join("Respect2Mania.conf")) {
        Ok(text) => qt_palette(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(any(not(windows), test))]
fn qt_palette(text: &str) -> io::Result<Option<String>> {
    let mut general = false;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            general = line == "[General]";
        }
        if !general {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "noteDesign" {
                // Qt's INI form quotes the JSON value and escapes its internal quotation marks.
                return serde_json::from_str(value.trim())
                    .map(Some)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
            }
        }
    }
    Ok(None)
}

fn save_at(path: &Path, design: &NoteDesign) -> io::Result<()> {
    static NEXT_SAVE: AtomicU64 = AtomicU64::new(0);
    design.validate()?;
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let (staged, mut file) = loop {
        let sequence = NEXT_SAVE.fetch_add(1, Ordering::Relaxed);
        let staged = parent.join(format!(
            ".note-design-{}-{sequence}.partial",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
        {
            Ok(file) => break (staged, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = (|| {
        serde_json::to_writer(&mut file, design)?;
        file.write_all(b"\n")?;
        file.sync_all()
    })();
    drop(file);
    let published = written.and_then(|()| fs::rename(&staged, path));
    if published.is_err() {
        let _ = fs::remove_file(&staged);
    }
    published?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use respect2mania::note_design::{Shape, TrackDesign};

    #[test]
    fn reads_a_qt_palette_with_global_and_lane_settings() {
        let text = r#"[General]
noteDesign="{\"scale\":73,\"shape\":\"brick\",\"ball_colour\":[11,22,33],\"brick_colour\":[177,188,199],\"tracks\":{\"1\":[{\"shape\":\"ball\",\"note_colour\":[44,55,66],\"track_colour\":[77,88,99]}]}}"
[onboarding]
seen=true"#;
        let design = decode(&qt_palette(text).unwrap().unwrap()).unwrap();
        assert_eq!(design.scale, 73);
        assert_eq!(design.shape, Shape::Brick);
        assert_eq!(design.ball_colour, [11, 22, 33]);
        assert_eq!(design.brick_colour, [177, 188, 199]);
        assert_eq!(
            design.for_mode(1).unwrap(),
            vec![TrackDesign {
                shape: Some(Shape::Ball),
                note_colour: Some([44, 55, 66]),
                track_colour: Some([77, 88, 99]),
            }]
        );
    }

    #[test]
    fn saved_palette_replaces_the_previous_file_and_precedes_legacy() {
        let path =
            std::env::temp_dir().join(format!("respect2mania-note-test-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let file = path.join(PALETTE_FILE);
        let mut design = NoteDesign::default();
        save_at(&file, &design).unwrap();
        design.scale = 84;
        save_at(&file, &design).unwrap();
        let restored = load_from(&file, || panic!("Must use the saved palette")).unwrap();
        assert_eq!(restored, design);
        assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
        fs::remove_dir_all(path).unwrap();
    }
}
