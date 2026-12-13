use respect2mania::{catalog::load_catalog, decoration::Slot, original_demo::DemoProfile};
use respect2mania_unity_probe::{
    prefab::{GearKeys, OriginalStage, StageFrame},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn original_stage_mixes_slots_without_moving_lanes_or_importing_donor_controls() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let catalog = load_catalog(&aa).unwrap();
    let mut store = AssetStore::new();
    let mut gear = |name| {
        let asset = catalog["gear"]
            .iter()
            .find(|asset| asset.name == name)
            .unwrap();
        let root = store.load_prefab(&aa, asset).unwrap();
        store.extract_gear_scene(root, 4, None).unwrap().0
    };
    let base = OriginalStage::new(Some(gear("GearBus")), None, 4).unwrap();
    let left = gear("GearAlice");
    let bottom = gear("GearMusedash");
    assert!(left.has_decoration(Slot::Left));
    assert!(bottom.has_decoration(Slot::Bottom));
    let mixed = OriginalStage::new(Some(gear("GearBus")), None, 4)
        .unwrap()
        .with_decoration_gears(
            vec![Slot::Left, Slot::Right, Slot::Bottom],
            vec![(left, vec![Slot::Left]), (bottom, vec![Slot::Bottom])],
        );
    assert!(mixed.uses_key_intervals());

    let mut keys = GearKeys::default();
    keys.record_intervals();
    keys.set(1 << 3, 1.0);
    let state = StageFrame {
        elapsed: 1.1,
        keys,
        demo_time: None,
        demo_profile: DemoProfile::Mixed,
        speed_tenths: 60,
        colours: Default::default(),
        effects: Default::default(),
        fever: Default::default(),
    };
    let original = base.frame(960, 540, state.clone()).unwrap();
    let custom = mixed.frame(960, 540, state.clone()).unwrap();
    let idle = mixed
        .frame(
            960,
            540,
            StageFrame {
                keys: GearKeys::default(),
                ..state
            },
        )
        .unwrap();
    let changed = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
        y.flat_map(|y| x.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| original.get_pixel(x, y) != custom.get_pixel(x, y))
            .count()
    };
    assert_eq!(
        changed(370..590, 10..340),
        0,
        "the base playfield and key beam moved"
    );
    assert!(
        changed(230..350, 260..520) > 200,
        "the left donor was missing"
    );
    assert!(
        changed(610..650, 40..285) > 200,
        "the original right side was still present"
    );
    assert!(
        changed(385..580, 420..522) > 200,
        "the bottom donor was missing"
    );
    assert!(
        custom.enumerate_pixels().any(|(x, y, pixel)| {
            (440..510).contains(&x) && (420..480).contains(&y) && pixel != idle.get_pixel(x, y)
        }),
        "the donor's character did not react to a held button"
    );
    if let Some(output) = env::var_os("R2M_DECORATION_MIX_OUTPUT").map(PathBuf::from) {
        original.save(output.join("source-bus.png")).unwrap();
        custom.save(output.join("source-mixed.png")).unwrap();
        idle.save(output.join("source-mixed-idle.png")).unwrap();
    }
}
