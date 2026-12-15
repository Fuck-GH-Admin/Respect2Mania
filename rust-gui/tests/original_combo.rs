use respect2mania::{catalog, original_demo::ComboStreak};
use respect2mania_unity_probe::{
    prefab::{HudDisplay, OriginalStage, PreviewEffects, StageFrame, StageOverlays},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
fn combo_title_stays_visible_between_hits_and_restarts_after_a_gap() {
    let mut streak = ComboStreak::default();
    streak.hit(1.0, 100, 0, 0.75);
    streak.hit(1.5, 70, 2, 0.75);
    let pose = streak.pose(1.75, 0.75).unwrap();
    assert_eq!(
        (pose.count, pose.hit_age, pose.visible_age),
        (3, 0.25, 0.75)
    );
    assert!(streak.pose(2.25, 0.75).is_none());
    streak.hit(2.5, 100, 6, 0.75);
    let pose = streak.pose(2.75, 0.75).unwrap();
    assert_eq!(
        (pose.count, pose.hit_age, pose.visible_age),
        (8, 0.25, 0.25)
    );
    streak.hit(2.75, 0, 6, 0.75);
    assert!(streak.pose(2.75, 0.75).is_none());
    streak.hit(3.0, 100, 0, 0.75);
    assert_eq!(streak.pose(3.0, 0.75).unwrap().count, 1);
}

#[test]
#[ignore = "requires a local DJMAX installation"]
fn installed_combo_styles_render_and_obey_the_hud_controls() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_COMBO_OUTPUT").map(PathBuf::from);
    let catalogue = catalog::load_catalog(&aa).unwrap();
    assert!(!catalogue["combo"].is_empty());
    let mut errors = Vec::new();
    for asset in &catalogue["combo"] {
        let result = (|| -> Result<(), String> {
            let mut store = AssetStore::new();
            let root = store.load_prefab(&aa, asset)?;
            let combo = store.extract_source_combo(root)?;
            let duration = combo.duration();
            let stage = OriginalStage::new(None, None, 4)?.with_combo(Some(combo));
            let mut streak = ComboStreak::default();
            for _ in 0..12 {
                streak.hit(0.0, 100, 0, duration);
            }
            let render = |elapsed, combo, combo_position| {
                stage
                    .frame_with_overlays(
                        480,
                        270,
                        StageFrame {
                            elapsed,
                            demo_time: None,
                            demo_profile: Default::default(),
                            keys: Default::default(),
                            speed_tenths: 60,
                            colours: Default::default(),
                            effects: PreviewEffects {
                                combo,
                                combo_position,
                                ..Default::default()
                            },
                            fever: Default::default(),
                        },
                        &[],
                        StageOverlays {
                            manual_combo: streak,
                            ..Default::default()
                        },
                    )
                    .map(|(image, _)| image)
            };
            let mut sample = None;
            for tick in 1..16 {
                let elapsed = duration * f64::from(tick) / 16.0;
                let visible = render(elapsed, HudDisplay::Front, 0)?;
                if visible.pixels().any(|pixel| pixel[3] > 0) {
                    sample = Some((elapsed, visible));
                    break;
                }
            }
            let (elapsed, visible) = sample.ok_or("The combo never appears")?;
            let hidden = render(elapsed, HudDisplay::Off, 0)?;
            let expired = render(duration, HudDisplay::Front, 0)?;
            let raised = render(elapsed, HudDisplay::Back, 2)?;
            if hidden.pixels().any(|pixel| pixel[3] > 0) || hidden != expired || raised == visible {
                return Err(
                    "Combo hide, expiry, or position differs from the selected setting".into(),
                );
            }
            if let Some(dir) = &output {
                visible
                    .save(dir.join(format!("{}.png", asset.name)))
                    .map_err(|error| error.to_string())?;
                for percent in [20, 50, 80] {
                    render(duration * f64::from(percent) / 100.0, HudDisplay::Front, 0)?
                        .save(dir.join(format!("{}-{percent}.png", asset.name)))
                        .map_err(|error| error.to_string())?;
                }
            }
            println!(
                "{}: {duration:.6} s visible window, sample at {elapsed:.6} s",
                asset.name
            );
            Ok(())
        })();
        if let Err(error) = result {
            errors.push(format!("{}: {error}", asset.name));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
