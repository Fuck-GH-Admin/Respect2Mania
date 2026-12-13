use respect2mania::{chart_clock::ChartClock,practice::*,unity_curves::{sample,Keyframe,VisualTween}};
use std::collections::{BTreeMap,BTreeSet};
use std::io::{Cursor,Read};
fn close(a:f64,b:f64){assert!((a-b).abs()<1e-8,"{a} != {b}");}
#[test]
fn clock_and_hold_count(){
    let clock=ChartClock::new(&[(0.0,120.0),(4.0,180.0),(20.0/3.0,120.0)],192).unwrap();
    close(clock.initial_rate(),96.0);close(clock.tick_at(4.0),384.0);close(clock.tick_at(20.0/3.0),768.0);
    for time in [-1.0,0.0,3.0,4.0,5.0,20.0/3.0,9.0]{close(clock.time_at(clock.tick_at(time)),time);}
    let ticks=clock.sustain_times(0.0,1.0,0.3,Some(1.0)).unwrap();
    assert_eq!(ticks.len(),9);close(ticks[0],10.0/96.0);close(ticks[1],20.0/96.0);
    for time in &ticks[2..]{close(*time,97.0/96.0);}
    let crossing = clock.sustain_times(3.12, 4.30, 4.30, Some(4.30)).unwrap();
    assert_eq!(crossing.len(), 8);
    close(*crossing.last().unwrap(), 380.0 / 96.0);
    assert!(clock.sustain_times(0.0,0.01,0.01,None).unwrap().is_empty());
    assert!(ChartClock::new(&[(1.0,120.0)],192).is_err());
    assert!(ChartClock::new(&[(0.0,120.0),(0.0,180.0)],192).is_err());
}

#[test]
fn original_demo_hold_positions_follow_chart_ticks() {
    use respect2mania::original_demo::{button_tracks, DemoChart, POOL_Y};
    let chart = DemoChart::new(8).unwrap();
    assert_eq!(button_tracks(8).unwrap(), &[10, 3, 4, 5, 6, 7, 8, 11]);
    assert_eq!(chart.keys(1.15)[10], Some((true, 1.15)));
    close(chart.measure(4.0), 2.0);
    close(chart.measure(6.0), 3.5);

    let held = chart.notes(2.0, 60, -330.0).find(|note| note.track == 3 && note.hold).unwrap();
    close(held.y, POOL_Y);
    close(held.tail_span.unwrap(), (2.88 - 2.0) * 96.0 * 17.5);

    let dropped = chart.notes(5.63, 60, -330.0)
        .find(|note| note.track == 3 && note.clipped).unwrap();
    assert!(dropped.y < POOL_Y);
    assert_eq!(chart.keys(5.80)[3], Some((true, 5.75)));
    assert_eq!(chart.keys(5.95)[3], Some((false, 5.94)));
    close(chart.measure_lines(4.0, 60).next().unwrap(), POOL_Y);
    assert!(chart.hits(3.51).iter().any(|hit| hit.track == 5 && hit.grade == 80 && hit.contact));
    let missed = chart.hits(5.68).last().unwrap();
    assert_eq!((missed.track, missed.grade, missed.contact), (3, 0, false));
    let timed_out = chart.hits(50.46).last().unwrap();
    assert_eq!((timed_out.track, timed_out.grade, timed_out.contact), (4, 1, false));
    let changes = chart.health_changes();
    assert_eq!(changes[0], (5.68, 0.9375));
    assert_eq!(changes[1], (6.08, 0.9425));
    assert!(changes.iter().any(|change| *change == (47.90, 0.9375)));
    assert!(changes.iter().all(|&(time, _)| time != 45.70 && time != 50.46));
}

#[test]
fn original_fever_combines_same_tick_hits_and_keeps_charge_on_break() {
    use respect2mania::original_demo::DemoChart;
    for mode in [4, 5, 6, 8] {
        let chart = DemoChart::new(mode).unwrap();
        close(chart.background_start(), 1.0);
        for (when, level) in [(8.95, 2), (16.39, 3), (22.510416666667, 4), (28.58, 5), (34.78125, 6), (40.989583333334, 6)] {
            assert!(chart.fever(when - 0.001, 0).progress > 0.95);
            let state = chart.fever(when + 0.001, 0);
            assert_eq!(state.level, level);
            close(state.transition_at.unwrap(), when);
            close(state.progress, 0.0);
        }
        let broken = chart.fever(47.9, 0);
        assert_eq!(broken.level, 0);
        close(broken.progress, 740.0 / 920.0);
        assert_eq!(broken.gear_transition_at, Some(47.9));
        assert_eq!(chart.fever(5.5, 4).level, 4);
        assert_eq!(chart.fever(10.0, 4).level, 0);
        let paused = chart.fever_with_pauses(11.0, 0, &[10.0, 11.0]);
        assert_eq!(paused.level, 0);
        assert_eq!(paused.gear_transition_at, Some(10.0));
        assert_eq!(chart.fever_with_pauses(8.95, 0, &[8.95]).level, 0);
        assert_eq!(chart.fever_with_pauses(16.4, 0, &[10.0, 11.0]).level, 2);
    }
}

#[test]
fn original_score_judges_long_note_endpoints_and_demo_profiles() {
    use respect2mania::original_demo::{DemoChart, DemoProfile};
    for mode in [4, 5, 6, 8] {
        let chart = DemoChart::new(mode).unwrap();
        assert_eq!(chart.score(1.5), chart.score(1.75));
        assert!(chart.hits(1.75).len() > chart.hits(1.5).len());
        assert_eq!(chart.score(2.88).max, 6);
        assert_eq!(chart.score(5.679).points, chart.score(6.0).points);
        assert_eq!(chart.score(5.68).breaks, 1);
        assert_eq!(chart.score(6.0).breaks, 2);
        assert_eq!(chart.score(46.60).points, 904555);
        close(chart.score(46.60).rate, 16282.0 / 167.0);
        let end = chart.score(chart.duration());
        assert_eq!((end.points, end.max, end.other, end.breaks), (938500, 166, 11, 3));
        close(end.rate, 93.85);

        let perfect = DemoChart::with_profile(mode, DemoProfile::Perfect).unwrap();
        assert_eq!(perfect.score(perfect.duration()).points, 1_000_000);
        close(perfect.score(perfect.duration()).rate, 100.0);
        let max_combo = DemoChart::with_profile(mode, DemoProfile::MaxCombo).unwrap();
        assert_eq!(max_combo.score(max_combo.duration()).points, 955166);
        assert_eq!(max_combo.score(max_combo.duration()).breaks, 0);
        let failure = DemoChart::with_profile(mode, DemoProfile::Failure).unwrap();
        close(failure.duration(), 6.58);
        assert_eq!(failure.score(failure.duration()).breaks, 16);
        assert_eq!(failure.health_changes().iter().find(|change| change.1 == 0.0).unwrap().0, failure.duration());
    }
    let chart = DemoChart::with_side_tracks(4, DemoProfile::Mixed, [true, false]).unwrap();
    assert_eq!(chart.score(chart.duration()).points, 948057);
    assert!(chart.hits(chart.duration()).iter().all(|hit| hit.track != 9));
}
#[test]
fn curves_and_tween(){
    let keys=[Keyframe::unweighted(0.0,0.0,1.0,1.0),Keyframe::unweighted(1.0,1.0,1.0,1.0)];
    close(sample(&keys,0.25,false).unwrap(),0.25);close(sample(&keys,0.25,true).unwrap(),0.0);
    let mut weighted=keys;weighted[0].weighted_mode=2;weighted[0].out_weight=0.6;
    assert!((sample(&weighted,0.4,false).unwrap()-0.4).abs()<1e-6);
    weighted[0].out_slope=f64::INFINITY;close(sample(&weighted,0.5,false).unwrap(),0.0);
    let tween=VisualTween{position:[0.0,0.0],scale:[1.0,1.0],alpha:1.0,rgb:[1.0,0.5,0.0],speed:2.0,duration:1.0,
        curves:BTreeMap::from([("m_positionX".to_owned(),keys.to_vec())])};
    close(tween.pose(0.25)[0],0.5);close(tween.pose(2.0)[0],1.0);assert_eq!(tween.tint(0.0),[255,128,0]);
}
#[test]
fn speed_sv_and_lanes(){
    close(scroll_time(1.0),11485.0);assert_eq!(scroll_time(DEFAULT_SPEED) as i32,1435);
    let chart=practice_chart(5).unwrap();
    close(chart.distance_at(4500.0)-chart.distance_at(3500.0),750.0);
    close(chart.distance_at(5500.0)-chart.distance_at(4500.0),1000.0);
    close(chart.y_at(3000.0,3000.0,291.0,DEFAULT_SPEED),291.0);
    for keys in 1..=10{
        let chart=practice_chart(keys).unwrap();
        assert_eq!(key_labels(keys).unwrap().iter().collect::<BTreeSet<_>>().len(),keys);
        assert_eq!(chart.notes.iter().map(|n|n.lane).collect::<BTreeSet<_>>(),(0..keys).collect());
        let mut available=vec![0;keys];
        for note in &chart.notes{assert!(note.start>available[note.lane]);available[note.lane]=note.end.unwrap_or(note.start);}
        let osu=chart.osu();
        for (note,row) in chart.notes.iter().zip(osu.split("[HitObjects]\n").nth(1).unwrap().lines()){
            assert_eq!(row.split(',').next().unwrap().parse::<usize>().unwrap()*keys/512,note.lane);
        }
    }
}
#[test]
fn practice_zip_and_pcm(){
    let chart=practice_chart(5).unwrap();
    let bytes=write_practice_archive(&chart,Cursor::new(Vec::new())).unwrap().into_inner();
    let mut zip=zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(zip.len(),3);
    let mut osu=String::new();zip.by_name("Respect2Mania Skin Check [5K].osu").unwrap().read_to_string(&mut osu).unwrap();
    assert_eq!(osu,chart.osu());assert!(osu.contains("256,192,3000,128,0,5750:"));
    let mut wav=vec![];zip.by_name("check.wav").unwrap().read_to_end(&mut wav).unwrap();
    assert_eq!(&wav[..4],b"RIFF");assert_eq!(&wav[8..12],b"WAVE");
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()),SAMPLE_RATE as u32);
    assert_eq!(wav.len(),44+chart.duration as usize*SAMPLE_RATE/1000*2);
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize,wav.len()-44);
}
#[test]
fn input_chords_hold_release_and_regrab(){
    assert_eq!(hit_result(19.5),Some(0));assert_eq!(hit_result(-19.51),Some(1));
    assert_eq!(hit_result(HIT_WINDOWS[MISS]),Some(MISS));assert!(hit_result(HIT_WINDOWS[MISS]+0.01).is_none());
    let mut state=PracticeState::new(practice_chart(5).unwrap());
    assert!(state.press(0,2000.0));assert!(!state.press(0,2010.0));state.release(0,2020.0);
    state.press(4,2500.0);state.release(4,2520.0);state.press(2,3000.0);
    assert!(state.press(0,3500.0));assert!(state.press(4,3500.0));assert_eq!(state.pressed,BTreeSet::from([0,2,4]));assert_eq!(state.combo,5);
    let mut state=PracticeState::new(practice_chart(5).unwrap());
    state.press(2,2986.0);assert!(state.notes.iter().find(|n|n.note.end.is_some()).unwrap().pinned());
    assert!(state.release(2,5778.0));let hit=state.last_hit.unwrap();assert_eq!(hit.result,0);assert_eq!(hit.offset,Some(28.0));
    assert_eq!(state.hold_lights[&2],(2986.0,Some(5778.0)));
    let mut state=PracticeState::new(practice_chart(5).unwrap());
    state.press(2,3000.0);assert!(!state.release(2,4300.0));
    let hold=state.notes.iter().find(|n|n.note.end.is_some()).unwrap();assert!(!hold.pinned());assert_eq!(hold.missed_at,Some(4300.0));
    state.press(2,4500.0);assert!(state.release(2,5750.0));assert_eq!(state.last_hit.unwrap().result,MISS-1);
}

#[test]
fn successive_misses_do_not_restart_the_combo_break_animation() {
    let mut state = PracticeState::new(practice_chart(4).unwrap());
    assert!(state.press(0, 2000.0));
    state.release(0, 2020.0);
    state.advance(2700.0);
    assert_eq!(state.combo, 0);
    assert_eq!(state.combo_before_break, 1);
    let first_break = state.combo_at;
    state.advance(3600.0);
    assert!(state.last_hit.unwrap().time > first_break);
    assert_eq!(state.combo_at, first_break);
    assert!(state.press(2, 4000.0));
    assert_eq!(state.combo, 1);
    assert_eq!(state.combo_at, 4000.0);
    assert_eq!(state.combo_before_break, 0);
}

#[test]
fn original_clear_counts_combo_breaks_and_continue_penalty() {
    use respect2mania::original_demo::{ClearEvent, DemoChart, DemoProfile};

    // The authored Python demo uses the same score table for each button layout.
    for mode in [4, 5, 6, 8] {
        for (profile, points, best, resumed_best, breaks, grade, event) in [
            (DemoProfile::Mixed, 938_500, 1733, 1443, 2, "A", None),
            (
                DemoProfile::MaxCombo,
                955_166,
                1970,
                1685,
                0,
                "A",
                Some(ClearEvent::MaxCombo),
            ),
            (
                DemoProfile::Perfect,
                1_000_000,
                2025,
                1742,
                0,
                "S",
                Some(ClearEvent::Perfect),
            ),
        ] {
            let chart = DemoChart::with_profile(mode, profile).unwrap();
            let result = chart.result(0, &[]);
            assert_eq!(
                (result.points(), result.best_combo, result.breaks),
                (points, best, breaks)
            );
            assert_eq!((result.grade(), result.clear_event()), (grade, event));
            let resumed = chart.result(0, &[9.5]);
            assert_eq!(
                (resumed.points(), resumed.best_combo, resumed.breaks),
                (points - 10_000, resumed_best, breaks)
            );
            assert_eq!((resumed.grade(), resumed.clear_event()), (grade, event));
        }
    }
}

#[test]
fn original_timing_excludes_hold_ticks_and_preserves_deviations() {
    use respect2mania::original_demo::{DemoChart, DemoProfile, TimingInput};

    let mixed = DemoChart::with_profile(4, DemoProfile::Mixed).unwrap();
    assert_eq!(
        mixed.timing_inputs(1.75),
        [TimingInput::new(1.15, 100, None), TimingInput::new(1.5, 100, None)]
    );
    assert!(mixed.hits(1.75).len() > mixed.timing_inputs(1.75).len());
    let events = mixed.timing_inputs(55.0);
    assert!(events.contains(&TimingInput::new(3.51, 80, Some(-2.5))));
    assert!(events.contains(&TimingInput::new(45.70, 1, None)));
    assert!(events.contains(&TimingInput::new(47.90, 0, None)));
    assert!(events.contains(&TimingInput::new(50.46, 1, None)));
    assert!(events.contains(&TimingInput::new(51.25, 30, Some(7.5))));
    assert!(events.contains(&TimingInput::new(51.48, 30, Some(-7.5))));
    let perfect = DemoChart::with_profile(8, DemoProfile::Perfect).unwrap();
    assert!(perfect.timing_inputs(55.0).iter().all(|event| event.offset == Some(0.0)));
    assert_eq!(mixed.side_warnings(6.0), [None, None]);
    let [left, right] = mixed.side_warnings(7.5);
    assert!((left.unwrap() - (7.5 - 6.166666666666667)).abs() < 1e-9);
    assert!((right.unwrap() - (7.5 - 7.15625)).abs() < 1e-9);
    assert_eq!(
        DemoChart::with_side_tracks(4, DemoProfile::Mixed, [true, false]).unwrap().side_warnings(8.0)[1],
        None
    );
}
