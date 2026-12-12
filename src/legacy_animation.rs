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
    Loop,
    PingPong,
    Beat(f64),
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
            Playback::Settled => None,
            Playback::Loop => Some(self.duration),
            Playback::PingPong => Some(2.0 * self.duration),
            Playback::Beat(rate) => Some(BEAT_MEASURE_SECONDS / rate),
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
    pub size: [Option<f64>; 2],
    pub material_alpha: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Pose {
    pub world: Affine,
    pub active: bool,
    pub style: Style,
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
        let mut nodes = self.nodes.clone();
        let mut styles = vec![Style::default(); nodes.len()];
        let mut euler_z = vec![None; nodes.len()];
        for &index in clips {
            let clip = &self.clips[index];
            let time = clip.time(elapsed, fitted_period);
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
                        if !matches!(clip.playback, Playback::Settled) {
                            style.playing_alpha = Some(value);
                        }
                    }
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
                active: node.active && parent.is_none_or(|pose| pose.active),
                style: styles[index],
            });
        }
        Ok(poses)
    }
}
