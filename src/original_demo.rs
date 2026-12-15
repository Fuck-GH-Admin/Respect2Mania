//! Authored preview chart for inspecting DJMAX skin geometry and animation.
use crate::chart_clock::ChartClock;

pub const POOL_Y: f64 = -216.0;
pub const SIDE_TRACKS: [u8; 2] = [2, 9];
pub const TRIGGER_TRACKS: [u8; 2] = [10, 11];
const HEADER_BPM: f64 = 120.0;
const TICKS_PER_MEASURE: u32 = 192;
const BREAK_DAMAGE: f64 = 0.0625;
const MAX_RECOVERY: f64 = 0.005;
const FEVER_FULL_CHARGE: u16 = 46 * 20;
const MAX_SCORE: u64 = 1_000_000;
const SIDE_WARNING_LEAD_SECONDS: f64 = 1.5;

pub fn button_tracks(mode: usize) -> Option<&'static [u8]> {
    match mode {
        4 => Some(&[3, 4, 5, 6]),
        5 => Some(&[3, 4, 5, 6, 7]),
        6 => Some(&[3, 4, 5, 6, 7, 8]),
        8 => Some(&[10, 3, 4, 5, 6, 7, 8, 11]),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NotePosition {
    pub track: u8,
    pub y: f64,
    pub hold: bool,
    pub tail_span: Option<f64>,
    pub clipped: bool,
}

#[derive(Clone, Copy)]
enum HoldEnding {
    Broken { release: f64, judgement: f64 },
    Late { release: f64, judgement: f64 },
}

#[derive(Clone, Copy)]
struct Cue {
    track: u8,
    start: f64,
    end: f64,
    hold: bool,
    ending: Option<HoldEnding>,
    missed_at: Option<f64>,
    grade: u8,
    late_key: Option<(f64, f64)>,
    timing_offset: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DemoProfile {
    #[default]
    Mixed,
    MaxCombo,
    Perfect,
    Failure,
}

impl DemoProfile {
    pub const ALL: [Self; 4] = [Self::Mixed, Self::MaxCombo, Self::Perfect, Self::Failure];
}

impl Cue {
    fn new(track: u8, start: f64, hold_seconds: f64) -> Self {
        let hold = hold_seconds > 0.0;
        let end = start + if hold { hold_seconds } else { 0.13 };
        Self {
            track,
            start,
            end,
            hold,
            ending: None,
            missed_at: None,
            grade: 100,
            late_key: None,
            timing_offset: None,
        }
    }

    fn key_interval(self) -> Option<(f64, f64)> {
        if SIDE_TRACKS.contains(&self.track) {
            return None;
        }
        if self.missed_at.is_some() {
            return self.late_key;
        }
        let release = match self.ending {
            Some(HoldEnding::Broken { release, .. } | HoldEnding::Late { release, .. }) => release,
            None => self.end,
        };
        Some((self.start, release))
    }

    fn position(
        self,
        clock: &ChartClock,
        time: f64,
        tick: f64,
        units_per_tick: f64,
        floor: f64,
    ) -> Option<NotePosition> {
        let judgement = match self.ending {
            Some(HoldEnding::Broken { judgement, .. } | HoldEnding::Late { judgement, .. }) => {
                judgement
            }
            None => self.end,
        };
        let broken_at = match self.ending {
            Some(HoldEnding::Broken { judgement, .. }) if time >= judgement => Some(judgement),
            _ => None,
        };
        let clipped = (self.missed_at.is_some() && time >= self.start) || broken_at.is_some();
        if !clipped && (time >= self.end.min(judgement) || (!self.hold && time >= self.start)) {
            return None;
        }
        let end = clock.tick_at(self.end);
        let mut head = clock.tick_at(self.start);
        if clipped {
            if (end - tick) * units_per_tick <= -(POOL_Y - floor).max(0.0) {
                return None;
            }
            if let Some(broken_at) = broken_at {
                head = head.max(end.min((clock.tick_at(broken_at) + 0.5).trunc()));
            }
        } else {
            head = head.max(tick);
        }
        let y = POOL_Y + (head - tick) * units_per_tick;
        (y <= 668.0).then_some(NotePosition {
            track: self.track,
            y,
            hold: self.hold,
            tail_span: self.hold.then_some((end - head) * units_per_tick),
            clipped,
        })
    }

    fn append_hits(self, clock: &ChartClock, hits: &mut Vec<DemoHit>) {
        let track = self.track;
        if let Some(when) = self.missed_at {
            let grade = u8::from(SIDE_TRACKS.contains(&track));
            hits.push(DemoHit {
                when,
                track,
                grade,
                contact: false,
                weight: 0,
            });
            return;
        }
        hits.push(DemoHit {
            when: self.start,
            track,
            grade: self.grade,
            contact: true,
            weight: if self.hold { 1 } else { 2 },
        });
        if !self.hold {
            return;
        }
        let (key_up, tail) = match self.ending {
            Some(HoldEnding::Broken { release, judgement }) => (
                release,
                DemoHit {
                    when: judgement,
                    track,
                    grade: 0,
                    contact: false,
                    weight: 2,
                },
            ),
            Some(HoldEnding::Late { release, judgement }) => (
                release,
                DemoHit {
                    when: judgement,
                    track,
                    grade: 1,
                    contact: false,
                    weight: 2,
                },
            ),
            None => (
                self.end,
                DemoHit {
                    when: self.end,
                    track,
                    grade: self.grade,
                    contact: true,
                    weight: 2,
                },
            ),
        };
        let finish = (tail.grade > 1).then_some(tail.when);
        let mut tail = Some(tail);
        for when in clock
            .sustain_times(self.start, self.end, self.end.min(key_up), finish)
            .expect("valid authored hold ticks")
        {
            if tail.is_some_and(|tail| tail.when < when) {
                hits.extend(tail.take());
            }
            hits.push(DemoHit {
                when,
                track,
                grade: self.grade,
                contact: true,
                weight: 1,
            });
        }
        hits.extend(tail);
    }

    fn append_timing(self, events: &mut Vec<TimingInput>) {
        if let Some(when) = self.missed_at {
            events.push(TimingInput::new(
                when,
                u8::from(SIDE_TRACKS.contains(&self.track)),
                None,
            ));
            return;
        }
        events.push(TimingInput::new(self.start, self.grade, self.timing_offset));
        if self.hold {
            let (when, grade) = match self.ending {
                Some(HoldEnding::Broken { judgement, .. }) => (judgement, 0),
                Some(HoldEnding::Late { judgement, .. }) => (judgement, 1),
                None => (self.end, self.grade),
            };
            events.push(TimingInput::new(when, grade, None));
        }
    }

    fn append_scores(self, events: &mut Vec<(f64, u8)>) {
        if let Some(missed_at) = self.missed_at {
            let grade = u8::from(SIDE_TRACKS.contains(&self.track));
            events.push((missed_at, grade));
            if self.hold {
                events.push((self.end.max(missed_at), grade));
            }
        } else {
            events.push((self.start, self.grade));
            if self.hold {
                events.push(match self.ending {
                    Some(HoldEnding::Broken { judgement, .. }) => (judgement, 0),
                    Some(HoldEnding::Late { judgement, .. }) => (judgement, 1),
                    None => (self.end, self.grade),
                });
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemoHit {
    pub when: f64,
    pub track: u8,
    pub grade: u8,
    pub contact: bool,
    pub weight: u8,
}

/// A tap or a long-note endpoint that the FAST/SLOW meter can observe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimingInput {
    pub when: f64,
    pub grade: u8,
    pub offset: Option<f64>,
}

impl TimingInput {
    pub fn new(when: f64, grade: u8, offset: Option<f64>) -> Self {
        Self {
            when,
            grade,
            offset: offset.or_else(|| (grade == 100).then_some(0.0)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FeverState {
    pub level: u8,
    pub transition_at: Option<f64>,
    pub gear_transition_at: Option<f64>,
    pub progress: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ComboStreak {
    count: u32,
    last_hit: f64,
    first_visible: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComboPose {
    pub count: u32,
    pub hit_age: f64,
    pub visible_age: f64,
}

impl ComboStreak {
    pub fn hit(&mut self, time: f64, grade: u8, fever_level: u8, duration: f64) {
        if grade == 0 {
            self.count = 0;
            return;
        }
        if self.count == 0 || time - self.last_hit >= duration {
            self.first_visible = time;
        }
        self.last_hit = time;
        self.count = self.count.saturating_add(u32::from(fever_level.clamp(1, 5)));
    }

    pub fn pose(self, time: f64, duration: f64) -> Option<ComboPose> {
        let age = time - self.last_hit;
        (self.count > 0 && (0.0..duration).contains(&age)).then_some(ComboPose {
            count: self.count,
            hit_age: age,
            visible_age: time - self.first_visible,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DemoScore {
    pub points: u32,
    pub rate: f64,
    pub max: u32,
    pub other: u32,
    pub breaks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearEvent {
    MaxCombo,
    Perfect,
}

impl ClearEvent {
    pub fn sound(self) -> &'static str {
        match self {
            Self::MaxCombo => "maxcombo",
            Self::Perfect => "perfect",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemoResult {
    pub score: DemoScore,
    pub best_combo: u32,
    pub breaks: u32,
    pub continued: bool,
}

impl DemoResult {
    pub fn grade(self) -> &'static str {
        [(97.0, "S"), (90.0, "A"), (80.0, "B")]
            .into_iter()
            .find_map(|(threshold, grade)| (self.score.rate >= threshold).then_some(grade))
            .unwrap_or("C")
    }

    pub fn clear_event(self) -> Option<ClearEvent> {
        if self.breaks > 0 || self.best_combo == 0 {
            None
        } else if self.score.rate == 100.0 {
            Some(ClearEvent::Perfect)
        } else {
            Some(ClearEvent::MaxCombo)
        }
    }

    pub fn points(self) -> u32 {
        self.score
            .points
            .saturating_sub(if self.continued { 10_000 } else { 0 })
    }
}

impl FeverState {
    pub fn select(&mut self, level: u8, time: f64) {
        let level = level.min(6);
        if (self.level == 0) != (level == 0) {
            self.gear_transition_at = Some(time);
        }
        if self.level != level {
            self.level = level;
            self.transition_at = Some(time);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyInterval {
    pub track: u8,
    pub down: f64,
    pub up: Option<f64>,
}

pub struct DemoChart {
    cues: Vec<Cue>,
    hits: Vec<DemoHit>,
    health_changes: Vec<(f64, f64)>,
    scores: Vec<(f64, DemoScore)>,
    timing: Vec<TimingInput>,
    key_presses: Vec<f64>,
    key_intervals: Vec<KeyInterval>,
    side_warnings: [Vec<f64>; 2],
    duration: f64,
    clock: ChartClock,
}

impl DemoChart {
    pub fn new(mode: usize) -> Option<Self> {
        Self::with_profile(mode, DemoProfile::Mixed)
    }

    pub fn with_profile(mode: usize, profile: DemoProfile) -> Option<Self> {
        Self::with_side_tracks(mode, profile, [true; 2])
    }

    pub fn with_side_tracks(mode: usize, profile: DemoProfile, sides: [bool; 2]) -> Option<Self> {
        let tracks = button_tracks(mode)?;
        let cues = Self::authored_cues(tracks, profile, sides);
        let clock = ChartClock::new(
            &[(0.0, HEADER_BPM), (4.0, 180.0), (20.0 / 3.0, HEADER_BPM)],
            TICKS_PER_MEASURE,
        )
        .expect("valid preview chart tempos");
        let mut hits = Vec::new();
        let mut scores = Vec::new();
        let mut timing = Vec::new();
        let mut side_warnings: [Vec<f64>; 2] = Default::default();
        for cue in &cues {
            cue.append_hits(&clock, &mut hits);
            cue.append_scores(&mut scores);
            cue.append_timing(&mut timing);
            if let Some(side) = SIDE_TRACKS.iter().position(|&track| track == cue.track) {
                let head_tick = (clock.tick_at(cue.start) + 0.5).floor();
                let start_tick = (head_tick - SIDE_WARNING_LEAD_SECONDS * clock.initial_rate())
                    .ceil()
                    .max(0.0);
                side_warnings[side].push(clock.time_at(start_tick));
            }
        }
        timing.sort_by(|a, b| a.when.total_cmp(&b.when));
        let mut key_intervals: Vec<_> = cues
            .iter()
            .filter_map(|cue| {
                cue.key_interval().map(|(down, up)| KeyInterval {
                    track: cue.track,
                    down,
                    up: Some(up),
                })
            })
            .collect();
        key_intervals.sort_by(|a, b| a.down.total_cmp(&b.down));
        let key_presses = key_intervals.iter().map(|interval| interval.down).collect();
        hits.sort_by(|a, b| a.when.total_cmp(&b.when));
        scores.sort_by(|a, b| a.0.total_cmp(&b.0));
        let total = scores.len() as u64;
        let mut grade_sum = 0;
        let mut score = DemoScore::default();
        let scores = scores
            .into_iter()
            .map(|(when, grade)| {
                grade_sum += u64::from(grade);
                match grade {
                    100 => score.max += 1,
                    0 => score.breaks += 1,
                    _ => score.other += 1,
                }
                score.points = (MAX_SCORE * grade_sum / (100 * total)) as u32;
                score.rate = grade_sum as f64 / f64::from(score.max + score.other + score.breaks);
                (when, score)
            })
            .collect();
        let health_changes = Self::record_health(&hits);
        let mut duration = cues
            .iter()
            .map(|cue| cue.end.max(cue.key_interval().map_or(0.0, |(_, up)| up)))
            .chain(hits.last().map(|hit| hit.when))
            .fold(0.0, f64::max);
        if profile == DemoProfile::Failure {
            if let Some(&(when, _)) = health_changes.iter().find(|&&(_, health)| health == 0.0) {
                duration = when;
            }
        }
        Some(Self {
            cues,
            hits,
            health_changes,
            scores,
            timing,
            key_presses,
            key_intervals,
            side_warnings,
            duration,
            clock,
        })
    }

    fn authored_cues(tracks: &[u8], profile: DemoProfile, sides: [bool; 2]) -> Vec<Cue> {
        let track = |index: usize| tracks[index % tracks.len()];
        let mut cues: Vec<_> = [
            (0, 1.15, 0.0, 100),
            (1, 1.50, 1.38, 100),
            (2, 1.90, 0.0, 100),
            (3, 2.30, 0.0, 100),
            (0, 2.65, 0.0, 100),
            (2, 3.12, 1.18, 100),
            (3, 3.51, 0.0, 80),
            (4, 3.51, 0.0, 100),
            (5, 4.58, 0.84, 100),
            (6, 4.58, 0.84, 100),
            (7, 5.27, 0.0, 100),
        ]
        .into_iter()
        .map(|(index, start, len, grade)| Cue {
            grade,
            timing_offset: (grade == 80).then_some(-2.5),
            ..Cue::new(track(index), start, len)
        })
        .collect();
        if profile == DemoProfile::Failure {
            cues.truncate(4);
            for index in 0..18 {
                let start = f64::from(320 + 22 * index) / 100.0;
                cues.push(Cue {
                    missed_at: Some(start + 0.08),
                    ..Cue::new(track(index as usize), start, 0.0)
                });
            }
            return cues;
        }
        cues.extend([
            Cue {
                end: 6.00,
                missed_at: Some(5.68),
                late_key: Some((5.75, 5.94)),
                ..Cue::new(track(1), 5.59, 0.41)
            },
            Cue {
                end: 7.18,
                ..Cue::new(track(0), 6.08, 1.10)
            },
        ]);
        for (index, (start, opposite)) in [(7.42, track(tracks.len() - 1)), (8.66, track(0))]
            .into_iter()
            .enumerate()
        {
            if sides[index] {
                cues.push(Cue::new(SIDE_TRACKS[index], start, 0.76));
                cues.push(Cue::new(opposite, start + 0.29, 0.0));
            }
        }
        for index in 0..35 {
            let start = 10.68 + index as f64;
            cues.extend([
                Cue::new(track(index + 1), start, 0.90),
                Cue::new(track(index + 2), start + 0.33, 0.0),
                Cue::new(track(index + 3), start + 0.71, 0.0),
            ]);
        }
        if sides[1] {
            cues.push(Cue {
                end: 46.60,
                missed_at: Some(45.70),
                ..Cue::new(SIDE_TRACKS[1], 45.64, 0.96)
            });
        }
        cues.extend([
            Cue {
                ending: Some(HoldEnding::Broken {
                    release: 47.90,
                    judgement: 47.90,
                }),
                end: 48.80,
                ..Cue::new(track(1), 47.63, 1.17)
            },
            Cue::new(track(tracks.len() - 1), 48.28, 0.0),
            Cue {
                ending: Some(HoldEnding::Late {
                    release: 50.72,
                    judgement: 50.46,
                }),
                end: 50.20,
                ..Cue::new(track(2), 49.05, 1.15)
            },
            Cue::new(track(0), 50.91, 0.0),
        ]);
        for index in 0..7 {
            let time = 51.25 + index as f64 * 0.23;
            cues.push(Cue {
                end: time + 0.12,
                grade: 30,
                timing_offset: Some(if index % 2 == 0 { 7.5 } else { -7.5 }),
                ..Cue::new(track(index), time, 0.0)
            });
        }
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        for cue in &mut cues {
            match profile {
                DemoProfile::Perfect => {
                    cue.grade = 100;
                    cue.ending = None;
                    cue.timing_offset = None;
                    cue.missed_at = None;
                    cue.late_key = None;
                }
                DemoProfile::MaxCombo => {
                    if !SIDE_TRACKS.contains(&cue.track) && cue.missed_at.is_some() {
                        cue.missed_at = None;
                        cue.late_key = None;
                    } else if matches!(cue.ending, Some(HoldEnding::Broken { .. })) {
                        cue.ending = None;
                    }
                }
                _ => {}
            }
        }
        cues
    }

    fn record_health(hits: &[DemoHit]) -> Vec<(f64, f64)> {
        let mut health_changes: Vec<(f64, f64)> = Vec::new();
        for hit in hits {
            let previous = health_changes.last().map_or(1.0, |&(_, health)| health);
            let health = match hit.grade {
                0 => (previous - BREAK_DAMAGE).max(0.0),
                90..=100 => (previous + MAX_RECOVERY * f64::from(hit.grade) / 100.0).min(1.0),
                _ => continue,
            };
            if health != previous {
                if health_changes
                    .last()
                    .is_some_and(|&(when, _)| when == hit.when)
                {
                    health_changes.pop();
                }
                if health != health_changes.last().map_or(1.0, |&(_, value)| value) {
                    health_changes.push((hit.when, health));
                }
            }
        }
        health_changes
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn score(&self, time: f64) -> DemoScore {
        let end = self.scores.partition_point(|&(when, _)| when <= time);
        self.scores[..end]
            .last()
            .map_or(DemoScore::default(), |&(_, score)| score)
    }

    pub fn timing_inputs(&self, time: f64) -> &[TimingInput] {
        &self.timing[..self.timing.partition_point(|event| event.when <= time)]
    }

    pub fn key_press_times(&self, time: f64) -> &[f64] {
        &self.key_presses[..self.key_presses.partition_point(|&when| when <= time)]
    }

    pub fn key_intervals(&self) -> &[KeyInterval] {
        &self.key_intervals
    }

    pub fn side_warnings(&self, time: f64) -> [Option<f64>; 2] {
        self.side_warnings.each_ref().map(|times| {
            let end = times.partition_point(|&start| start <= time);
            times[..end].last().map(|start| time - start)
        })
    }

    pub fn hits(&self, time: f64) -> &[DemoHit] {
        let index = self.hits.partition_point(|hit| hit.when <= time);
        &self.hits[..index]
    }

    pub fn health_changes(&self) -> &[(f64, f64)] {
        &self.health_changes
    }

    pub fn fever(&self, time: f64, initial_level: u8) -> FeverState {
        self.fever_with_pauses(time, initial_level, &[])
    }

    pub fn fever_with_pauses(&self, time: f64, initial_level: u8, pauses: &[f64]) -> FeverState {
        self.fever_and_combo(time, initial_level, pauses, 0.0).0
    }

    pub fn preview_fever_and_combo(
        &self,
        time: f64,
        initial_level: u8,
        pauses: &[f64],
        combo_duration: f64,
    ) -> (FeverState, Option<ComboPose>) {
        let (fever, combo, _, _) = self.fever_and_combo(time, initial_level, pauses, combo_duration);
        (fever, combo.pose(time, combo_duration))
    }

    pub fn result(&self, initial_level: u8, pauses: &[f64]) -> DemoResult {
        let (_, _, best_combo, breaks) =
            self.fever_and_combo(self.duration, initial_level, pauses, 0.0);
        DemoResult {
            score: self.score(self.duration),
            best_combo,
            breaks,
            continued: !pauses.is_empty(),
        }
    }

    fn fever_and_combo(
        &self,
        time: f64,
        initial_level: u8,
        pauses: &[f64],
        combo_duration: f64,
    ) -> (FeverState, ComboStreak, u32, u32) {
        let automatic = initial_level == 0;
        let mut state = FeverState::default();
        state.select(initial_level, 0.0);
        let mut charge = 0;
        let mut combo = ComboStreak::default();
        let (mut best_combo, mut breaks) = (0, 0);
        let mut pauses = pauses
            .iter()
            .copied()
            .take_while(|&when| when <= time)
            .peekable();
        let mut hits = self.hits(time).iter().peekable();
        while let Some(hit) = hits.next() {
            while pauses.peek().is_some_and(|&when| when < hit.when) {
                state.select(0, pauses.next().expect("pending pause"));
            }
            combo.hit(hit.when, hit.grade, state.level, combo_duration);
            if hit.grade == 0 {
                breaks += 1;
                state.select(0, hit.when);
            } else {
                best_combo = best_combo.max(combo.count);
                if automatic && hit.grade >= 60 {
                    charge += u16::from(hit.weight) * u16::from(hit.grade / 10);
                }
            }
            if charge >= FEVER_FULL_CHARGE && hits.peek().is_none_or(|next| next.when != hit.when) {
                charge = 0;
                state.level = (state.level + 1).clamp(2, 6);
                state.transition_at = Some(hit.when);
                state.gear_transition_at = Some(hit.when);
            }
        }
        for when in pauses {
            state.select(0, when);
        }
        state.progress = f64::from(charge) / f64::from(FEVER_FULL_CHARGE);
        (state, combo, best_combo, breaks)
    }

    pub fn background_start(&self) -> f64 {
        self.clock.time_at(96.0)
    }

    /// A displayed speed of 1.0 stores ten speed units. The original
    /// default scroll mode scales distance per tick by 35 / header BPM.
    fn units_per_tick(speed_tenths: u16) -> f64 {
        35.0 * f64::from(speed_tenths) / HEADER_BPM
    }

    pub fn measure(&self, time: f64) -> f64 {
        self.clock.tick_at(time) / f64::from(self.clock.ticks_per_measure)
    }

    pub fn notes(
        &self,
        time: f64,
        speed: u16,
        floor: f64,
    ) -> impl Iterator<Item = NotePosition> + '_ {
        let tick = self.clock.tick_at(time);
        let scale = Self::units_per_tick(speed);
        self.cues
            .iter()
            .filter_map(move |cue| cue.position(&self.clock, time, tick, scale, floor))
    }

    pub fn measure_lines(&self, time: f64, speed: u16) -> impl Iterator<Item = f64> {
        let tick = self.clock.tick_at(time);
        let measure = f64::from(self.clock.ticks_per_measure);
        let scale = Self::units_per_tick(speed.max(1));
        let first = (tick / measure).floor() as i32;
        let last = ((tick + (540.0 - POOL_Y) / scale) / measure).floor() as i32;
        (first..=last).map(move |line| POOL_Y + (f64::from(line) * measure - tick) * scale)
    }

    pub fn keys(&self, time: f64) -> [Option<(bool, f64)>; 16] {
        let mut keys = [None; 16];
        for cue in self.cues.iter().take_while(|cue| cue.start <= time) {
            if let Some((down, up)) = cue.key_interval() {
                if time >= down {
                    keys[usize::from(cue.track)] =
                        Some(if time < up { (true, down) } else { (false, up) });
                }
            }
        }
        keys
    }
}
