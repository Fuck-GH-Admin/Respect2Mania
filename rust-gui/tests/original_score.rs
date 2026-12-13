use respect2mania::{catalog::load_catalog, original_demo::DemoProfile};
use respect2mania_unity_probe::{
    AssetStore,
    prefab::{OriginalStage, StageFrame},
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires a local DJMAX installation"]
fn installed_gear_draws_original_score_and_rate() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let catalogue = load_catalog(&aa).unwrap();
    let output = env::var_os("R2M_SCORE_OUTPUT").map(PathBuf::from);
    let selected = env::var("R2M_SCORE_FILTER").ok();
    let mut errors = Vec::new();
    let mut count = 0;
    for asset in &catalogue["gear"] {
        if selected
            .as_ref()
            .is_some_and(|names| !names.split(',').any(|name| name == asset.name))
        {
            continue;
        }
        count += 1;
        let result = (|| {
            let mut store = AssetStore::new();
            let root = store.load_prefab(&aa, asset)?;
            for mode in [4, 5, 6, 8] {
                let (gear, warnings) = store.extract_gear_scene(root, mode, None)?;
                if let Some(warning) = warnings
                    .iter()
                    .find(|warning| warning.starts_with("Original score text"))
                {
                    return Err(warning.clone());
                }
                let stage = OriginalStage::new(Some(gear), None, mode)?;
                let sample: &[(f64, DemoProfile, &str)] = if output.is_some() {
                    &[
                        (0.0, DemoProfile::Mixed, "idle"),
                        (2.885, DemoProfile::Mixed, "hold"),
                        (5.69, DemoProfile::Mixed, "miss"),
                        (16.58, DemoProfile::Mixed, "fever"),
                        (29.04, DemoProfile::Mixed, "restore"),
                        (52.75, DemoProfile::Perfect, "perfect"),
                        (6.58, DemoProfile::Failure, "failed"),
                    ]
                } else {
                    &[(3.51, DemoProfile::Mixed, "mixed")]
                };
                for &(time, profile, name) in sample {
                    let frame = stage.frame(
                        960,
                        540,
                        StageFrame {
                            elapsed: time,
                            demo_time: (name != "idle").then_some(time),
                            demo_profile: profile,
                            keys: Default::default(),
                            speed_tenths: 60,
                            colours: Default::default(),
                            effects: Default::default(),
                            fever: Default::default(),
                        },
                    )?;
                    if frame.pixels().all(|pixel| pixel[3] == 0) {
                        return Err(format!("fully transparent {mode}B score sample"));
                    }
                    if let Some(dir) = &output {
                        frame
                            .save(dir.join(format!("{}-{mode}-{name}.png", asset.name)))
                            .map_err(|error| error.to_string())?;
                    }
                }
            }
            Ok(())
        })();
        match result {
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
    println!("{count} Gear × 4 modes");
}
