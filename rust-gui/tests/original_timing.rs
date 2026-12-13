use respect2mania::{
    original_demo::TimingInput,
    scene_render::{self, Draw, Viewport},
};
use respect2mania_unity_probe::{
    prefab::{GearScene, TimingPreset, TimingSettings, TimingStyle},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_timing_indicator_uses_the_authored_profiles_marks_and_labels() {
    use TimingPreset::{Hard, Max, Normal};
    use TimingStyle::{Both, BothBack, Indicator, Off, Text};

    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_TIMING_OUTPUT").map(PathBuf::from);
    let mut assets = AssetStore::new();
    let hud = assets.load_source_timing(&aa).unwrap().unwrap();
    let perfects: Vec<_> = (0..40)
        .map(|index| TimingInput::new(f64::from(index) / 10.0, 100, None))
        .collect();

    for preset in [Normal, Hard, Max] {
        for (time, markers) in [
            (0.0, 20),
            (1.8, if preset == Normal { 12 } else { 14 }),
            (
                4.2,
                match preset {
                    Normal => 6,
                    Hard => 8,
                    Max => 10,
                },
            ),
        ] {
            let layers = hud.layers(
                &perfects,
                time,
                TimingSettings {
                    style: Indicator,
                    preset,
                    position: 0,
                },
            );
            let ticks = layers
                .iter()
                .filter(|layer| {
                    layer.order == 391
                        && layer.image.width() == 2
                        && layer.matrix.0[5] == 80.0
                        && layer.matrix.0[4] != 0.0
                })
                .count();
            assert_eq!(ticks, markers, "{preset:?} at {time}");
        }
    }

    let fast = [TimingInput::new(1.0, 80, Some(-2.5))];
    let slow = [TimingInput::new(1.0, 80, Some(2.5))];
    let view = Viewport {
        bounds: GearScene::VIEW,
        width: 960,
        height: 540,
    };
    for (name, samples, time, style, preset, position) in [
        ("idle", &[][..], 0.0, Both, Normal, 0),
        ("fast", &fast[..], 1.1, Both, Normal, 0),
        ("slow-back", &slow[..], 1.1, BothBack, Hard, 1),
        ("narrow", &perfects[..], 4.2, Indicator, Max, 0),
        ("text", &slow[..], 1.1, Text, Normal, -2),
    ] {
        let layers = hud.layers(
            samples,
            time,
            TimingSettings {
                style,
                preset,
                position,
            },
        );
        if name == "fast" {
            assert_eq!(
                layers
                    .iter()
                    .find(|layer| layer.order == 392)
                    .unwrap()
                    .matrix
                    .0[4],
                -40.0
            );
            assert!(
                layers
                    .iter()
                    .find(|layer| layer.order == 520)
                    .unwrap()
                    .matrix
                    .0[4]
                    < 0.0
            );
        } else if name == "text" {
            assert_eq!(layers.len(), 1);
            assert!(layers[0].matrix.0[4] > 0.0);
        }
        if let Some(output) = &output {
            let draws: Vec<_> = layers
                .into_iter()
                .map(|layer| Draw { layer, mask: None })
                .collect();
            scene_render::render(view, &draws)
                .unwrap()
                .save(output.join(format!("rust-{name}.png")))
                .unwrap();
        }
    }
    assert!(hud
        .layers(
            &fast,
            1.1,
            TimingSettings {
                style: Off,
                ..Default::default()
            }
        )
        .is_empty());
}
