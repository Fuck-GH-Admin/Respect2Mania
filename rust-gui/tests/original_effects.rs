use respect2mania::{catalog::load_catalog, original_demo::button_tracks};
use respect2mania_unity_probe::{
    AssetStore,
    prefab::{GearKeys, HudDisplay, NoteColours, OriginalStage, PreviewEffects, StageFrame},
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires a local DJMAX installation"]
fn source_effects_render_for_installed_skins() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let catalogue = load_catalog(&aa).unwrap();
    let output = env::var_os("R2M_EFFECTS_OUTPUT").map(PathBuf::from);
    let filter = env::var("R2M_EFFECTS_FILTER").ok();
    let selected = |name: &str| {
        filter
            .as_ref()
            .is_none_or(|names| names.split(',').any(|item| item == name))
    };
    let mut failures = Vec::new();
    let mut count = 0;
    for category in ["coolbomb", "judgement"] {
        for asset in catalogue[category]
            .iter()
            .filter(|asset| selected(&asset.name))
        {
            count += 1;
            let run = || -> Result<(), String> {
                let mut store = AssetStore::new();
                let root = if category == "coolbomb" {
                    store.load_coolbomb_prefab(&aa, &catalogue, &asset.name)?
                } else {
                    store.load_prefab(&aa, asset)?
                };
                let modes = if category == "coolbomb" {
                    &[4, 5, 6, 8][..]
                } else {
                    &[4][..]
                };
                for &mode in modes {
                    let (judgements, coolbombs) = if category == "coolbomb" {
                        (
                            Default::default(),
                            store.extract_source_coolbombs(root, mode)?,
                        )
                    } else {
                        let judgements = store.extract_source_judgements(root)?;
                        let mut skin = respect2mania::osk::Skin::default();
                        let warnings = judgements.add_osk_animations(&mut skin);
                        if !warnings.is_empty() {
                            return Err(warnings.join(", "));
                        }
                        if skin
                            .images
                            .values()
                            .any(|frame| frame.width() > 512 || frame.height() > 512)
                        {
                            return Err("oversized judgement animation frame".into());
                        }
                        for target in ["300g", "300", "200", "100", "50", "0"] {
                            let prefix = format!("mania-hit{target}-");
                            let frames = skin
                                .images
                                .keys()
                                .filter(|name| name.starts_with(&prefix))
                                .count();
                            if !matches!(frames, 0 | 5) {
                                return Err(format!(
                                    "bad judgement animation for {target}: {frames} frames"
                                ));
                            }
                        }
                        (judgements, Default::default())
                    };
                    let stage =
                        OriginalStage::new(None, None, mode)?.with_effects(judgements, coolbombs);
                    let track = button_tracks(mode).unwrap()[0];
                    let mut keys = GearKeys::default();
                    keys.set(1 << track, 0.0);
                    let state = StageFrame {
                        elapsed: 0.0,
                        demo_time: None,
                        demo_profile: Default::default(),
                        keys,
                        speed_tenths: 60,
                        colours: NoteColours::default(),
                        effects: PreviewEffects::default(),
                        fever: Default::default(),
                    };
                    let mut visible = false;
                    for time in [0.0, 0.04, 0.08, 0.13, 0.22, 0.35, 0.50] {
                        let image = stage.frame(
                            960,
                            540,
                            StageFrame {
                                elapsed: time,
                                ..state.clone()
                            },
                        )?;
                        visible |= image.pixels().any(|pixel| pixel[3] != 0);
                        if let Some(output) = &output {
                            image
                                .save(output.join(format!("{}-{mode}-{time:.2}.png", asset.name)))
                                .map_err(|error| error.to_string())?;
                        } else if visible {
                            break;
                        }
                    }
                    if !visible {
                        return Err(format!("no visible {mode}B frames for track {track}"));
                    }
                    if let Some(output) = &output {
                        let options = PreviewEffects {
                            judgement: HudDisplay::Back,
                            judgement_position: 2,
                            ..state.effects
                        };
                        let image = stage.frame(
                            960,
                            540,
                            StageFrame {
                                elapsed: 0.13,
                                effects: options,
                                ..state.clone()
                            },
                        )?;
                        image
                            .save(output.join(format!("{}-{mode}-back.png", asset.name)))
                            .map_err(|error| error.to_string())?;
                        // Low grade, miss, release and half-lane trigger all run on the authored chart.
                        for seconds in [3.57, 5.75, 7.50, 48.02] {
                            let image = stage.frame(
                                960,
                                540,
                                StageFrame {
                                    demo_time: Some(seconds),
                                    ..state.clone()
                                },
                            )?;
                            image
                                .save(
                                    output.join(format!(
                                        "{}-{mode}-demo-{seconds:.2}.png",
                                        asset.name
                                    )),
                                )
                                .map_err(|error| error.to_string())?;
                        }
                        let disabled = PreviewEffects {
                            judgement: HudDisplay::Off,
                            hit_explosions: false,
                            ..state.effects
                        };
                        let image = stage.frame(
                            960,
                            540,
                            StageFrame {
                                elapsed: 0.13,
                                effects: disabled,
                                ..state.clone()
                            },
                        )?;
                        assert!(image.pixels().all(|pixel| pixel[3] == 0));
                    }
                }
                Ok(())
            };
            match run() {
                Ok(()) => println!("{}\t{}", category, asset.name),
                Err(error) => failures.push(format!("{}: {error}", asset.name)),
            }
        }
    }
    assert!(count > 0, "No effect assets matched the fixture");
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
