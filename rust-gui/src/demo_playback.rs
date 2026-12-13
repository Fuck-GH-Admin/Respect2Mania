use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const FAILURE_REPLAY_DELAY: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub enum Phase {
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
    pub fn start(&mut self, now: Instant) {
        self.phase = Some(Phase::Playing {
            position: 0.0,
            since: now,
        });
        self.pauses = Arc::default();
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    pub fn position(&self, now: Instant) -> Option<f64> {
        Some(match self.phase? {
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
        demo.start(origin);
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
        demo.start(at(25.0));
        assert!(demo.pauses.is_empty());
        assert_eq!(demo.position(at(25.0)), Some(0.0));
    }
}
