use respect2mania::catalog::load_catalog;
use respect2mania_unity_probe::{
    AssetStore,
    prefab::{GearKeys, NoteColours, OriginalStage, StageFrame, TriggerColour},
};
use std::{env, path::PathBuf, time::Instant};

#[test]
#[ignore = "requires a local DJMAX installation"]
fn installed_note_scene_can_render_original_key_modes() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let catalogue = load_catalog(&aa).unwrap();
    let output = env::var_os("R2M_NOTE_PREVIEW_OUTPUT").map(PathBuf::from);
    let filter = env::var("R2M_NOTE_PREVIEW_FILTER").ok();
    let mut checked = 0;
    let mut errors = Vec::new();
    for asset in &catalogue["note"] {
        if asset.bundles.is_empty()
            || filter
                .as_ref()
                .is_some_and(|filter| !filter.split(',').any(|name| name == asset.name))
        {
            continue;
        }
        checked += 1;
        let started = Instant::now();
        let result = (|| -> Result<(), String> {
            let mut store = AssetStore::new();
            let root = store.load_prefab(&aa, asset)?;
            for mode in [4, 5, 6, 8] {
                let notes = store
                    .extract_original_note_scene(root, mode, None)
                    .map_err(|error| format!("{mode}B: {error}"))?;
                let stage = OriginalStage::new(None, Some(notes), mode)?;
                let defaults = StageFrame {
                    elapsed: 0.0,
                    demo_time: None,
                    demo_profile: Default::default(),
                    keys: GearKeys::default(),
                    speed_tenths: 60,
                    colours: NoteColours::default(),
                    effects: Default::default(),
                    fever: Default::default(),
                };
                let preview = stage.frame(768, 432, defaults.clone())?;
                if preview.pixels().all(|pixel| pixel[3] == 0) {
                    return Err(format!("fully transparent {mode}B idle sample"));
                }
                let preview = stage.frame(
                    768,
                    432,
                    StageFrame {
                        demo_time: Some(4.8),
                        ..defaults.clone()
                    },
                )?;
                if preview.pixels().all(|pixel| pixel[3] == 0) {
                    return Err(format!("fully transparent {mode}B demo sample"));
                }
                if let Some(dir) = &output {
                    let mut cases = vec![
                        ("idle", None, TriggerColour::Red, 60),
                        ("hold", Some(2.0), TriggerColour::Red, 60),
                        ("tempo", Some(4.8), TriggerColour::Red, 60),
                        ("miss", Some(5.63), TriggerColour::Red, 60),
                        ("side", Some(7.5), TriggerColour::Red, 60),
                        ("release", Some(48.02), TriggerColour::Red, 60),
                    ];
                    if mode == 8 {
                        cases.extend([
                            ("lr", Some(1.0), TriggerColour::Red, 60),
                            ("lr-green", Some(1.0), TriggerColour::Green, 60),
                            (
                                "lr-custom",
                                Some(1.0),
                                TriggerColour::Custom([127, 196, 255]),
                                60,
                            ),
                            ("lr-slow", Some(1.0), TriggerColour::Red, 30),
                        ]);
                    }
                    for (name, demo_time, trigger, speed_tenths) in cases {
                        let frame = stage.frame(
                            960,
                            540,
                            StageFrame {
                                demo_time,
                                speed_tenths,
                                colours: NoteColours {
                                    trigger,
                                    ..defaults.colours
                                },
                                ..defaults.clone()
                            },
                        )?;
                        frame
                            .save(dir.join(format!("{}-{mode}-{name}.png", asset.name)))
                            .map_err(|error| error.to_string())?;
                    }
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => println!("{}\t{:.3}s", asset.name, started.elapsed().as_secs_f64()),
            Err(error) => errors.push(format!("{}: {error}", asset.name)),
        }
    }
    assert!(checked > 0, "No original notes matched the fixture");
    assert!(
        errors.is_empty(),
        "{} failures:\n{}",
        errors.len(),
        errors.join("\n")
    );
}
