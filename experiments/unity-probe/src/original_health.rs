use super::{
    legacy_clips::{read_keys, ClipRoute},
    *,
};
use respect2mania::{
    legacy_animation::{NodeOverride, Playback, Scene},
    scene_render::Layer,
    unity_curves::{self, Keyframe},
};

const FILL_SECONDS: f64 = 0.03;

#[derive(Clone, Copy)]
pub(super) enum HealthEvent {
    Damage,
    Recover,
    Full,
}

pub(super) struct HealthBinding {
    pub renderer: ObjectId,
    pub thumb: Option<ObjectId>,
    pub full: Option<ObjectId>,
    width: f64,
    minimum: f64,
    maximum: f64,
    origin: [f64; 2],
    curve: Vec<Keyframe>,
}

pub(super) struct HealthGauge {
    pub fill_sprite: Option<usize>,
    width: f64,
    minimum: f64,
    maximum: f64,
    origin: [f64; 2],
    curve: Vec<Keyframe>,
    thumb: Option<usize>,
    full: Option<usize>,
    feedback: [f64; 2],
}

pub(super) struct HealthFrame {
    fill_width: f64,
    pub ages: [Option<f64>; 3],
    pub overrides: Vec<NodeOverride>,
}

impl HealthBinding {
    pub fn bind(
        self,
        nodes: &[GameNode],
        motion: &Scene,
        fill_sprite: Option<usize>,
    ) -> HealthGauge {
        let index = |id| nodes.iter().position(|node| node.id == id);
        let mut feedback = [0.0; 2];
        for clip in &motion.clips {
            if let Playback::Triggered { event, .. } = clip.playback {
                if let Some(duration) = feedback.get_mut(event) {
                    *duration = clip.duration;
                }
            }
        }
        HealthGauge {
            fill_sprite,
            width: self.width,
            minimum: self.minimum,
            maximum: self.maximum,
            origin: self.origin,
            curve: self.curve,
            thumb: self.thumb.and_then(index),
            full: self.full.and_then(index),
            feedback,
        }
    }
}

impl HealthGauge {
    fn fraction(&self, health: f64) -> f64 {
        if health <= 0.0 || health >= 1.0 {
            return health.clamp(0.0, 1.0);
        }
        self.minimum + (self.maximum - self.minimum) * health
    }

    fn interpolate(&self, elapsed: f64, start: f64, target: f64) -> f64 {
        let phase = (elapsed / FILL_SECONDS).clamp(0.0, 1.0);
        let progress = unity_curves::sample(&self.curve, phase, false)
            .unwrap_or(phase)
            .clamp(0.0, 1.0);
        start + (target - start) * progress
    }

    fn full_time(&self, start: f64, target: f64) -> f64 {
        let (mut lower, mut upper) = (0.0, FILL_SECONDS);
        for _ in 0..15 {
            let mid = (lower + upper) / 2.0;
            if self.interpolate(mid, start, target) >= self.maximum {
                upper = mid;
            } else {
                lower = mid;
            }
        }
        upper
    }

    pub fn frame(&self, time: f64, changes: &[(f64, f64)]) -> HealthFrame {
        let (mut start, mut target) = (1.0, 1.0);
        let (mut changed_at, mut full_at) = (0.0, 0.0);
        let mut triggered = [None; 3];
        for &(when, health) in changes.iter().take_while(|change| change.0 <= time) {
            start = self.interpolate(when - changed_at, start, target);
            target = self.fraction(health);
            changed_at = when;
            let event = if target > start {
                HealthEvent::Recover
            } else {
                HealthEvent::Damage
            } as usize;
            if triggered[event].is_none_or(|last| when - last >= self.feedback[event]) {
                triggered[event] = Some(when);
            }
            if start < self.maximum && target >= self.maximum {
                full_at = when + self.full_time(start, target);
            }
        }

        let fraction = self.interpolate(time - changed_at, start, target);
        let mut overrides = Vec::new();
        if let Some(index) = self.full {
            let active = fraction >= self.maximum;
            triggered[HealthEvent::Full as usize] = active.then_some(full_at);
            overrides.push(NodeOverride {
                index,
                active,
                position: None,
            });
        }
        let fill_width = self.width * fraction;
        if let Some(index) = self.thumb {
            overrides.push(NodeOverride {
                index,
                active: (self.minimum..=self.maximum).contains(&fraction),
                position: Some([self.origin[0], self.origin[1] + fill_width]),
            });
        }

        HealthFrame {
            fill_width,
            ages: triggered.map(|when| when.map(|when| (time - when).max(0.0))),
            overrides,
        }
    }
}

impl HealthFrame {
    pub fn apply_fill(&self, layer: &mut Layer) -> bool {
        if self.fill_width <= 0.0 {
            return false;
        }
        // The Unity renderer tiles from the leading edge. Keep the source scale and anchor as health falls.
        let width = layer.image.width();
        let cropped = (self.fill_width.round_ties_even() as u32).clamp(1, width);
        if cropped < width {
            layer.image = Arc::new(
                image::imageops::crop_imm(&*layer.image, 0, 0, cropped, layer.image.height())
                    .to_image(),
            );
        }
        layer.rect.right = layer.rect.left + self.fill_width;
        layer.slice = None;
        true
    }
}

impl AssetStore {
    pub(super) fn original_health_binding(
        &mut self,
        hp: ObjectId,
        data: &UnityObject,
        renderer: ObjectId,
        routes: &mut HashMap<ObjectId, ClipRoute>,
    ) -> Result<Option<HealthBinding>, String> {
        if !boolean(property(data, "m_Enabled")?)? {
            return Ok(None);
        }
        let sprite_renderer = self.read(renderer)?;
        let Some(sprite) =
            self.resolve_value(renderer.cab, property(&sprite_renderer, "m_Sprite")?)?
        else {
            return Ok(None);
        };
        let width = number(field(property(&self.read(sprite)?, "m_Rect")?, "width")?)?;
        let limits = property(data, "m_range")?;
        let minimum = number(field(limits, "minValue")?)?;
        let maximum = number(field(limits, "maxValue")?)?;
        if width <= 0.0 || !(0.0..=1.0).contains(&minimum) || !(minimum..=1.0).contains(&maximum) {
            return Err("Invalid original Gear health dimensions or range".into());
        }
        let transform = self.transform_of(renderer)?;
        let origin = vector(
            property(&self.read(transform)?, "m_LocalPosition")?,
            ["x", "y"],
        )?;
        let thumb = self
            .resolve_value(hp.cab, property(data, "m_thumbTransform")?)?
            .map(|id| self.owner(id))
            .transpose()?;
        let tween = self.resolve_value(hp.cab, property(data, "m_spriteProgressTween")?)?;
        let curve = if let Some(tween) = tween {
            read_keys(property(&self.read(tween)?, "m_curve")?, None)?
        } else {
            Vec::new()
        };
        let mut full = None;
        for (field, event) in [
            ("m_thumbAnimation", HealthEvent::Recover),
            ("m_hitAnimation", HealthEvent::Damage),
            ("m_fullAnimation", HealthEvent::Full),
        ] {
            if let Some(animation) = self.resolve_value(hp.cab, property(data, field)?)? {
                if matches!(event, HealthEvent::Full) {
                    full = Some(self.owner(animation)?);
                }
                routes.insert(animation, ClipRoute::Health(event));
            }
        }
        Ok(Some(HealthBinding {
            renderer,
            thumb,
            full,
            width,
            minimum,
            maximum,
            origin,
            curve,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gauge_keeps_the_fill_anchor_and_feedback_timeline() {
        let gauge = HealthGauge {
            fill_sprite: Some(0),
            width: 300.0,
            minimum: 0.10,
            maximum: 0.9,
            origin: [8.0, -152.0],
            curve: Vec::new(),
            thumb: Some(16),
            full: Some(15),
            feedback: [0.5, 0.5],
        };
        let down = gauge.frame(1.015, &[(1.0, 0.5)]);
        assert!((down.fill_width - 225.0).abs() < 1e-9);
        assert!(!down.overrides[0].active);
        assert!(down.overrides[1].active);
        assert!((down.overrides[1].position.unwrap()[1] - 73.0).abs() < 1e-9);

        let empty = gauge.frame(1.06, &[(1.0, 0.5), (1.03, 0.0)]);
        assert_eq!(empty.fill_width, 0.0);
        assert!(!empty.overrides[1].active);
        assert!((empty.ages[HealthEvent::Damage as usize].unwrap() - 0.06).abs() < 1e-9);

        let recovered = gauge.frame(2.06, &[(1.0, 0.0), (2.0, 1.0)]);
        assert_eq!(recovered.fill_width, 300.0);
        assert!(recovered.overrides[0].active);
        assert!((recovered.ages[HealthEvent::Full as usize].unwrap() - 0.033).abs() < 1e-6);
        assert!((recovered.ages[HealthEvent::Recover as usize].unwrap() - 0.06).abs() < 1e-9);
    }
}
