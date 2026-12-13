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

#[test]
#[ignore = "requires the original DJMAX installation"]
fn original_stage_clear_uses_its_own_animation_and_result_atlas() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let interludes = AssetStore::load_stage_interludes(&aa, None).unwrap();
    let clear = interludes.clear.unwrap();
    assert!(interludes.countdown.is_ok());
    assert!((clear.duration() - 1.2).abs() < 1e-5);
    let before = clear.pose(0.45);
    let revealed = clear.pose(0.8);
    let exiting = clear.pose(1.16);
    assert_eq!(before.title, 0.0);
    assert!(before.covers[0][1] > 0.9);
    assert!(revealed.title > 0.9 && !revealed.invert);
    assert!(exiting.title > 0.0 && exiting.title < 0.8 && exiting.invert);
    for sprite in &clear.art {
        assert!(sprite.pixels().any(|pixel| pixel[3] > 0));
    }
    for sprite in &clear.art[2..] {
        assert_eq!(sprite.dimensions(), (362, 362));
    }
}
