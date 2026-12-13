use respect2mania::{catalog, original_demo::FeverState};
use respect2mania_unity_probe::{
    prefab::{GearVariant, OriginalStage, StageFrame},
    selection::Components,
    AssetStore,
};
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_gear_uses_its_authored_portraits_and_song_sprites() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_GEAR_VARIANT_OUTPUT").map(PathBuf::from);
    let catalog = catalog::load_catalog(&aa).unwrap();
    for name in [
        "GearArcaea",
        "GearDNF",
        "GearFirstkiss",
        "GearGkEx",
        "GearMusedash",
        "GearPixelArt",
        "GearS16",
        "GearS19",
        "GearS21",
        "GearSchool",
        "GearSfEx",
        "GearWedding",
        "GearBlueArchive",
    ] {
        let asset = catalog["gear"]
            .iter()
            .find(|asset| asset.name == name)
            .unwrap();
        let mut store = AssetStore::new();
        let root = store.load_prefab(&aa, asset).unwrap();
        let samples = if name == "GearBlueArchive" {
            [
                GearVariant {
                    seed: 0,
                    song_id: Some(689),
                },
                GearVariant {
                    seed: 0,
                    song_id: Some(703),
                },
            ]
        } else {
            [
                GearVariant {
                    seed: 0,
                    song_id: None,
                },
                GearVariant {
                    seed: 4,
                    song_id: None,
                },
            ]
        };
        let mut images = Vec::new();
        for (index, variant) in samples.into_iter().enumerate() {
            let (gear, warnings) = store
                .extract_gear_scene_variant(root, 4, variant, None)
                .unwrap();
            assert!(
                !warnings
                    .iter()
                    .any(|warning| warning.starts_with("Original Gear variant:")),
                "{name}: {warnings:?}"
            );
            let stage = OriginalStage::new(Some(gear), None, 4).unwrap();
            for (label, level) in [("idle", 0), ("fever", 2)] {
                let mut fever = FeverState::default();
                fever.select(level, 0.0);
                let frame = stage
                    .frame(
                        960,
                        540,
                        StageFrame {
                            elapsed: 0.4,
                            demo_time: None,
                            demo_profile: Default::default(),
                            keys: Default::default(),
                            speed_tenths: 60,
                            colours: Default::default(),
                            effects: Default::default(),
                            fever,
                        },
                    )
                    .unwrap();
                if let Some(path) = &output {
                    frame
                        .save(path.join(format!("rust-{name}-{index}-{label}.png")))
                        .unwrap();
                }
                images.push(frame);
            }
        }
        println!(
            "{name}: idle changed {}, Fever changed {}",
            images[0] != images[2],
            images[1] != images[3]
        );
        assert!(
            images[0] != images[2] || images[1] != images[3],
            "{name} uses one authored variant for both selections"
        );
    }
}

#[test]
#[ignore = "requires the original DJMAX installation"]
fn song_art_is_shared_by_export_preview_and_osk() {
    use respect2mania::{note_design::NoteDesign, osk::custom_skin};
    use std::sync::atomic::AtomicBool;

    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_GEAR_VARIANT_OUTPUT").map(PathBuf::from);
    let catalog = catalog::load_catalog(&aa).unwrap();
    let mut store = AssetStore::new();
    let source = custom_skin(&[4], &NoteDesign::default(), false).unwrap();
    let mut previous = None;
    for song in [689, 703] {
        let selection = Components {
            gear: Some("GearBlueArchive".into()),
            gear_variant: GearVariant {
                seed: 0,
                song_id: Some(song),
            },
            ..Default::default()
        };
        let mut skin = source.clone();
        selection
            .apply(&mut store, &aa, &catalog, &mut skin)
            .unwrap();
        let preview = selection
            .prepare_preview(&mut store, &aa, &catalog, source.clone())
            .unwrap();
        let (preview, _) = preview.render(false, &AtomicBool::new(false)).unwrap();
        assert_eq!(preview.rows, skin.rows);
        let stage_bottom = skin.rows[0]
            .1
            .iter()
            .find(|(key, _)| key == "StageBottom")
            .unwrap()
            .1
            .as_str();
        let (exported, density) = skin.preview_image(stage_bottom).unwrap().unwrap();
        let (displayed, displayed_density) = preview.preview_image(stage_bottom).unwrap().unwrap();
        assert_eq!(density, displayed_density);
        assert!(
            exported == displayed,
            "preview and OSK first stage frame for song {song}"
        );
        if let Some(previous) = previous.replace(exported.clone()) {
            assert!(
                exported != previous,
                "The export retained the same song-specific art"
            );
        }
        if let Some(output) = &output {
            respect2mania::osk::write_skin(
                &skin,
                &output.join(format!("blue-archive-{song}.osk")),
                "Blue Archive variant",
                "Respect2Mania",
            )
            .unwrap();
        }
    }
}
