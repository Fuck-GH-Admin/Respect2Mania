use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const FAILURE_REPLAY_DELAY: Duration = Duration::from_secs(3);

const EYECATCH_FADE: f64 = 0.65;
const GUIDE_OVERLAP: f64 = 0.30;

#[derive(Clone, Copy, Default)]
pub struct LeadIn {
    pub eyecatch: f64,
    pub guide: f64,
}

pub struct LeadInPose {
    pub eyecatch: Option<(f64, f64)>,
    pub guide: Option<f64>,
}

impl LeadIn {
    fn guide_start(self) -> f64 {
        if self.eyecatch > 0.0 {
            self.eyecatch + EYECATCH_FADE - self.guide.min(GUIDE_OVERLAP)
        } else {
            0.0
        }
    }

    fn duration(self) -> f64 {
        self.guide_start() + self.guide
    }

    fn pose(self, elapsed: f64) -> LeadInPose {
        let guide_age = elapsed - self.guide_start();
        let remaining = self.eyecatch + EYECATCH_FADE - elapsed;
        let eyecatch = (self.eyecatch > 0.0 && remaining > 0.0).then(|| {
            (
                elapsed.min(self.eyecatch),
                (remaining / EYECATCH_FADE).min(1.0),
            )
        });
        LeadInPose {
            eyecatch,
            guide: (0.0..self.guide).contains(&guide_age).then_some(guide_age),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Phase {
    Preparing,
    LeadIn {
        since: Instant,
        timing: LeadIn,
    },
    Playing {
        position: f64,
        since: Instant,
    },
    Paused {
        position: f64,
    },
    Resuming {
        position: f64,
        since: Instant,
        duration: Duration,
    },
    Clearing {
        position: f64,
        since: Instant,
    },
    Failed {
        position: f64,
        since: Instant,
    },
}

#[derive(Default)]
pub struct DemoPlayback {
    pub phase: Option<Phase>,
    pub pauses: Arc<Vec<f64>>,
}

impl DemoPlayback {
    pub fn prepare(&mut self) {
        self.phase = Some(Phase::Preparing);
        self.pauses = Arc::default();
    }

    pub fn start(&mut self, now: Instant, timing: LeadIn) {
        self.phase = Some(if timing.duration() > 0.0 {
            Phase::LeadIn { since: now, timing }
        } else {
            Phase::Playing {
                position: 0.0,
                since: now,
            }
        });
        self.pauses = Arc::default();
    }

    pub fn lead_in(&self, now: Instant) -> Option<LeadInPose> {
        match self.phase {
            Some(Phase::LeadIn { since, timing }) => {
                Some(timing.pose(now.saturating_duration_since(since).as_secs_f64()))
            }
            _ => None,
        }
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    pub fn position(&self, now: Instant) -> Option<f64> {
        Some(match self.phase? {
            Phase::Preparing => return None,
            Phase::LeadIn { .. } => 0.0,
            Phase::Playing { position, since } => {
                position + now.saturating_duration_since(since).as_secs_f64()
            }
            Phase::Paused { position }
            | Phase::Resuming { position, .. }
            | Phase::Clearing { position, .. }
            | Phase::Failed { position, .. } => position,
        })
    }

    pub fn toggle_pause(&mut self, now: Instant, countdown: Duration) -> bool {
        match self.phase {
            Some(Phase::Playing { .. }) => {
                let position = self.position(now).expect("active demo");
                Arc::make_mut(&mut self.pauses).push(position);
                self.phase = Some(Phase::Paused { position });
            }
            Some(Phase::Paused { position }) if countdown.is_zero() => {
                self.phase = Some(Phase::Playing {
                    position,
                    since: now,
                });
            }
            Some(Phase::Paused { position }) => {
                self.phase = Some(Phase::Resuming {
                    position,
                    since: now,
                    duration: countdown,
                });
            }
            Some(Phase::Resuming { position, .. }) => {
                self.phase = Some(Phase::Paused { position });
            }
            _ => return false,
        }
        true
    }

    pub fn advance(&mut self, now: Instant, duration: f64, failure: bool) -> bool {
        match self.phase {
            Some(Phase::LeadIn { since, timing }) => {
                let end = since + Duration::from_secs_f64(timing.duration());
                if now < end {
                    return false;
                }
                self.phase = Some(Phase::Playing {
                    position: 0.0,
                    since: end,
                });
            }
            Some(Phase::Resuming {
                position,
                since,
                duration,
            }) => {
                let elapsed = now.saturating_duration_since(since);
                if elapsed < duration {
                    return false;
                }
                self.phase = Some(Phase::Playing {
                    position,
                    since: since + duration,
                });
            }
            Some(Phase::Playing { position, since }) => {
                let position = position + now.saturating_duration_since(since).as_secs_f64();
                if failure && position >= duration {
                    self.phase = Some(Phase::Failed {
                        position: duration,
                        since: now,
                    });
                } else if position >= duration {
                    self.phase = Some(Phase::Clearing {
                        position: duration,
                        since: now - Duration::from_secs_f64(position - duration),
                    });
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_and_countdown_freeze_the_chart_and_failure_never_advances_it() {
        let origin = Instant::now();
        let at = |seconds| origin + Duration::from_secs_f64(seconds);
        let mut demo = DemoPlayback::default();
        demo.start(origin, LeadIn::default());
        assert!(demo.toggle_pause(at(2.0), Duration::ZERO));
        assert!(demo.toggle_pause(at(4.0), Duration::from_secs(3)));
        assert!(!demo.advance(at(6.9), 6.58, true));
        assert_eq!(demo.position(at(6.9)), Some(2.0));
        assert!(demo.advance(at(7.0), 6.58, true));
        assert_eq!(demo.position(at(7.5)), Some(2.5));
        assert_eq!(demo.pauses.as_slice(), &[2.0]);
        assert!(demo.advance(at(12.0), 6.58, true));
        assert!(!demo.toggle_pause(at(13.0), Duration::ZERO));
        assert_eq!(demo.position(at(24.0)), Some(6.58));
        assert!(!demo.advance(at(24.0), 6.58, true));
        demo.start(at(25.0), LeadIn::default());
        assert!(demo.pauses.is_empty());
        assert_eq!(demo.position(at(25.0)), Some(0.0));
    }
    #[test]
    fn intro_overlaps_the_key_guide_before_the_chart_clock_starts() {
        let origin = Instant::now();
        let at = |seconds| origin + Duration::from_secs_f64(seconds);
        let mut demo = DemoPlayback::default();
        demo.prepare();
        assert!(demo.position(origin).is_none());
        let timing = LeadIn {
            eyecatch: 1.0,
            guide: 2.0,
        };
        demo.start(origin, timing);
        assert_eq!(demo.lead_in(at(0.5)).unwrap().eyecatch, Some((0.5, 1.0)));
        assert!(demo.lead_in(at(0.5)).unwrap().guide.is_none());
        let overlap = demo.lead_in(at(1.5)).unwrap();
        let age = overlap.guide.unwrap();
        assert!((age - 0.15).abs() < 1e-9);
        assert!((overlap.eyecatch.unwrap().1 - 0.15 / 0.65).abs() < 1e-9);
        assert!(demo.lead_in(at(2.0)).unwrap().eyecatch.is_none());
        assert_eq!(demo.position(at(3.30)), Some(0.0));
        assert!(!demo.toggle_pause(at(3.30), Duration::ZERO));
        assert!(demo.advance(at(3.42), 52.75, false));
        assert_eq!(demo.position(at(3.42)), Some(0.07));
        assert_eq!(
            LeadIn {
                eyecatch: 0.0,
                guide: 2.0
            }
            .duration(),
            2.0
        );
        assert_eq!(
            LeadIn {
                eyecatch: 1.0,
                guide: 0.0
            }
            .duration(),
            1.65
        );
    }
}
