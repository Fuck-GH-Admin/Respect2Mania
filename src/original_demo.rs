//! Authored preview chart for inspecting DJMAX skin geometry and animation.
use crate::chart_clock::ChartClock;

pub const POOL_Y: f64 = -216.0;
pub const SIDE_TRACKS: [u8; 2] = [2, 9];
pub const TRIGGER_TRACKS: [u8; 2] = [10, 11];
const HEADER_BPM: f64 = 120.0;
const TICKS_PER_MEASURE: u32 = 192;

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
    missed: bool,
    late_key: Option<(f64, f64)>,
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
            missed: false,
            late_key: None,
        }
    }

    fn key_interval(self) -> Option<(f64, f64)> {
        if SIDE_TRACKS.contains(&self.track) {
            return None;
        }
        if self.missed {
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
        let clipped = (self.missed && time >= self.start) || broken_at.is_some();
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
}

pub struct DemoChart {
    cues: Vec<Cue>,
    clock: ChartClock,
}

impl DemoChart {
    pub fn new(mode: usize) -> Option<Self> {
        let tracks = button_tracks(mode)?;
        let track = |index: usize| tracks[index % tracks.len()];
        let mut cues: Vec<_> = [
            (0, 1.15, 0.0),
            (1, 1.50, 1.38),
            (2, 1.90, 0.0),
            (3, 2.30, 0.0),
            (0, 2.65, 0.0),
            (2, 3.12, 1.18),
            (3, 3.51, 0.0),
            (4, 3.51, 0.0),
            (5, 4.58, 0.84),
            (6, 4.58, 0.84),
            (7, 5.27, 0.0),
        ]
        .into_iter()
        .map(|(index, start, len)| Cue::new(track(index), start, len))
        .collect();
        cues.extend([
            Cue {
                end: 6.00,
                missed: true,
                late_key: Some((5.75, 5.94)),
                ..Cue::new(track(1), 5.59, 0.41)
            },
            Cue {
                end: 7.18,
                ..Cue::new(track(0), 6.08, 1.10)
            },
            Cue::new(SIDE_TRACKS[0], 7.42, 0.76),
            Cue::new(track(tracks.len() - 1), 7.42 + 0.29, 0.0),
            Cue::new(SIDE_TRACKS[1], 8.66, 0.76),
            Cue::new(track(0), 8.66 + 0.29, 0.0),
        ]);
        for index in 0..35 {
            let start = 10.68 + index as f64;
            cues.extend([
                Cue::new(track(index + 1), start, 0.90),
                Cue::new(track(index + 2), start + 0.33, 0.0),
                Cue::new(track(index + 3), start + 0.71, 0.0),
            ]);
        }
        cues.extend([
            Cue {
                end: 46.60,
                missed: true,
                ..Cue::new(SIDE_TRACKS[1], 45.64, 0.96)
            },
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
                ..Cue::new(track(index), time, 0.0)
            });
        }
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        let clock = ChartClock::new(
            &[(0.0, HEADER_BPM), (4.0, 180.0), (20.0 / 3.0, HEADER_BPM)],
            TICKS_PER_MEASURE,
        )
        .expect("valid preview chart tempos");
        Some(Self { cues, clock })
    }

    pub fn duration(&self) -> f64 {
        self.cues.last().expect("authored demo cues").end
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
