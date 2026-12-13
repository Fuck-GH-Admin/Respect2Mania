use respect2mania_unity_probe::AssetStore;
use std::{env, path::PathBuf};

#[test]
#[ignore = "requires the original DJMAX installation"]
fn original_resume_countdown_reads_ngui_art_and_curves() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let countdown = AssetStore::load_resume_countdown(&aa, None).unwrap();
    let samples = [(0.0, None), (0.67, Some(2)), (1.7, Some(1)), (2.7, Some(0))];
    assert!((countdown.duration() - 3.666666746).abs() < 1e-6);
    for (seconds, expected) in samples {
        let pose = countdown.pose(seconds);
        assert_eq!(pose.digit.map(|(index, _)| index), expected);
        if expected.is_some() {
            assert!(pose.ring_fill > 0.0);
            assert_eq!(pose.background_opacity, 1.0);
        }
    }
    for sprite in countdown
        .art
        .digits
        .iter()
        .chain([&countdown.art.ring, &countdown.art.background])
    {
        assert_eq!(sprite.dimensions(), (300, 300));
        assert!(sprite.pixels().any(|pixel| pixel[3] > 0));
    }
}
