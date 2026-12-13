use respect2mania::{catalog, original_demo::DemoProfile};
use respect2mania_unity_probe::{
    prefab::{OriginalStage, StageFrame, StageOverlays},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_fog_uses_the_native_icon_and_is_repeatable_when_replayed() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_FOG_OUTPUT").map(PathBuf::from);
    let sources = catalog::read_skin_sources(&aa).unwrap();
    let source = sources
        .iter()
        .find(|asset| asset.name == "GearBus")
        .unwrap();
    let mut store = AssetStore::new();
    let root = store.load_prefab(&aa, source).unwrap();
    let (gear, warnings) = store.extract_gear_scene(root, 4, None).unwrap();
    assert!(gear.has_fog(), "{warnings:?}");
    let stage = OriginalStage::new(Some(gear), None, 4).unwrap();
    let frame = |fog_time| {
        stage
            .frame_with_overlays(
                960,
                540,
                StageFrame {
                    elapsed: 0.0,
                    demo_time: None,
                    demo_profile: DemoProfile::Mixed,
                    keys: Default::default(),
                    speed_tenths: 60,
                    colours: Default::default(),
                    effects: Default::default(),
                    fever: Default::default(),
                },
                &[],
                StageOverlays {
                    fog_time,
                    ..Default::default()
                },
            )
            .unwrap()
            .0
    };
    let off = frame(None);
    let icon = frame(Some(0.0));
    let dim = frame(Some(0.4));
    let dense = frame(Some(1.75));
    let mature = frame(Some(4.0));
    assert!(icon != off, "FOG icon");
    assert!(
        dim != icon && dense != dim && mature != dense,
        "FOG particles"
    );
    assert!(frame(Some(1.75)) == dense, "backwards seek");
    assert!(
        frame(Some(0.0)) == icon && frame(None) == off,
        "stop and restart"
    );
    if let Some(output) = output {
        for (label, image) in [
            ("off", off),
            ("icon", icon),
            ("dim", dim),
            ("dense", dense),
            ("mature", mature),
        ] {
            image
                .save(output.join(format!("rust-{label}.png")))
                .unwrap();
        }
    }
}
