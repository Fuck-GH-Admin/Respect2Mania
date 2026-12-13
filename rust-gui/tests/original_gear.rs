use respect2mania::catalog::load_catalog;
use respect2mania_unity_probe::{
    AssetStore,
    prefab::{GearKeys, OriginalStage, StageFrame},
};
use std::{env, path::PathBuf, time::Instant};

#[test]
#[ignore = "requires a local DJMAX installation"]
fn installed_gear_can_render_in_source_space() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let catalogue = load_catalog(&aa).unwrap();
    let output = env::var_os("R2M_GEAR_PREVIEW_OUTPUT").map(PathBuf::from);
    let health_output = env::var_os("R2M_GEAR_HEALTH_OUTPUT").map(PathBuf::from);
    let selected = env::var("R2M_GEAR_PREVIEW_FILTER").ok();
    let mut count = 0;
    let mut errors = Vec::new();
    for asset in &catalogue["gear"] {
        if selected
            .as_ref()
            .is_some_and(|names| !names.split(',').any(|name| name == asset.name))
        {
            continue;
        }
        count += 1;
        let started = Instant::now();
        let tested = (|| {
            let mut store = AssetStore::new();
            let root = store.load_prefab(&aa, asset)?;
            if output.is_none() {
                let mut warnings = Vec::new();
                for mode in [4, 5, 6, 8] {
                    let (gear, issues) = store
                        .extract_gear_scene(root, mode, None)
                        .map_err(|error| format!("{mode}B: {error}"))?;
                    let scene = gear
                        .frame(768, 432, 0.30, None, &GearKeys::default(), 60)
                        .map_err(|error| format!("{mode}B: {error}"))?;
                    if scene.pixels().all(|pixel| pixel[3] == 0) {
                        return Err(format!("fully transparent {mode}B Gear"));
                    }
                    let stage = OriginalStage::new(Some(gear), None, mode)?;
                    let samples: &[f64] = if health_output.is_some() {
                        &[5.67, 5.69, 5.72, 6.095, 6.23, 8.35, 47.92, 51.2]
                    } else {
                        &[5.72]
                    };
                    for &time in samples {
                        let frame = stage.frame(
                            960,
                            540,
                            StageFrame {
                                elapsed: time,
                                demo_time: Some(time),
                                demo_profile: Default::default(),
                                keys: GearKeys::default(),
                                speed_tenths: 60,
                                colours: Default::default(),
                                effects: Default::default(),
                                fever: Default::default(),
                            },
                        )?;
                        if let Some(dir) = &health_output {
                            frame
                                .save(dir.join(format!("{}-{mode}-{time}.png", asset.name)))
                                .map_err(|error| error.to_string())?;
                        }
                    }
                    warnings.extend(issues);
                }
                warnings.sort_unstable();
                warnings.dedup();
                return Ok(warnings);
            }
            let (gear, warnings) = store.extract_gear_scene(root, 4, None)?;
            let idle = gear.frame(960, 540, 0.0, None, &GearKeys::default(), 60)?;
            if idle.pixels().all(|pixel| pixel[3] == 0) {
                return Err("fully transparent Gear".to_owned());
            }
            if let Some(dir) = &output {
                let speed = gear.frame(960, 540, 0.0, None, &GearKeys::default(), 83)?;
                speed
                    .save(dir.join(format!("{}-4-speed-83.png", asset.name)))
                    .map_err(|e| e.to_string())?;
                let mut keys = GearKeys::default();
                for (name, time, pressed) in [
                    ("idle", 0.0, 0),
                    ("elapsed", 0.73, 0),
                    ("down", 0.0, 1 << 3),
                    ("hold", 0.30, 1 << 3),
                    ("releasing", 0.42, 0),
                    ("released", 0.51, 0),
                ] {
                    keys.set(pressed, if name == "releasing" { 0.40 } else { time });
                    let frame = gear.frame(960, 540, time, None, &keys, 60)?;
                    frame
                        .save(dir.join(format!("{}-4-{name}.png", asset.name)))
                        .map_err(|e| e.to_string())?;
                }
                let (gear, _) = store.extract_gear_scene(root, 8, None)?;
                for (name, pressed) in [("idle", 0), ("left", 1 << 10), ("right", 1 << 11)] {
                    let mut keys = GearKeys::default();
                    keys.set(pressed, 0.0);
                    let frame = gear.frame(960, 540, 0.0, None, &keys, 60)?;
                    frame
                        .save(dir.join(format!("{}-8-{name}.png", asset.name)))
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(warnings)
        })();
        match tested {
            Ok(warnings) => println!(
                "{}	{:.3}s	{}",
                asset.name,
                started.elapsed().as_secs_f64(),
                warnings.join(", ")
            ),
            Err(error) => errors.push(format!("{}: {error}", asset.name)),
        }
    }
    assert!(count > 0, "No original Gear matched the fixture");
    assert!(
        errors.is_empty(),
        "{} failures:\n{}",
        errors.len(),
        errors.join("\n")
    );
}
