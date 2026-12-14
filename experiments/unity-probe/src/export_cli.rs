//! Shared native skin export command for the terminal and the desktop binary.

use crate::AssetStore;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub fn export(args: &[OsString]) -> Result<PathBuf, String> {
    // All source files are discovered from the supplied local installation and selected catalog entry.
    // Original/custom note plus explicitly selected base Gear and effects.
    if args.len() < 4 {
        return Err("Usage: --note-export <game or aa directory> <catalog note name> <output.osk> [--modes 1,2,...] [--tpk path] [--note-scale 50..100] [--upscroll] [--djmax-8k-lr] [--judgement <name>] [--coolbomb <name|none>] [--combo <name>] [--gear <name>] [--decorations] [--animate-sides] [--left|--right|--bottom <follow|none|GearName>] [--legacy-health] [--fever-sound <preset>] [--clear-sound <preset>] [--no-stage-lights] [--no-hit-explosions]".into());
    }
    let install = respect2mania::steam::manual_installation(Path::new(&args[1]))
        .map_err(|e| e.to_string())?;
    let name = args[2].to_str().ok_or("Note name must be UTF-8")?;
    let output = Path::new(&args[3]);
    let mut store = AssetStore::new();
    let mut modes = vec![4, 5, 6, 8];
    let mut design = respect2mania::note_design::NoteDesign::default();
    let mut upscroll = false;
    let mut lr = false;
    let mut index = 4;
    let mut gear = None;
    let mut decorations = false;
    let mut animate_sides = false;
    let mut decoration_choices =
        std::array::from_fn(|_| crate::selection::DecorationChoice::Follow);
    let mut native_health = true;
    let mut fever_sound = None;
    let mut clear_sound = None;
    let mut tpk_path = None;
    let mut no_lights = false;
    let mut judgement = None;
    let mut coolbomb = None;
    let mut combo = None;
    let mut no_explosions = false;
    while index < args.len() {
        let arg = args[index].to_str().ok_or("Flag must be UTF-8")?;
        match arg {
            "--upscroll" => upscroll = true,
            "--no-hit-explosions" => no_explosions = true,
            "--no-stage-lights" => no_lights = true,
            "--decorations" => decorations = true,
            "--animate-sides" => {
                decorations = true;
                animate_sides = true;
            }
            "--compact-health" | "--legacy-health" => native_health = false,
            "--fever-sound" | "--clear-sound" => {
                index += 1;
                let value = args
                    .get(index)
                    .and_then(|s| s.to_str())
                    .ok_or("Missing sound preset")?
                    .to_owned();
                if arg == "--fever-sound" {
                    fever_sound = Some(value);
                } else {
                    clear_sound = Some(value);
                }
            }
            "--left" | "--right" | "--bottom" => {
                index += 1;
                let value = args
                    .get(index)
                    .and_then(|s| s.to_str())
                    .ok_or("Missing decoration selection")?;
                let slot = match arg {
                    "--left" => 0,
                    "--right" => 1,
                    _ => 2,
                };
                decoration_choices[slot] = crate::selection::DecorationChoice::parse(value);
                decorations = true;
            }
            "--gear" | "--judgement" | "--coolbomb" | "--combo" => {
                index += 1;
                let value = args
                    .get(index)
                    .and_then(|s| s.to_str())
                    .ok_or("Missing component name")?
                    .to_owned();
                match arg {
                    "--gear" => gear = Some(value),
                    "--judgement" => judgement = Some(value),
                    "--coolbomb" => coolbomb = Some(value),
                    _ => combo = Some(value),
                }
            }
            "--djmax-8k-lr" => lr = true,
            "--tpk" => {
                index += 1;
                let path = Path::new(args.get(index).ok_or("Missing TPK path")?);
                store.load_tpk(path)?;
                tpk_path = Some(path.to_owned());
            }
            "--modes" => {
                index += 1;
                let value = args
                    .get(index)
                    .and_then(|s| s.to_str())
                    .ok_or("Missing mode list")?;
                modes = value
                    .split(',')
                    .map(|v| v.parse::<usize>().map_err(|_| "Invalid key mode"))
                    .collect::<Result<Vec<_>, _>>()?;
            }
            "--note-scale" => {
                index += 1;
                design.scale = args
                    .get(index)
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or("Invalid note scale")?;
            }
            _ => return Err(format!("Unknown flag {arg}")),
        }
        index += 1;
    }
    design.validate().map_err(|e| e.to_string())?;
    let catalog = respect2mania::catalog::load_catalog(&install.aa).map_err(|e| e.to_string())?;
    let mut skin = if name == respect2mania::catalog::CUSTOM_NOTE {
        respect2mania::osk::custom_skin(&modes, &design, upscroll)
    } else {
        let asset = catalog["note"]
            .iter()
            .find(|a| a.name == name)
            .ok_or("Selected original note was not found")?;
        let root = store.load_prefab(&install.aa, asset)?;
        let sources = store.extract_notes(root, &modes, lr)?;
        respect2mania::osk::original_note_skin(&sources, &modes, &design, upscroll, lr)
    }
    .map_err(|e| e.to_string())?;
    let coolbomb = match coolbomb {
        Some(value) if value == "none" => None,
        Some(value) => Some(value),
        None => respect2mania::catalog::matching_coolbomb(&catalog, name).map(str::to_owned),
    };
    let selection = crate::selection::Components {
        gear: gear.clone(),
        gear_variant: Default::default(),
        djmax_8k_lr: lr,
        stage_lights: !no_lights,
        decorations,
        animate_sides,
        decoration_choices,
        native_health,
        judgement: judgement.clone(),
        coolbomb,
        combo: combo.clone(),
        hit_explosions: !no_explosions,
    };
    for warning in selection.apply(&mut store, &install.aa, &catalog, &mut skin)? {
        eprintln!("{warning}");
    }
    if fever_sound.is_some() || clear_sound.is_some() {
        use crate::sounds::{SoundIndex, packs_for};
        let index = SoundIndex::scan_with_tpk(&packs_for(&install.aa)?, tpk_path.as_deref())?;
        index.add_to_skin(&mut skin, fever_sound.as_deref(), clear_sound.as_deref())?;
    }
    let title = respect2mania::layout::automatic_skin_name(
        gear.as_deref(),
        Some(name),
        judgement.as_deref(),
        combo.as_deref(),
    );
    let saved = respect2mania::osk::write_skin(&skin, output, &title, "DJMAX RESPECT V")
        .map_err(|e| e.to_string())?;
    Ok(saved)
}
