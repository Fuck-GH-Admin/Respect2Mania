//! The 2D state driven by Unity legacy Animation components.
use crate::{
    gear::Affine,
    unity_curves::{self, Keyframe},
};
use std::io;

const BEAT_MEASURE_SECONDS: f64 = 2.0;

#[derive(Clone, Copy, Debug)]
pub enum Property {
    Position(usize),
    Scale(usize),
    Rotation(usize),
    EulerZ,
    Active,
    Colour(usize),
    Alpha,
    TextAlpha,
    Size(usize),
    MaterialAlpha,
}

#[derive(Debug)]
pub struct Track {
    pub node: usize,
    pub property: Property,
    pub keys: Vec<Keyframe>,
}

#[derive(Clone, Copy, Debug)]
pub enum Playback {
    Settled,
    Once,
    Loop,
    PingPong,
    Beat {
        rate: f64,
        idle: Option<WrapMode>,
    },
    Key {
        channel: usize,
        phase: KeyPhase,
        wrap: WrapMode,
    },
    Triggered {
        event: usize,
        wrap: WrapMode,
        settle: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum WrapMode {
    Once,
    Loop,
    PingPong,
}

impl WrapMode {
    fn time(self, elapsed: f64, duration: f64) -> (f64, bool) {
        match self {
            Self::Once => (elapsed.min(duration), elapsed <= duration),
            Self::Loop if duration > 0.0 => (elapsed.rem_euclid(duration), true),
            Self::PingPong if duration > 0.0 => {
                let t = elapsed.rem_euclid(2.0 * duration);
                (duration - (t - duration).abs(), true)
            }
            Self::Loop | Self::PingPong => (0.0, false),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPhase {
    Press,
    Hold,
    Release,
}

#[derive(Debug)]
pub struct Clip {
    pub tracks: Vec<Track>,
    pub playback: Playback,
    pub duration: f64,
}

impl Clip {
    pub fn period(&self) -> Option<f64> {
        if self.duration <= 0.0 {
            return None;
        }
        match self.playback {
            Playback::Settled
            | Playback::Once
            | Playback::Key { .. }
            | Playback::Triggered { .. } => None,
            Playback::Loop => Some(self.duration),
            Playback::PingPong => Some(2.0 * self.duration),
            Playback::Beat { rate, .. } => Some(BEAT_MEASURE_SECONDS / rate),
        }
    }

    fn time(&self, elapsed: f64, fitted_period: f64) -> f64 {
        let Some(period) = self.period() else {
            return self.duration;
        };
        let repetitions = (fitted_period / period).round_ties_even().max(1.0);
        let phase = (elapsed / fitted_period * repetitions).rem_euclid(1.0);
        let fraction = match self.playback {
            Playback::PingPong => 1.0 - (2.0 * phase - 1.0).abs(),
            _ => phase,
        };
        self.duration * fraction
    }

    fn authored_time(&self, elapsed: f64, measure: Option<f64>) -> Option<(f64, bool)> {
        let duration = self.duration;
        Some(match self.playback {
            Playback::Settled => (duration, false),
            Playback::Once => WrapMode::Once.time(elapsed, duration),
            Playback::Loop => WrapMode::Loop.time(elapsed, duration),
            Playback::PingPong => WrapMode::PingPong.time(elapsed, duration),
            Playback::Beat { rate, idle } => match measure {
                Some(measure) => ((measure * rate).rem_euclid(1.0) * duration, true),
                None => idle?.time(elapsed, duration),
            },
            Playback::Triggered { settle: true, .. } => (duration, false),
            Playback::Key { .. } | Playback::Triggered { .. } => return None,
        })
    }

    fn key_time(&self, key_events: &[Option<(KeyPhase, f64)>]) -> Option<(f64, bool)> {
        let Playback::Key {
            channel,
            phase,
            wrap,
        } = self.playback
        else {
            return None;
        };
        let (active, elapsed) = key_events.get(channel).copied().flatten()?;
        if active != phase {
            return None;
        }
        Some(wrap.time(elapsed, self.duration))
    }

    fn trigger_time(&self, event_ages: &[Option<f64>]) -> Option<(f64, bool)> {
        let Playback::Triggered { event, wrap, .. } = self.playback else {
            return None;
        };
        let elapsed = *event_ages.get(event)?.as_ref()?;
        Some(wrap.time(elapsed, self.duration))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub parent: Option<usize>,
    pub position: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: [f64; 4],
    pub active: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Style {
    pub colour: [Option<f64>; 4],
    pub alpha: Option<f64>,
    pub playing_alpha: Option<f64>,
    pub text_alpha: Option<f64>,
    pub size: [Option<f64>; 2],
    pub material_alpha: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Pose {
    pub world: Affine,
    pub active: bool,
    pub style: Style,
}

#[derive(Clone, Copy)]
pub struct NodeOverride {
    pub index: usize,
    pub active: bool,
    pub position: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Default)]
pub struct AuthoredEvents<'a> {
    pub keys: &'a [Option<(KeyPhase, f64)>],
    pub ages: &'a [Option<f64>],
    pub overrides: &'a [NodeOverride],
}

pub struct Scene {
    pub nodes: Vec<Node>,
    pub clips: Vec<Clip>,
}

impl Scene {
    /// Clip influence includes all ancestors of both sprites and their masks.
    pub fn clips_for(&self, bindings: impl IntoIterator<Item = usize>) -> Vec<usize> {
        let mut affects = vec![false; self.nodes.len()];
        for index in bindings {
            affects[index] = true;
        }
        for (index, node) in self.nodes.iter().enumerate().rev() {
            if let Some(parent) = node.parent {
                affects[parent] |= affects[index];
            }
        }
        self.clips
            .iter()
            .enumerate()
            .filter_map(|(index, clip)| {
                clip.tracks
                    .iter()
                    .any(|track| affects[track.node])
                    .then_some(index)
            })
            .collect()
    }

    pub fn potentially_visible(&self) -> Vec<bool> {
        let mut visible: Vec<_> = self.nodes.iter().map(|node| node.active).collect();
        for clip in &self.clips {
            for track in &clip.tracks {
                if matches!(track.property, Property::Active)
                    && track.keys.iter().any(|key| key.value >= 0.5)
                {
                    visible[track.node] = true;
                }
            }
        }
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                visible[index] &= visible[parent];
            }
        }
        visible
    }

    pub fn sample(
        &self,
        clips: &[usize],
        elapsed: f64,
        fitted_period: f64,
    ) -> io::Result<Vec<Pose>> {
        let clips = clips.iter().map(|&index| {
            let clip = &self.clips[index];
            (
                clip,
                clip.time(elapsed, fitted_period),
                !matches!(clip.playback, Playback::Settled),
            )
        });
        self.sample_poses(clips, std::iter::empty(), &[], |_| false)
    }

    /// Sample original clip durations and the chart measure independently.
    pub fn sample_authored(
        &self,
        elapsed: f64,
        measure: Option<f64>,
        events: AuthoredEvents<'_>,
        hidden: impl Fn(usize) -> bool,
    ) -> io::Result<Vec<Pose>> {
        let clips = self.clips.iter().filter_map(|clip| {
            let (time, playing) = clip.authored_time(elapsed, measure)?;
            Some((clip, time, playing))
        });
        let triggered = self.clips.iter().filter_map(|clip| {
            let (time, playing) = clip
                .key_time(events.keys)
                .or_else(|| clip.trigger_time(events.ages))?;
            Some((clip, time, playing))
        });
        self.sample_poses(clips, triggered, events.overrides, hidden)
    }

    fn sample_poses<'a>(
        &self,
        automatic: impl Iterator<Item = (&'a Clip, f64, bool)>,
        triggered: impl Iterator<Item = (&'a Clip, f64, bool)>,
        overrides: &[NodeOverride],
        hidden: impl Fn(usize) -> bool,
    ) -> io::Result<Vec<Pose>> {
        let mut nodes = self.nodes.clone();
        let mut styles = vec![Style::default(); nodes.len()];
        let mut euler_z = vec![None; nodes.len()];
        // The live controller updates the authored pose before its feedback clips play.
        let steps = automatic.map(Some).chain([None]).chain(triggered.map(Some));
        for step in steps {
            let Some((clip, time, playing)) = step else {
                for update in overrides {
                    let node = &mut nodes[update.index];
                    node.active = update.active;
                    if let Some(position) = update.position {
                        node.position = position;
                    }
                }
                continue;
            };
            for track in &clip.tracks {
                let step = matches!(track.property, Property::Active);
                let Some(value) = unity_curves::sample(&track.keys, time, step) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Invalid AnimationClip curve",
                    ));
                };
                let node = &mut nodes[track.node];
                let style = &mut styles[track.node];
                match track.property {
                    Property::Position(axis) => node.position[axis] = value,
                    Property::Scale(axis) => node.scale[axis] = value,
                    Property::Rotation(axis) => node.rotation[axis] = value,
                    Property::EulerZ => euler_z[track.node] = Some(value),
                    Property::Active => node.active = value >= 0.5,
                    Property::Colour(channel) => style.colour[channel] = Some(value),
                    Property::Alpha => {
                        style.alpha = Some(value);
                        if playing {
                            style.playing_alpha = Some(value);
                        }
                    }
                    Property::TextAlpha => style.text_alpha = Some(value),
                    Property::Size(axis) => style.size[axis] = Some(value),
                    Property::MaterialAlpha => style.material_alpha = Some(value),
                }
            }
        }
        let mut poses: Vec<Pose> = Vec::with_capacity(nodes.len());
        for (index, node) in nodes.iter().enumerate() {
            let parent = node.parent.map(|parent| poses[parent]);
            let rotation = if let Some(z) = euler_z[index] {
                let (sine, cosine) = (z.to_radians() * 0.5).sin_cos();
                [0.0, 0.0, sine, cosine]
            } else {
                node.rotation
            };
            let local = Affine::from_pose(node.position, node.scale, rotation)?;
            poses.push(Pose {
                world: parent.map_or(local, |pose| pose.world.compose(local)),
                active: node.active && !hidden(index) && parent.is_none_or(|pose| pose.active),
                style: styles[index],
            });
        }
        Ok(poses)
    }
}
