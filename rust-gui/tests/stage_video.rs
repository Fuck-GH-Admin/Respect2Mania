#![cfg(feature = "video")]

use respect2mania_unity_probe::stage_video::StageVideo;
use respect2mania_video::Video;
use std::path::PathBuf;

#[test]
fn rejects_inputs_without_a_supported_container_header() {
    assert!(Video::open(vec![]).is_err());
    assert!(Video::open(b"OggS\xff\x00".to_vec()).is_err());
}

#[test]
#[ignore = "requires an installed game and the local media reference captures"]
fn installed_videos_match_the_original_bytes_and_seek_on_their_own_clock() {
    let aa = PathBuf::from(std::env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let reference =
        PathBuf::from(std::env::var_os("R2M_MEDIA_REFERENCE").expect("R2M_MEDIA_REFERENCE"));
    for (kind, file, dimensions) in [
        (StageVideo::Background, "glory-day.webm", (480, 272)),
        (StageVideo::Failure, "failure.mp4", (1920, 1080)),
    ] {
        let bytes = kind.read(&aa, None).unwrap();
        assert_eq!(
            bytes,
            std::fs::read(reference.join(file)).unwrap(),
            "{file} input bytes"
        );
        let mut video = Video::open(bytes).unwrap();
        let first = video.frame_at(0.0).unwrap().unwrap();
        assert_eq!((first.width, first.height), dimensions);
        assert_eq!(first.rgba.len(), first.width * first.height * 4);
        assert_eq!(first.timestamp_ms, 0.0);
        assert!(video.frame_at(0.0).unwrap().is_none());
        let midpoint = video.duration_ms() * 0.5;
        let later = video.frame_at(midpoint).unwrap().unwrap();
        assert!(later.timestamp_ms <= midpoint && later.timestamp_ms > midpoint - 100.0);
        assert_ne!(later.rgba, first.rgba);
        let near_end = video.duration_ms() - 40.0;
        let late = video.frame_at(near_end).unwrap().unwrap();
        assert!(late.timestamp_ms <= near_end && late.timestamp_ms > near_end - 100.0);
        let rewound = video.frame_at(0.0).unwrap().unwrap();
        assert_eq!(rewound.timestamp_ms, first.timestamp_ms);
        assert_eq!(rewound.rgba, first.rgba, "{file} seek to start");
        assert!(video.frame_at(f64::NAN).is_err());
    }
}

#[cfg(feature = "audio")]
#[test]
#[ignore = "requires an installed game and the local media reference captures"]
fn installed_failure_tracks_are_the_original_playable_ogg_files() {
    use respect2mania_audio::FailureSound;
    use respect2mania_unity_probe::stage_video::read_failure_audio;

    let aa = PathBuf::from(std::env::var_os("R2M_DJMAX_AA").expect("R2M_DJMAX_AA"));
    let reference =
        PathBuf::from(std::env::var_os("R2M_MEDIA_REFERENCE").expect("R2M_MEDIA_REFERENCE"));
    let source = read_failure_audio(&aa, None).unwrap();
    let effect = source.effect.as_deref().unwrap();
    let music = source.music.as_deref().unwrap();
    assert_eq!(
        effect,
        std::fs::read(reference.join("failure-effect.ogg")).unwrap()
    );
    assert_eq!(
        music,
        std::fs::read(reference.join("failure-music.ogg")).unwrap()
    );
    assert!(FailureSound::decode(Some(effect), Some(music))
        .unwrap()
        .is_some());
}
