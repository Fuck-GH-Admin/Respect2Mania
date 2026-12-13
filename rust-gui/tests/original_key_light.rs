use respect2mania::{catalog, original_demo::DemoProfile};
use respect2mania_unity_probe::{
    prefab::{GearKeys, KeyLight, OriginalStage, PreviewEffects, StageFrame},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn key_light_presets_preserve_key_caps_and_idle_gear() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_KEY_LIGHT_OUTPUT").map(PathBuf::from);
    let sources = catalog::read_skin_sources(&aa).unwrap();
    for name in ["GearBus", "GearArcaea"] {
        let source = sources.iter().find(|asset| asset.name == name).unwrap();
        let mut store = AssetStore::new();
        let root = store.load_prefab(&aa, source).unwrap();
        for mode in [4, 8] {
            let (gear, _) = store.extract_gear_scene(root, mode, None).unwrap();
            let stage = OriginalStage::new(Some(gear), None, mode).unwrap();
            let mut down = GearKeys::default();
            down.set(1 << 3, 0.0);
            let frame = |keys, key_light| {
                stage
                    .frame(
                        960,
                        540,
                        StageFrame {
                            elapsed: 0.3,
                            demo_time: None,
                            demo_profile: DemoProfile::Mixed,
                            keys,
                            speed_tenths: 60,
                            colours: Default::default(),
                            effects: PreviewEffects {
                                key_light,
                                ..Default::default()
                            },
                            fever: Default::default(),
                        },
                    )
                    .unwrap()
            };
            let idle = frame(GearKeys::default(), KeyLight::Off);
            assert!(idle == frame(GearKeys::default(), KeyLight::Full));
            let off = frame(down.clone(), KeyLight::Off);
            assert!(off != idle, "{name} {mode}B pressed key caps");
            if mode == 8 {
                for track in [10, 11] {
                    let mut trigger = GearKeys::default();
                    trigger.set(1 << track, 0.0);
                    assert!(
                        frame(trigger.clone(), KeyLight::Half) != frame(trigger, KeyLight::Off),
                        "{name} 8B trigger {track} beam"
                    );
                }
            }
            for (label, preset) in [
                ("full", KeyLight::Full),
                ("half", KeyLight::Half),
                ("quarter", KeyLight::Quarter),
                ("off", KeyLight::Off),
            ] {
                let image = frame(down.clone(), preset);
                if preset != KeyLight::Off {
                    assert!(image != off, "{name} {mode}B {preset:?} beam");
                }
                if let Some(path) = &output {
                    image
                        .save(path.join(format!("rust-{name}-{mode}-{label}.png")))
                        .unwrap();
                }
            }
        }
    }
}
