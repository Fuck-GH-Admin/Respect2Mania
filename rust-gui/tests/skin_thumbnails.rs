use respect2mania::catalog;
use respect2mania_unity_probe::{prefab::NoteShape, AssetStore};
use std::{collections::HashMap, env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_skin_library_uses_original_art_and_trimmed_note_shapes() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let out = env::var_os("R2M_THUMBNAIL_OUTPUT").map(PathBuf::from);
    let assets = catalog::read_skin_sources(&aa).unwrap();
    let library = catalog::catalog_from_sources(assets.iter().cloned()).unwrap();
    let minis: HashMap<_, _> = assets
        .iter()
        .filter(|asset| {
            asset.category == "mini_gear" && asset.resource_type == "UnityEngine.Sprite"
        })
        .map(|asset| {
            (
                asset
                    .name
                    .to_lowercase()
                    .trim_start_matches("mini")
                    .to_owned(),
                asset,
            )
        })
        .collect();
    let mut store = AssetStore::new();
    let mut failures = Vec::new();
    for category in ["note", "gear", "judgement", "combo"] {
        for asset in &library[category] {
            let thumbnail =
                store.skin_thumbnail(&aa, asset, minis.get(&asset.name.to_lowercase()).copied());
            store.clear_cache();
            match thumbnail {
                Err(error) => failures.push(format!("{}: {error}", asset.address)),
                Ok(thumbnail) => {
                    assert!(
                        thumbnail.image.pixels().any(|pixel| pixel[3] > 35),
                        "{}",
                        asset.address
                    );
                    assert_eq!(
                        thumbnail.shape.is_some(),
                        category == "note",
                        "{}",
                        asset.address
                    );
                    if asset.name == "NoteSummer" {
                        assert_eq!(thumbnail.shape, Some(NoteShape::Ball));
                    } else if asset.name == "NoteTradition" {
                        assert_eq!(thumbnail.shape, Some(NoteShape::Brick));
                    }
                    if let Some(out) = &out {
                        thumbnail
                            .image
                            .save(out.join(format!("{category}-{}.png", asset.name)))
                            .unwrap();
                    }
                }
            }
        }
        println!("{category}: {} thumbnail sources", library[category].len());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
