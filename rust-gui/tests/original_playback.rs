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

#[test]
#[ignore = "requires the original DJMAX installation"]
fn original_result_reads_native_ring_layout_badge_and_all_rank_animations() {
    use respect2mania::original_demo::DemoScore;

    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let interludes = AssetStore::load_stage_interludes(&aa, None).unwrap();
    let result = interludes.result.unwrap();
    assert!(interludes.clear.unwrap().perfect_badge_art.is_some());
    let ring = result.ring.expect("native graph curves");
    let score = DemoScore {
        max: 44,
        other: 5,
        breaks: 2,
        ..DemoScore::default()
    };
    let close = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{actual} versus {expected}"
        )
    };
    close(ring.rank_start(score), 3.4225490196078434);
    close(ring.pose(score, 0.4).disc, 0.6292243319457563);
    close(ring.pose(score, 0.8).yellow, 0.0685801136363637);
    close(ring.pose(score, 2.4).purple, 0.09803921568627451);
    close(ring.pose(score, 2.4).rate, 0.8582355940846507);
    close(ring.pose(score, 3.4).score, 0.9994915417147251);
    assert_eq!(result.rank.offset, [0.0, 22.0]);
    close(result.rank.size[0], 424.5750054717064);
    assert_eq!(result.fps, 30);
    let badge = result.badge.expect("native perfect badge");
    assert_eq!(badge.widget.offset, [105.0, -140.0]);
    assert_eq!(badge.widget.size, [160.0, 160.0]);
    assert!(badge.pose(0.0).is_none());
    assert!(badge.pose(1.0).is_some());
    let shine = result.shine.expect("existing rank flare");
    close(shine.duration(), 1.0);
    let flare = shine.poses(0.3);
    assert_eq!(flare.len(), 2);
    let glow = flare.iter().find(|pose| pose.cross.is_none()).unwrap();
    assert!((238..=241).contains(&glow.colour[3]));
    let cross = flare.iter().find(|pose| pose.cross.is_some()).unwrap();
    close(cross.cross.unwrap(), 0.05247407464738245);
    assert!(flare.iter().all(|pose| pose.additive));
    assert!(shine.poses(1.0).is_empty());
    let stars = result.stars.expect("existing S rank stars");
    close(stars.duration(), 3.0);
    let frame = stars.poses(0.9);
    assert_eq!(frame.len(), 3);
    assert!(frame.iter().all(|pose| pose.additive));
    assert!(stars.poses(3.0).is_empty());
    assert_eq!(
        result
            .particles
            .iter()
            .map(|emitter| emitter.particle_count())
            .collect::<Vec<_>>(),
        [150, 30]
    );
    for emitter in &result.particles {
        close(emitter.delay, 0.25);
        assert_eq!(emitter.poses(0.20).count(), 0);
        assert_eq!(emitter.poses(0.40).count(), emitter.particle_count());
        assert_eq!(emitter.poses(0.76).count(), 0);
    }
    for grade in ["S", "A", "B", "C"] {
        let rank = AssetStore::load_rank_frames(&aa, None, grade).unwrap();
        assert_eq!(rank.frames.len(), 56, "{grade}");
        assert!(rank.art.width() <= 2048 && rank.art.height() <= 2048);
        for [x, y, w, h] in rank.frames {
            assert!(
                (y..y + h).any(|py| (x..x + w).any(|px| rank.art.get_pixel(px, py)[3] > 0)),
                "{grade}"
            );
        }
    }
}

#[test]
#[ignore = "requires the original DJMAX installation"]
fn opening_and_all_button_guides_use_the_installed_sprites_and_timing() {
    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let opening = AssetStore::load_stage_interludes(&aa, None)
        .unwrap()
        .opening;
    assert_eq!(opening.background.unwrap().dimensions(), (1920, 1080));
    let eyecatch = opening.eyecatch.unwrap();
    assert_eq!(eyecatch.plate.dimensions(), (277, 124));
    assert_eq!(eyecatch.progress.dimensions(), (2, 2));
    assert_eq!(eyecatch.shine.dimensions(), (60, 4));
    assert_eq!(eyecatch.duration(), 1.0);
    assert_eq!(eyecatch.reveal(0.2), 0.0);
    assert!((eyecatch.reveal(0.45) - 0.743433).abs() < 1e-6);
    assert_eq!(eyecatch.reveal(0.7), 1.0);

    let guides = opening.guides.unwrap();
    for (mode, count, lane) in [
        (4, 12, -180.0),
        (5, 16, -192.0),
        (6, 16, -200.0),
        (8, 20, -200.0),
    ] {
        let guide = &guides[&mode];
        assert_eq!(guide.duration(), 2.0);
        assert!(guide.poses(0.0).is_empty());
        let steady = guide.poses(1.0);
        assert_eq!(steady.len(), count);
        assert!(steady
            .iter()
            .all(|pose| pose.colour[3] == 204 && !pose.additive));
        assert!(steady
            .iter()
            .any(|pose| (pose.matrix.0[4] - lane).abs() < 1e-6));
        let leaving = guide.poses(1.9);
        // 8B shoulders finish fading ahead of the six central buttons.
        assert_eq!(leaving.len(), if mode == 8 { 16 } else { count });
        let fade: std::collections::BTreeSet<_> =
            leaving.iter().map(|pose| pose.colour[3]).collect();
        assert_eq!(fade, std::collections::BTreeSet::from([2, 74]));
        assert!(guide.poses(2.0).is_empty());
    }
}

#[test]
#[ignore = "requires the original DJMAX installation"]
fn installed_max_combo_and_perfect_awards_use_their_authored_masks() {
    use respect2mania::{original_demo::ClearEvent, scene_render::Viewport};
    use respect2mania_unity_probe::prefab::GearScene;

    let aa = PathBuf::from(env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let out = env::var_os("R2M_STAGE_AWARD_OUTPUT").map(PathBuf::from);
    let view = Viewport {
        bounds: GearScene::VIEW,
        width: 960,
        height: 540,
    };
    let mut assets = AssetStore::new();
    let awards = assets.load_stage_awards(&aa).unwrap();
    for (label, event) in [
        ("maxcombo", ClearEvent::MaxCombo),
        ("perfect", ClearEvent::Perfect),
    ] {
        assert_eq!(awards.part_count(event), 6);
        assert_eq!(awards.duration(event), Some(3.5));
        let mut distinct = None;
        for age in [0.20, 0.75, 1.50, 2.55, 3.20] {
            let frame = awards.render(view, event, age).unwrap();
            assert!(frame.pixels().any(|pixel| pixel[3] > 0));
            assert_ne!(distinct.as_ref(), Some(&frame));
            if let Some(out) = &out {
                frame
                    .save(out.join(format!("rust-{label}-{age:.2}.png")))
                    .unwrap();
            }
            distinct = Some(frame);
        }
        let none = awards.render(view, event, 3.5).unwrap();
        assert!(none.pixels().all(|pixel| pixel[3] == 0));
    }
    assert_ne!(
        awards.render(view, ClearEvent::MaxCombo, 2.55).unwrap(),
        awards.render(view, ClearEvent::Perfect, 2.55).unwrap()
    );
}
