use respect2mania::catalog;
use respect2mania_unity_probe::{
    prefab::{GearKeys, GearVariant, OriginalStage, StageFrame},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn fermion_reuses_its_spark_pool_for_live_and_demo_keys() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_FERMION_OUTPUT").map(PathBuf::from);
    let catalog = catalog::load_catalog(&aa).unwrap();
    let asset = catalog["gear"]
        .iter()
        .find(|asset| asset.name == "GearFermion")
        .unwrap();
    let mut store = AssetStore::new();
    let root = store.load_prefab(&aa, asset).unwrap();
    for mode in [4, 8] {
        let (gear, warnings) = store
            .extract_gear_scene_variant(root, mode, GearVariant::default(), None)
            .unwrap();
        assert!(
            !warnings
                .iter()
                .any(|warning| warning.starts_with("Original Fermion sparks:")),
            "{warnings:?}"
        );
        let stage = OriginalStage::new(Some(gear), None, mode).unwrap();
        assert!(stage.visual_duration() > 0.0);
        let frame = |elapsed, keys, demo_time| {
            stage
                .frame(
                    960,
                    540,
                    StageFrame {
                        elapsed,
                        demo_time,
                        demo_profile: Default::default(),
                        keys,
                        speed_tenths: 60,
                        colours: Default::default(),
                        effects: Default::default(),
                        fever: Default::default(),
                    },
                )
                .unwrap()
        };
        let mut keys = GearKeys::default();
        let idle = frame(0.23, keys.clone(), None);
        keys.set(1 << 3, 0.06);
        keys.set(0, 0.10);
        let first = frame(0.12, keys.clone(), None);
        keys.set(1 << 4, 0.18);
        keys.set(0, 0.22);
        let second = frame(0.23, keys, None);
        assert!(first != second && second != idle);
        assert!(
            frame(1.21, GearKeys::default(), Some(1.21))
                != frame(1.14, GearKeys::default(), Some(1.14))
        );
        if let Some(output) = output.as_ref().filter(|_| mode == 4) {
            for (label, image) in [("idle", idle), ("first", first), ("second", second)] {
                image
                    .save(output.join(format!("rust-{label}.png")))
                    .unwrap();
            }
        }
    }
}
