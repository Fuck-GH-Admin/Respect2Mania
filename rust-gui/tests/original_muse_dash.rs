use respect2mania::{
    catalog,
    original_demo::{button_tracks, KeyInterval},
};
use respect2mania_unity_probe::{
    prefab::{GearKeys, GearVariant},
    AssetStore,
};
use std::{env, path::PathBuf};

fn keys_at(intervals: &[KeyInterval], time: f64) -> GearKeys {
    let mut edges = Vec::new();
    for interval in intervals {
        edges.push((interval.down, interval.track, true));
        if let Some(up) = interval.up {
            edges.push((up, interval.track, false));
        }
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut keys = GearKeys::default();
    keys.record_intervals();
    let mut pressed = 0;
    for (when, track, down) in edges.into_iter().take_while(|edge| edge.0 <= time) {
        if down {
            pressed |= 1 << track;
        } else {
            pressed &= !(1 << track);
        }
        keys.set(pressed, when);
    }
    keys
}

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_muse_dash_tracks_the_shared_button_and_all_four_key_modes() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let output = env::var_os("R2M_MUSE_DASH_OUTPUT").map(PathBuf::from);
    let library = catalog::load_catalog(&aa).unwrap();
    let asset = library["gear"]
        .iter()
        .find(|asset| asset.name == "GearMusedash")
        .unwrap();
    let mut store = AssetStore::new();
    let root = store.load_prefab(&aa, asset).unwrap();
    for mode in [4, 5, 6, 8] {
        let (gear, warnings) = store
            .extract_gear_scene_variant(root, mode, GearVariant::default(), None)
            .unwrap();
        assert!(
            gear.uses_key_intervals(),
            "{mode}B missing Muse Dash bindings: {warnings:?}"
        );
        let tracks = button_tracks(mode).unwrap();
        let first = tracks[0];
        let second = tracks[1];
        let interval = |track, up| KeyInterval {
            track,
            down: 1.0,
            up: Some(up),
        };
        let hold = [interval(first, 87.0 / 60.0)];
        let chord = [interval(first, 1.1), interval(second, 1.2)];
        let side = [interval(2, 1.3)];
        let idle = GearKeys::default();
        let render = |tick: u32, keys: &GearKeys| {
            gear.frame(960, 540, f64::from(tick) / 60.0, Some(0.5), keys, 60)
                .unwrap()
        };
        assert!(
            render(66, &keys_at(&side, 1.1)) == render(66, &idle),
            "{mode}B side track started a key animation"
        );
        let running = render(66, &idle);
        let attacking = render(66, &keys_at(&hold, 1.1));
        assert!(
            running.enumerate_pixels().any(|(x, y, pixel)| {
                (435..525).contains(&x)
                    && (414..480).contains(&y)
                    && pixel != attacking.get_pixel(x, y)
            }),
            "{mode}B held key never switched the character pose"
        );
        if let Some(output) = &output {
            for (label, intervals, ticks) in [
                (
                    "hold",
                    &hold[..],
                    &[59, 60, 61, 62, 66, 71, 72, 86, 91, 106, 107][..],
                ),
                ("chord", &chord[..], &[85, 86][..]),
                ("side", &side[..], &[66][..]),
            ] {
                for &tick in ticks {
                    let keys = keys_at(intervals, f64::from(tick) / 60.0);
                    render(tick, &keys)
                        .save(output.join(format!("rust-{mode}-{label}-{tick}.png")))
                        .unwrap();
                }
            }
        }
    }
}
