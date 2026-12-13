use respect2mania::original_demo::FeverState;
use respect2mania_unity_probe::{
    AssetStore,
    prefab::{HudDisplay, OriginalStage, PreviewEffects, StageFrame},
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires a local DJMAX installation"]
fn installed_fever_renders_original_gauge_and_effects() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_FEVER_OUTPUT").map(PathBuf::from);
    let mut store = AssetStore::new();
    let fever = store.load_source_fever(&aa).unwrap().expect("Fever prefab");
    let stage = OriginalStage::new(None, None, 4)
        .unwrap()
        .with_fever(Some(fever));
    let mut distinct = Vec::new();
    for level in [0, 2, 3, 4, 5, 6] {
        let mut state = FeverState::default();
        state.select(level, 0.0);
        state.progress = 0.65;
        let base = StageFrame {
            elapsed: 0.11,
            demo_time: None,
            demo_profile: Default::default(),
            keys: Default::default(),
            speed_tenths: 60,
            colours: Default::default(),
            effects: Default::default(),
            fever: state,
        };
        let frame = stage.frame(960, 540, base.clone()).unwrap();
        assert!(frame.pixels().any(|pixel| pixel[3] > 0));
        if level < 6 {
            assert!(!distinct.contains(&frame));
            distinct.push(frame);
        }
        let hidden = stage
            .frame(
                960,
                540,
                StageFrame {
                    effects: PreviewEffects {
                        fever: HudDisplay::Off,
                        ..base.effects
                    },
                    ..base.clone()
                },
            )
            .unwrap();
        assert_eq!(hidden.pixels().all(|pixel| pixel[3] == 0), level == 0);
        if let Some(dir) = &output {
            for elapsed in [0.00, 0.04, 0.11, 0.28, 0.65, 1.10, 2.13] {
                for (display, position, label) in [
                    (HudDisplay::Front, 0, "front"),
                    (HudDisplay::Back, 2, "back"),
                    (HudDisplay::Off, 0, "off"),
                ] {
                    let frame = stage
                        .frame(
                            960,
                            540,
                            StageFrame {
                                elapsed,
                                effects: PreviewEffects {
                                    fever: display,
                                    fever_position: position,
                                    ..base.effects
                                },
                                ..base.clone()
                            },
                        )
                        .unwrap();
                    frame
                        .save(dir.join(format!("{level}-{elapsed}-{label}.png")))
                        .unwrap();
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a local DJMAX installation"]
fn installed_gear_senses_original_fever_events() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_GEAR_FEVER_OUTPUT").map(PathBuf::from);
    let catalogue = respect2mania::catalog::load_catalog(&aa).unwrap();
    let selected = env::var("R2M_GEAR_FEVER_FILTER").ok();
    let mut errors = Vec::new();
    let mut count = 0;
    let mut animated = 0;
    for asset in &catalogue["gear"] {
        if selected
            .as_ref()
            .is_some_and(|names| !names.split(',').any(|name| name == asset.name))
        {
            continue;
        }
        count += 1;
        let sample = (|| {
            let mut store = AssetStore::new();
            let root = store.load_prefab(&aa, asset)?;
            for mode in [4, 5, 6, 8] {
                let (gear, _) = store.extract_gear_scene(root, mode, None)?;
                let stage = OriginalStage::new(Some(gear), None, mode)?;
                let states: &[(f64, u8, bool, &str)] = if output.is_some() {
                    &[
                        (0.15, 0, false, "idle"),
                        (0.15, 2, false, "enter"),
                        (0.85, 2, false, "active"),
                        (0.15, 4, false, "four"),
                        (0.15, 5, false, "five"),
                        (0.15, 6, false, "flash"),
                        (0.15, 0, true, "exit"),
                        (0.85, 0, true, "settled"),
                    ]
                } else {
                    &[
                        (0.15, 0, false, "idle"),
                        (0.15, 2, false, "enter"),
                        (0.15, 6, false, "flash"),
                        (0.15, 0, true, "exit"),
                    ]
                };
                let mut idle = None;
                let mut differs = false;
                for &(elapsed, level, exited, name) in states {
                    let mut fever = FeverState::default();
                    fever.select(if exited { 2 } else { level }, 0.0);
                    if exited {
                        fever.select(0, 0.0);
                    }
                    let frame = stage.frame(
                        960,
                        540,
                        StageFrame {
                            elapsed,
                            demo_time: None,
                            demo_profile: Default::default(),
                            keys: Default::default(),
                            speed_tenths: 60,
                            colours: Default::default(),
                            effects: Default::default(),
                            fever,
                        },
                    )?;
                    if frame.pixels().all(|pixel| pixel[3] == 0) {
                        return Err(format!("fully transparent {mode}B {name}"));
                    }
                    if let Some(dir) = &output {
                        frame
                            .save(dir.join(format!("{}-{mode}-{name}.png", asset.name)))
                            .map_err(|error| error.to_string())?;
                    }
                    if name == "idle" {
                        idle = Some(frame);
                    } else if elapsed == 0.15 {
                        differs |= idle.as_ref().is_some_and(|idle| idle != &frame);
                    }
                }
                if differs {
                    animated += 1;
                }
            }
            Ok::<_, String>(())
        })();
        match sample {
            Ok(()) => println!("{}: all four key modes", asset.name),
            Err(error) => errors.push(format!("{}: {error}", asset.name)),
        }
    }
    assert!(count > 0);
    assert!(
        errors.is_empty(),
        "{} failures:\n{}",
        errors.len(),
        errors.join("\n")
    );
    assert!(animated > 0, "no Gear reacted to Fever events");
    println!("{count} Gear × 4 modes, {animated} combinations changed in an event frame");
}
