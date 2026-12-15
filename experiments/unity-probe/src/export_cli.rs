//! Shared native command line for the terminal and the desktop binary.

use crate::{
    export_progress::ExportStage,
    selection::{Components, DecorationChoice},
    sounds::{self, Category, SoundIndex},
    AssetStore,
};
use respect2mania::{
    catalog::{self, Catalog, CUSTOM_NOTE},
    layout,
    note_design::NoteDesign,
    osk,
    steam::{self, Installation},
};
use std::{
    ffi::{OsStr, OsString},
    iter::Peekable,
    path::{Path, PathBuf},
    slice,
    time::Instant,
};

pub const HELP: &str = "Usage:
  respect2mania-gui [--game <directory>] [--tpk <path>]
  respect2mania-gui --list [--game <directory>] [--tpk <path>]
  respect2mania-gui --output <file.osk or directory> [--game <directory>] [options]
  respect2mania-gui --note-export <game directory> <note name> <file.osk> [options]

Export options:
  --name <name>                          Skin title (default: selected component names)
  --modes <1..10> ...                    Space- or comma-separated keys (default: 4,5,6,8)
  --note <name|custom|none>              Note artwork (default: NoteTradition)
  --gear <name|none>                     Gear (default: GearBus)
  --judgement <name|none>                Judgement (default: JudgementPixelArt)
  --coolbomb <name|follow|none>          Hit effect (default: CoolbombTradition)
  --combo <name|none>                    Combo font (default: ComboDefault)
  --left|--right|--bottom <follow|none|GearName>
  --fever-sound|--clear-sound <name|none>
  --note-scale <50..100>  --upscroll  --djmax-8k-lr  --animate-sides
  --legacy-health  --no-hit-explosions  --no-stage-lights  --tpk <path>
  --static-bottom                       Export the bottom decoration as a still image
  --short-stage-loop                    Limit long decoration loops to their first 8 seconds
  --timings                             Report export stages and their durations on stderr

With --note-export, the Gear, judgement and combo are optional,
Coolbomb follows the note by default, and --decorations enables Gear ornaments.
";

type Args<'a> = Peekable<slice::Iter<'a, OsString>>;

fn next_value<'a>(args: &mut Args<'a>, flag: &str) -> Result<&'a OsStr, String> {
    args.next()
        .filter(|value| !value.to_str().is_some_and(|text| text.starts_with("--")))
        .map(OsString::as_os_str)
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn next_text<'a>(args: &mut Args<'a>, flag: &str) -> Result<&'a str, String> {
    next_value(args, flag)?
        .to_str()
        .ok_or_else(|| format!("{flag} requires UTF-8 text"))
}

fn optionally_named(name: &str) -> Option<String> {
    (!name.eq_ignore_ascii_case("none")).then(|| name.to_owned())
}

struct Command {
    game: Option<PathBuf>,
    output: Option<PathBuf>,
    list: bool,
    timings: bool,
    name: Option<String>,
    note: Option<String>,
    components: Components,
    modes: Vec<usize>,
    design: NoteDesign,
    upscroll: bool,
    follow_coolbomb: bool,
    fever: Option<String>,
    clear: Option<String>,
    tpk: Option<PathBuf>,
}

impl Command {
    fn parse(input: &[OsString]) -> Result<Self, String> {
        let mut args = input.iter().peekable();
        let positional = args.next_if(|value| *value == "--note-export").is_some();
        let mut command = Self {
            game: None,
            output: None,
            list: false,
            timings: false,
            name: None,
            note: Some(catalog::DEFAULT_NOTE.into()),
            components: Components {
                gear: Some(catalog::DEFAULT_GEAR.into()),
                judgement: Some(catalog::DEFAULT_JUDGEMENT.into()),
                coolbomb: Some(catalog::DEFAULT_COOLBOMB.into()),
                combo: Some(catalog::DEFAULT_COMBO.into()),
                ..Components::default()
            },
            modes: vec![4, 5, 6, 8],
            design: NoteDesign::default(),
            upscroll: false,
            follow_coolbomb: false,
            fever: None,
            clear: None,
            tpk: None,
        };
        if positional {
            command.game = Some(PathBuf::from(next_value(&mut args, "--note-export")?));
            command.note = optionally_named(next_text(&mut args, "--note-export")?);
            command.output = Some(PathBuf::from(next_value(&mut args, "--note-export")?));
            command.components = Components {
                decorations: false,
                ..Components::default()
            };
            command.follow_coolbomb = true;
        }

        let mut has_export_options = false;
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("CLI flag must be UTF-8")?;
            match flag {
                "--game" if !positional => {
                    command.game = Some(PathBuf::from(next_value(&mut args, flag)?))
                }
                "--output" if !positional => {
                    command.output = Some(PathBuf::from(next_value(&mut args, flag)?))
                }
                "--list" if !positional => command.list = true,
                "--tpk" => command.tpk = Some(PathBuf::from(next_value(&mut args, flag)?)),
                _ => {
                    command.export_option(flag, &mut args)?;
                    has_export_options = true;
                }
            }
        }
        if command.list && command.output.is_some() {
            return Err("Choose one of --list and --output".into());
        }
        if has_export_options && command.output.is_none() {
            return Err("Export options require --output".into());
        }
        if let Some(note) = &mut command.note {
            if note.eq_ignore_ascii_case("custom") || note.eq_ignore_ascii_case(CUSTOM_NOTE) {
                *note = CUSTOM_NOTE.into();
            }
        }
        command.design.validate().map_err(|e| e.to_string())?;
        Ok(command)
    }

    fn export_option(&mut self, flag: &str, args: &mut Args<'_>) -> Result<(), String> {
        match flag {
            "--timings" => self.timings = true,
            "--name" => {
                self.name =
                    Some(next_text(args, flag)?.trim().to_owned()).filter(|name| !name.is_empty())
            }
            "--note" => self.note = optionally_named(next_text(args, flag)?),
            "--gear" => self.components.gear = optionally_named(next_text(args, flag)?),
            "--judgement" => self.components.judgement = optionally_named(next_text(args, flag)?),
            "--combo" => self.components.combo = optionally_named(next_text(args, flag)?),
            "--coolbomb" => {
                let name = next_text(args, flag)?;
                self.follow_coolbomb = name.eq_ignore_ascii_case("follow");
                self.components.coolbomb = optionally_named(name);
            }
            "--fever-sound" => self.fever = optionally_named(next_text(args, flag)?),
            "--clear-sound" => self.clear = optionally_named(next_text(args, flag)?),
            "--modes" => {
                let first = next_text(args, flag)?;
                let mut modes = Vec::new();
                for value in std::iter::once(first).chain(std::iter::from_fn(|| {
                    args.next_if(|value| !value.to_string_lossy().starts_with("--"))
                        .map(|value| value.to_str().unwrap_or(""))
                })) {
                    for item in value.split(',') {
                        let mode = item
                            .parse()
                            .ok()
                            .filter(|mode| layout::column_widths(*mode).is_some())
                            .ok_or_else(|| {
                                format!("Invalid key mode {item:?}; expected 1 to 10")
                            })?;
                        if !modes.contains(&mode) {
                            modes.push(mode);
                        }
                    }
                }
                self.modes = modes;
            }
            "--note-scale" => {
                self.design.scale = next_text(args, flag)?
                    .parse()
                    .map_err(|_| "Invalid note scale")?
            }
            "--upscroll" => self.upscroll = true,
            "--no-hit-explosions" => self.components.hit_explosions = false,
            "--no-stage-lights" => self.components.stage_lights = false,
            "--legacy-health" | "--compact-health" => self.components.native_health = false,
            "--djmax-8k-lr" => self.components.djmax_8k_lr = true,
            "--decorations" => self.components.decorations = true,
            "--animate-sides" => {
                self.components.animate_sides = true;
                self.components.decorations = true;
            }
            "--static-bottom" => {
                self.components.animate_bottom = false;
                self.components.decorations = true;
            }
            "--short-stage-loop" => {
                self.components.short_stage_loop = true;
                self.components.decorations = true;
            }
            "--left" | "--right" | "--bottom" => {
                let slot = match flag {
                    "--left" => 0,
                    "--right" => 1,
                    _ => 2,
                };
                let choice = next_text(args, flag)?;
                self.components.decoration_choices[slot] = if choice.eq_ignore_ascii_case("none") {
                    DecorationChoice::Off
                } else {
                    DecorationChoice::parse(choice)
                };
                self.components.decorations = true;
            }
            _ => return Err(format!("Unknown flag {flag}\n{HELP}")),
        }
        Ok(())
    }

    fn installation(&self) -> Result<Installation, String> {
        match self.game.as_deref() {
            Some(path) => steam::manual_installation(path).map_err(|e| e.to_string()),
            None => steam::find_installation().ok_or_else(|| {
                "DJMAX was not found through Steam. Use --game to specify its location.".into()
            }),
        }
    }

    fn list(&self, install: &Installation, catalog: &Catalog) -> Result<(), String> {
        println!("DJMAX · {}", install.game_directory().display());
        for (category, label) in catalog::CATEGORIES {
            let assets = &catalog[category];
            println!(
                "{label} ({})",
                assets.len() + usize::from(category == "note")
            );
            if category == "note" {
                println!("  {CUSTOM_NOTE} (custom)");
            }
            for asset in assets {
                println!("  {}", asset.name);
            }
        }
        let packs = sounds::packs_for(&install.aa)?;
        let index = SoundIndex::scan_with_tpk(&packs, self.tpk.as_deref())?;
        for (category, label) in [
            (Category::Fever, "Fever 音效"),
            (Category::Clear, "Clear 音效"),
        ] {
            let names = index.names(category);
            println!("{label} ({})", names.len());
            for name in names {
                println!("  {name}");
            }
        }
        Ok(())
    }

    fn save(mut self, output: &Path) -> Result<PathBuf, String> {
        let started = Instant::now();
        let mut current = None::<(ExportStage, Instant)>;
        let mut progress = |next: Option<ExportStage>| {
            if !self.timings {
                return;
            }
            let now = Instant::now();
            if let Some((stage, opened)) = current.take() {
                eprintln!("Export: {} ({:.2} s)", stage.english_label(), (now - opened).as_secs_f64());
            }
            if let Some(stage) = next {
                eprintln!("Export: {}…", stage.english_label());
                current = Some((stage, now));
            } else {
                eprintln!("Export: completed in {:.2} s", (now - started).as_secs_f64());
            }
        };
        progress(Some(ExportStage::Catalogue));
        let install = self.installation()?;
        let catalog = catalog::load_catalog(&install.aa).map_err(|e| e.to_string())?;
        let mut store = AssetStore::new();
        if let Some(path) = self.tpk.as_deref() {
            store.load_tpk(path)?;
        }
        progress(Some(ExportStage::Notes));
        let mut skin = match self.note.as_deref() {
            None => osk::default_note_skin(&self.modes, &self.design, self.upscroll),
            Some(CUSTOM_NOTE) => osk::custom_skin(&self.modes, &self.design, self.upscroll),
            Some(name) => {
                let asset = catalog["note"]
                    .iter()
                    .find(|asset| asset.name == name)
                    .ok_or_else(|| format!("Original note {name:?} was not found"))?;
                let root = store.load_prefab(&install.aa, asset)?;
                let lr = self.components.djmax_8k_lr;
                let sources = store.extract_notes(root, &self.modes, lr)?;
                osk::original_note_skin(&sources, &self.modes, &self.design, self.upscroll, lr)
            }
        }
        .map_err(|e| e.to_string())?;
        if self.follow_coolbomb {
            self.components.coolbomb = self
                .note
                .as_deref()
                .and_then(|note| catalog::matching_coolbomb(&catalog, note))
                .map(str::to_owned);
        }
        for warning in self
            .components
            .apply_with_progress(&mut store, &install.aa, &catalog, &mut skin, |stage| progress(Some(stage)))?
        {
            eprintln!("{warning}");
        }
        if self.fever.is_some() || self.clear.is_some() {
            progress(Some(ExportStage::Sounds));
            let index =
                SoundIndex::scan_with_tpk(&sounds::packs_for(&install.aa)?, self.tpk.as_deref())?;
            index.add_to_skin(
                &mut skin,
                sound_name(&index, Category::Fever, self.fever.as_deref())?,
                sound_name(&index, Category::Clear, self.clear.as_deref())?,
            )?;
        }
        let title = self.name.unwrap_or_else(|| {
            layout::automatic_skin_name(
                self.components.gear.as_deref(),
                self.note.as_deref(),
                self.components.judgement.as_deref(),
                self.components.combo.as_deref(),
            )
        });
        progress(Some(ExportStage::Archive));
        let path = osk::write_skin(&skin, output, &title, "DJMAX RESPECT V").map_err(|e| e.to_string())?;
        progress(None);
        if skin.may_require_stable_restart() {
            eprintln!("{}", osk::STABLE_IMPORT_RESTART_WARNING);
        }
        Ok(path)
    }
}

fn sound_name<'a>(
    index: &'a SoundIndex,
    category: Category,
    name: Option<&str>,
) -> Result<Option<&'a str>, String> {
    let Some(name) = name else { return Ok(None) };
    let folded = name.to_lowercase();
    index
        .names(category)
        .into_iter()
        .find(|candidate| candidate.to_lowercase() == folded)
        .map(Some)
        .ok_or_else(|| format!("Unknown {category:?} sound preset {name:?}"))
}

pub fn export(args: &[OsString]) -> Result<PathBuf, String> {
    let mut command = Command::parse(args)?;
    let output = command
        .output
        .take()
        .ok_or("Choose an output .osk with --output")?;
    command.save(&output)
}

pub struct WorkbenchOptions {
    pub game: Option<PathBuf>,
    pub tpk: Option<PathBuf>,
}

/// Run a requested terminal operation, or return the paths for desktop launch.
pub fn run(args: &[OsString]) -> Result<Option<WorkbenchOptions>, String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{HELP}");
        return Ok(None);
    }
    let mut command = Command::parse(args)?;
    if let Some(output) = command.output.take() {
        println!("{}", command.save(&output)?.display());
    } else if command.list {
        let install = command.installation()?;
        let catalog = catalog::load_catalog(&install.aa).map_err(|e| e.to_string())?;
        command.list(&install, &catalog)?;
    } else {
        return Ok(Some(WorkbenchOptions {
            game: command.game,
            tpk: command.tpk,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        Command::parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn named_and_positional_defaults_remain_distinct() {
        let named = parse(&["--output", "测试.osk", "--game", "D:/DJMAX RESPECT V"]).unwrap();
        assert_eq!(named.output.as_deref(), Some(Path::new("测试.osk")));
        assert_eq!(named.game.as_deref(), Some(Path::new("D:/DJMAX RESPECT V")));
        assert_eq!(named.note.as_deref(), Some("NoteTradition"));
        assert_eq!(named.components.gear.as_deref(), Some("GearBus"));
        assert_eq!(
            named.components.coolbomb.as_deref(),
            Some("CoolbombTradition")
        );
        assert!(named.components.decorations);
        assert!(named.components.animate_bottom);

        let positional = parse(&["--note-export", "aa", "NoteSummer", "skin.osk"]).unwrap();
        assert_eq!(positional.note.as_deref(), Some("NoteSummer"));
        assert!(positional.follow_coolbomb);
        assert!(!positional.components.decorations);
        assert_eq!(positional.components.gear, None);
    }

    #[test]
    fn still_bottom_preserves_independent_side_motion() {
        let export = parse(&[
            "--note-export", "aa", "NoteSummer", "skin.osk",
            "--static-bottom", "--animate-sides", "--short-stage-loop",
        ]).unwrap();
        assert!(export.components.decorations);
        assert!(export.components.animate_sides);
        assert!(export.components.short_stage_loop);
        assert!(!export.components.animate_bottom);
        assert_eq!(export.components.decoration_choices[2], DecorationChoice::Follow);
    }

    #[test]
    fn mode_lists_and_absent_components() {
        let command = parse(&[
            "--output",
            "skin.osk",
            "--modes",
            "4",
            "6,8",
            "--note",
            "none",
            "--gear",
            "NONE",
            "--left",
            "none",
            "--coolbomb",
            "follow",
            "--upscroll",
        ])
        .unwrap();
        assert_eq!(command.modes, [4, 6, 8]);
        assert!(command.note.is_none() && command.components.gear.is_none());
        assert_eq!(
            command.components.decoration_choices[0],
            DecorationChoice::Off
        );
        assert!(command.upscroll && command.follow_coolbomb);
        assert!(parse(&["--output", "skin.osk", "--modes", "11"]).is_err());
        assert!(parse(&["--list", "--output", "skin.osk"]).is_err());
        assert!(parse(&["--list", "--gear", "GearBus"]).is_err());
    }
}
