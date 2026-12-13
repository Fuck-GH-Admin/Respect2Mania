use respect2mania::{catalog, scene_render::Viewport};
use respect2mania_unity_probe::{
    prefab::{GearScene, SideAlarm, SideSettings},
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_side_warnings_split_panel_and_light_and_move_only_the_panel() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_SIDE_WARNING_OUTPUT").map(PathBuf::from);
    let assets = catalog::read_skin_sources(&aa).unwrap();
    let view = Viewport {
        bounds: GearScene::VIEW,
        width: 960,
        height: 540,
    };
    for name in ["GearBus", "GearAlice", "GearArcaea", "GearVex2"] {
        let asset = assets
            .iter()
            .find(|asset| asset.category == "gear" && asset.name == name)
            .unwrap();
        let mut store = AssetStore::new();
        let root = store.load_prefab(&aa, asset).unwrap();
        for mode in [4, 5, 6, 8] {
            let (gear, _) = store.extract_gear_scene(root, mode, None).unwrap();
            if !gear.has_side_warnings() {
                assert_ne!(name, "GearBus");
                continue;
            }
            let idle = gear
                .render_side_warning(view, 0.35, [None; 2], SideSettings::default())
                .unwrap();
            for (side, warning) in [[Some(0.35), None], [None, Some(0.35)]]
                .into_iter()
                .enumerate()
            {
                let render = |alarm, panel_position| {
                    gear.render_side_warning(
                        view,
                        0.35,
                        warning,
                        SideSettings {
                            alarm,
                            panel_position,
                        },
                    )
                    .unwrap()
                };
                let full = render(SideAlarm::Full, 0);
                let panel = render(SideAlarm::Panel, 0);
                let light = render(SideAlarm::Light, 0);
                let moved = render(SideAlarm::Full, -4);
                assert_ne!(full, idle, "{name} {mode}B side {side}");
                assert_ne!(panel, idle, "{name} panel");
                assert_ne!(light, idle, "{name} light");
                assert_ne!(full, moved, "{name} panel move");
                assert_eq!(light, render(SideAlarm::Light, -4));
                assert_eq!(idle, render(SideAlarm::Off, 0));
                assert_eq!(
                    idle,
                    gear.render_side_warning(view, 0.35, [Some(9.0); 2], SideSettings::default())
                        .unwrap()
                );
                if let Some(out) = output.as_ref().filter(|_| name == "GearBus" && mode == 4) {
                    for (label, image) in [
                        ("full", full),
                        ("panel", panel),
                        ("light", light),
                        ("moved", moved),
                        ("idle", idle.clone()),
                    ] {
                        image
                            .save(out.join(format!("rust-{side}-{label}.png")))
                            .unwrap();
                    }
                }
            }
        }
    }
}
