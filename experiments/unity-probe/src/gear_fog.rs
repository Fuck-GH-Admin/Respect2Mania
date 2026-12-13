//! Stage fog attached to the Gear controller's FADER particle emitter.
use super::{
    legacy_clips::read_keys,
    result_particles::{gradient_keys, gradient_sample, min_max},
    *,
};
use respect2mania::{
    scene_render::{Blend, Bounds, Layer},
    unity_curves::{self, Keyframe},
};
use std::sync::Mutex;

pub(super) struct FogEmitter {
    pub parent: ObjectId,
    pub icon: Option<(ObjectId, ObjectId)>,
    image: Arc<RgbaImage>,
    position: [f64; 2],
    dimensions: [f64; 3],
    extent: [f64; 2],
    start_speed: f64,
    start_size: f64,
    speed: ParticleCurve,
    spin: ParticleCurve,
    width: ParticleCurve,
    height: ParticleCurve,
    colours: Vec<(f64, [f64; 3])>,
    opacities: Vec<(f64, [f64; 1])>,
    blend: Blend,
    order: i32,
    size_limit: f64,
    simulation: Mutex<Births>,
}

impl FogEmitter {
    pub fn layers(&self, time: f64, origin: Affine) -> Vec<Layer> {
        if !time.is_finite() || time < 0.0 {
            return Vec::new();
        }
        let mut simulation = self.simulation.lock().expect("fog timeline");
        simulation.advance(time);
        let [sx, sy, up] = self.dimensions;
        simulation
            .active
            .iter()
            .rev()
            .filter_map(|particle| {
                let age = time - particle.born;
                if !(0.0..particle.lifetime).contains(&age) {
                    return None;
                }
                let phase = age / particle.lifetime;
                let w = self.start_size * sx * self.width.value(phase, particle.width, false);
                let h = self.start_size * sy * self.height.value(phase, particle.height, false);
                let [alpha] = gradient_sample(&self.opacities, phase);
                if w <= 0.0 || h <= 0.0 || alpha <= 0.0 {
                    return None;
                }
                let size = (self.size_limit / w.max(h)).min(1.0);
                let x = self.position[0] + particle.x * self.extent[0] * sx;
                let distance = particle.z * self.extent[1]
                    + self.start_speed * age
                    + particle.lifetime * self.speed.value(phase, particle.velocity, true);
                let y = self.position[1] + distance * up;
                let (sin, cos) =
                    (particle.lifetime * self.spin.value(phase, particle.spin, true)).sin_cos();
                let [r, g, b] = gradient_sample(&self.colours, phase);
                let [w, h] = [w * size / 2.0, h * size / 2.0];
                Some(Layer {
                    image: self.image.clone(),
                    matrix: origin.compose(Affine([cos, -sin, sin, cos, x, y])),
                    rect: Bounds {
                        left: -w,
                        right: w,
                        bottom: -h,
                        top: h,
                    },
                    colour: [r, g, b, alpha].map(|value| (255.0 * value).round_ties_even() as u8),
                    order: self.order,
                    blend: self.blend,
                    slice: None,
                    clip_bottom: None,
                })
            })
            .collect()
    }
}

struct ParticleCurve {
    minimum: Vec<Keyframe>,
    maximum: Vec<Keyframe>,
    scale: f64,
}

impl ParticleCurve {
    fn read(curve: &UnityValue) -> Result<Self, String> {
        let minimum = read_keys(field(curve, "minCurve")?, None)?;
        let maximum = read_keys(field(curve, "maxCurve")?, None)?;
        if [&minimum, &maximum].into_iter().any(|keys| {
            keys.is_empty()
                || keys.len() > 64
                || keys.iter().any(|key| {
                    key.weighted_mode != 0
                        || !key.in_slope.is_finite()
                        || !key.out_slope.is_finite()
                })
        }) {
            return Err("Unsupported Gear fog particle curve".into());
        }
        Ok(Self {
            minimum,
            maximum,
            scale: number(field(curve, "scalar")?)?,
        })
    }

    fn value(&self, time: f64, blend: f64, integrated: bool) -> f64 {
        let sample = |keys: &[Keyframe]| {
            if integrated {
                integral(keys, time)
            } else {
                unity_curves::sample(keys, time, false).unwrap_or(0.0)
            }
        };
        let low = sample(&self.minimum);
        (low + (sample(&self.maximum) - low) * blend) * self.scale
    }
}

fn integral(keys: &[Keyframe], time: f64) -> f64 {
    let first = keys[0];
    let mut sum = first.value * time.min(first.time);
    for pair in keys.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        if time <= a.time {
            return sum;
        }
        let width = b.time - a.time;
        if width <= 0.0 {
            continue;
        }
        let u = ((time - a.time) / width).min(1.0);
        let (u2, u3, u4) = (u * u, u.powi(3), u.powi(4));
        sum += width
            * (a.value * (u - u3 + u4 / 2.0)
                + b.value * (u3 - u4 / 2.0)
                + width * a.out_slope * (u2 / 2.0 - 2.0 * u3 / 3.0 + u4 / 4.0)
                + width * b.in_slope * (u4 / 4.0 - u3 / 3.0));
    }
    let last = keys[keys.len() - 1];
    sum + last.value * (time - last.time).max(0.0)
}

struct Particle {
    born: f64,
    lifetime: f64,
    x: f64,
    z: f64,
    velocity: f64,
    spin: f64,
    width: f64,
    height: f64,
}

struct Births {
    seed: u32,
    rate: f64,
    limit: usize,
    lifetime: [f64; 2],
    index: u64,
    random: FogRandom,
    active: Vec<Particle>,
}

impl Births {
    fn advance(&mut self, time: f64) {
        let until = (time * self.rate + 1e-9) as u64;
        if until < self.index {
            self.random = FogRandom::new(self.seed);
            self.index = 0;
            self.active.clear();
        }
        // A suspended window can resume after a long gap. Only live particles matter then.
        if until - self.index > (120.0 * self.rate) as u64 {
            self.index = until - (self.lifetime[1] * self.rate).ceil() as u64;
            self.random = FogRandom::new(self.seed ^ self.index as u32);
            self.active.clear();
        }
        for tick in self.index.saturating_add(1)..=until {
            let born = tick as f64 / self.rate;
            self.active
                .retain(|particle| born - particle.born < particle.lifetime);
            if self.active.len() == self.limit {
                continue;
            }
            let [min, max] = self.lifetime;
            let mut sample = || self.random.sample();
            self.active.push(Particle {
                born,
                lifetime: min + (max - min) * sample(),
                x: sample() - 0.5,
                z: sample() - 0.5,
                velocity: sample(),
                spin: sample(),
                width: sample(),
                height: sample(),
            });
        }
        self.index = until;
    }
}

// MT19937 with the integer seeding and 53-bit float sampling used by the Python preview.
struct FogRandom {
    state: [u32; 624],
    index: usize,
}

impl FogRandom {
    fn new(seed: u32) -> Self {
        let mut state = [0_u32; 624];
        state[0] = 19_650_218;
        for i in 1..624 {
            let previous = state[i - 1];
            state[i] = 1_812_433_253_u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(i as u32);
        }
        let mut i = 1;
        for (count, multiplier) in [(624, 1_664_525_u32), (623, 1_566_083_941)] {
            for _ in 0..count {
                let previous = state[i - 1];
                let mixed = state[i] ^ multiplier.wrapping_mul(previous ^ (previous >> 30));
                state[i] = if count == 624 {
                    mixed.wrapping_add(seed)
                } else {
                    mixed.wrapping_sub(i as u32)
                };
                i += 1;
                if i == 624 {
                    state[0] = state[623];
                    i = 1;
                }
            }
        }
        state[0] = 0x8000_0000;
        Self { state, index: 624 }
    }

    fn word(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let bits =
                    (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let odd = if bits & 1 != 0 { 0x9908_b0df } else { 0 };
                self.state[i] = self.state[(i + 397) % 624] ^ (bits >> 1) ^ odd;
            }
            self.index = 0;
        }
        let mut bits = self.state[self.index];
        self.index += 1;
        bits ^= bits >> 11;
        bits ^= (bits << 7) & 0x9d2c_5680;
        bits ^= (bits << 15) & 0xefc6_0000;
        bits ^ (bits >> 18)
    }

    fn sample(&mut self) -> f64 {
        let high = u64::from(self.word() >> 5);
        let low = u64::from(self.word() >> 6);
        ((high << 26) | low) as f64 / (1_u64 << 53) as f64
    }
}

impl AssetStore {
    pub(super) fn read_fog(
        &mut self,
        controller: ObjectId,
        data: &UnityObject,
    ) -> Result<Option<FogEmitter>, String> {
        let Some(pointer) = data.get("m_fogParticle") else {
            return Ok(None);
        };
        let Some(emitter) = self.resolve_value(controller.cab, pointer)? else {
            return Ok(None);
        };
        let (mut transform, mut system, mut renderer) = (None, None, None);
        for component in self.components_of(emitter)? {
            match self.class_id(component)? {
                4 => transform = Some(component),
                198 => system = Some(component),
                199 => renderer = Some(component),
                _ => {}
            }
        }
        let (transform, system, renderer) = (
            required(transform, "Fog transform")?,
            required(system, "Fog particle system")?,
            required(renderer, "Fog renderer")?,
        );
        let raw = self.read(transform)?;
        let father = required(
            self.resolve_value(transform.cab, property(&raw, "m_Father")?)?,
            "Fog parent",
        )?;
        let parent = self.owner(father)?;
        let position = vector(property(&raw, "m_LocalPosition")?, ["x", "y"])?;
        let [sx, sy, sz] = vector(property(&raw, "m_LocalScale")?, ["x", "y", "z"])?;
        let [rx, rw] = vector(property(&raw, "m_LocalRotation")?, ["x", "w"])?;
        let system = self.read(system)?;
        let shape = property(&system, "ShapeModule")?;
        let object = self.read(renderer)?;
        if get_int(shape, "type")? != 5
            || property(&object, "m_RenderMode")?.as_i64() != Some(0)
            || property(&system, "scalingMode")?.as_i64() != Some(0)
        {
            return Ok(None);
        }
        let initial = property(&system, "InitialModule")?;
        let lifetime = min_max(initial, "startLifetime")?;
        let rate = number(field(
            field(property(&system, "EmissionModule")?, "rateOverTime")?,
            "scalar",
        )?)?;
        let limit = get_int(initial, "maxNumParticles")?;
        let seed = property(&system, "randomSeed")?
            .as_i64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("Invalid Gear fog seed")?;
        if !(1..=512).contains(&limit)
            || !(0.1..=240.0).contains(&rate)
            || !(0.0 < lifetime[0] && lifetime[0] <= lifetime[1] && lifetime[1] <= 20.0)
        {
            return Err("Invalid Gear fog emission rate, lifetime or particle count".into());
        }
        let material = array(property(&object, "m_Materials")?)?
            .first()
            .ok_or("Missing Gear fog material")?;
        let material = required(
            self.resolve_value(renderer.cab, material)?,
            "Gear fog material",
        )?;
        let texture = self.material_main_texture(material)?;
        let size = property(&system, "SizeModule")?;
        let velocity = property(&system, "VelocityModule")?;
        let rotation = property(&system, "RotationModule")?;
        let gradient = field(
            field(property(&system, "ColorModule")?, "gradient")?,
            "maxGradient",
        )?;
        let icon = self.read_fog_icon(controller, data)?;
        Ok(Some(FogEmitter {
            parent,
            icon,
            image: Arc::new(self.decode_texture(texture)?),
            position,
            dimensions: [sx, sy, sz * -2.0 * rx * rw],
            extent: vector(field(shape, "m_Scale")?, ["x", "z"])?,
            start_speed: min_max(initial, "startSpeed")?[1],
            start_size: min_max(initial, "startSize")?[1],
            speed: ParticleCurve::read(field(velocity, "z")?)?,
            spin: ParticleCurve::read(field(rotation, "curve")?)?,
            width: ParticleCurve::read(field(size, "curve")?)?,
            height: ParticleCurve::read(field(size, "y")?)?,
            colours: gradient_keys(gradient, ["r", "g", "b"], "ctime", "m_NumColorKeys")?,
            opacities: gradient_keys(gradient, ["a"], "atime", "m_NumAlphaKeys")?,
            blend: self.material_blend(renderer, &object)?,
            order: property(&object, "m_SortingOrder")?
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or("Invalid Gear fog sorting order")?,
            size_limit: number(property(&object, "m_MaxParticleSize")?)? * 1080.0,
            simulation: Mutex::new(Births {
                seed,
                rate,
                limit: limit as usize,
                lifetime,
                index: 0,
                random: FogRandom::new(seed),
                active: Vec::with_capacity(limit as usize),
            }),
        }))
    }

    fn read_fog_icon(
        &mut self,
        controller: ObjectId,
        data: &UnityObject,
    ) -> Result<Option<(ObjectId, ObjectId)>, String> {
        let Some(pointer) = data.get("m_faderIcon") else {
            return Ok(None);
        };
        let Some(renderer) = self.resolve_value(controller.cab, pointer)? else {
            return Ok(None);
        };
        let raw = self.read(renderer)?;
        let Some(sprite) = self.resolve_value(renderer.cab, property(&raw, "m_Sprite")?)? else {
            return Ok(None);
        };
        Ok(self
            .named_stage_object(sprite.cab, 213, "effect_fader_fog")
            .ok()
            .map(|id| (renderer, id)))
    }
}
