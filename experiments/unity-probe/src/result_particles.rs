//! Authored bursts from the PERFECT result animation.
use super::{legacy_clips::read_keys, *};
use respect2mania::{
    gear::Affine,
    scene_render::Blend,
    unity_curves::{self, Keyframe},
};
use std::f64::consts::TAU;

pub struct ResultEmitter {
    pub art: Arc<RgbaImage>,
    pub additive: bool,
    pub delay: f64,
    position: [f64; 2],
    particles: Vec<Particle>,
    size: Vec<Keyframe>,
    colours: Vec<(f64, [f64; 3])>,
    opacities: Vec<(f64, [f64; 1])>,
}

struct Particle {
    origin: [f64; 2],
    velocity: [f64; 2],
    lifetime: f64,
    size: f64,
}

pub struct ParticlePose {
    pub position: [f64; 2],
    pub size: f64,
    pub colour: [u8; 4],
}

impl ResultEmitter {
    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    pub fn poses(&self, elapsed: f64) -> impl Iterator<Item = ParticlePose> + '_ {
        let age = elapsed - self.delay;
        self.particles.iter().filter_map(move |particle| {
            if !(0.0..particle.lifetime).contains(&age) {
                return None;
            }
            let phase = age / particle.lifetime;
            let size = particle.size * unity_curves::sample(&self.size, phase, false)?;
            let [opacity] = gradient_sample(&self.opacities, phase);
            if size <= 0.0 || opacity <= 0.0 {
                return None;
            }
            let [r, g, b] = gradient_sample(&self.colours, phase);
            Some(ParticlePose {
                position: std::array::from_fn(|i| {
                    self.position[i] + particle.origin[i] + particle.velocity[i] * age
                }),
                size,
                colour: [r, g, b, opacity]
                    .map(|channel| (255.0 * channel.clamp(0.0, 1.0)).round_ties_even() as u8),
            })
        })
    }
}

impl AssetStore {
    pub(super) fn read_perfect_emitters(
        &mut self,
        cab: usize,
        nodes: &[GameNode],
        reference: Affine,
    ) -> Result<Vec<ResultEmitter>, String> {
        let clip = self.named_stage_object(cab, 74, "GoodRecordP1Anim")?;
        let clip = self.read(clip)?;
        let play = array(property(&clip, "m_Events")?)?
            .iter()
            .find(|event| {
                field(event, "functionName")
                    .ok()
                    .and_then(UnityValue::as_str)
                    == Some("Play")
            })
            .ok_or("Missing perfect result emitter event")?;
        let event = number(field(play, "time")?)?;
        let mut emitters = Vec::new();
        let mut textures = HashMap::new();
        let mut sequence = 1_942_201_u32;
        // The particle directions vary at runtime inside Unity. Seed the preview so
        // the same chart and the same time consistently show the same local burst.
        let mut random = || {
            sequence ^= sequence << 13;
            sequence ^= sequence >> 17;
            sequence ^= sequence << 5;
            f64::from(sequence) / 4_294_967_296.0
        };
        let [unit, _, _, _, rx, ry] = reference.0;
        for node in nodes.iter().filter(|node| {
            node.path
                .get(..3)
                .is_some_and(|path| path == ["MaingameResultScene", "ResultView", "Perfect"])
        }) {
            let (mut system, mut renderer) = (None, None);
            for &id in &node.components {
                match self.class_id(id)? {
                    198 => system = Some(id),
                    199 => renderer = Some(id),
                    _ => {}
                }
            }
            let Some((system, renderer)) = system.zip(renderer) else {
                continue;
            };
            let system = self.read(system)?;
            let initial = property(&system, "InitialModule")?;
            let shape = property(&system, "ShapeModule")?;
            let bursts = array(field(property(&system, "EmissionModule")?, "m_Bursts")?)?;
            if property(&system, "scalingMode")?.as_i64() != Some(2)
                || field(shape, "type")?.as_i64() != Some(0)
            {
                continue;
            }
            let Some(burst) = bursts.first() else {
                continue;
            };
            let count = number(field(field(burst, "countCurve")?, "scalar")?)? as usize;
            let max = get_int(initial, "maxNumParticles")?;
            if count == 0 || count > 1_000 || count as i64 > max {
                continue;
            }
            let (lifetime, speed, size) = (
                min_max(initial, "startLifetime")?,
                min_max(initial, "startSpeed")?,
                min_max(initial, "startSize")?,
            );
            let [sx, _, _, _, x, y] = self.result_matrix(node)?.0;
            let position = [(x - rx) / unit, (y - ry) / unit];
            let radius = (number(field(field(shape, "radius")?, "value")?)? * sx / unit).abs();
            let delay = event
                + number(field(property(&system, "startDelay")?, "scalar")?)?
                + number(field(burst, "time")?)?;
            let mut particles = Vec::with_capacity(count);
            for _ in 0..count {
                let (sin, cos) = (random() * TAU).sin_cos();
                let projection = (1.0 - (2.0 * random() - 1.0).powi(2)).sqrt();
                let direction = [cos * projection, sin * projection];
                let distance = radius * random().cbrt();
                let movement = lerp(speed, random()) / unit;
                particles.push(Particle {
                    origin: direction.map(|axis| axis * distance),
                    velocity: direction.map(|axis| axis * movement),
                    lifetime: lerp(lifetime, random()),
                    size: lerp(size, random()) / unit,
                });
            }

            let object = self.read(renderer)?;
            let materials = array(property(&object, "m_Materials")?)?;
            let material = required(
                self.resolve_value(
                    renderer.cab,
                    materials
                        .first()
                        .ok_or("Missing result particle material")?,
                )?,
                "result particle material",
            )?;
            let texture = self.material_main_texture(material)?;
            let art = if let Some(image) = textures.get(&texture) {
                Arc::clone(image)
            } else {
                let image = Arc::new(self.decode_texture(texture)?);
                textures.insert(texture, image.clone());
                image
            };
            let size = field(
                field(property(&system, "SizeModule")?, "curve")?,
                "maxCurve",
            )?;
            let gradient = field(
                field(property(&system, "ColorModule")?, "gradient")?,
                "maxGradient",
            )?;
            emitters.push(ResultEmitter {
                art,
                additive: self.material_blend(renderer, &object)? == Blend::Add,
                delay,
                position,
                particles,
                size: read_keys(size, None)?,
                colours: gradient_keys(gradient, ["r", "g", "b"], "ctime", "m_NumColorKeys")?,
                opacities: gradient_keys(gradient, ["a"], "atime", "m_NumAlphaKeys")?,
            });
        }
        Ok(emitters)
    }
}

pub(super) fn min_max(module: &UnityValue, name: &str) -> Result<[f64; 2], String> {
    let value = field(module, name)?;
    Ok([
        number(field(value, "minScalar")?)?,
        number(field(value, "scalar")?)?,
    ])
}

fn lerp([first, last]: [f64; 2], phase: f64) -> f64 {
    first + (last - first) * phase
}

pub(super) fn gradient_keys<const N: usize>(
    gradient: &UnityValue,
    channels: [&str; N],
    clock: &str,
    count: &str,
) -> Result<Vec<(f64, [f64; N])>, String> {
    let count = get_int(gradient, count)?;
    if !(1..=8).contains(&count) {
        return Err("Invalid result particle gradient key count".into());
    }
    let mut keys = Vec::with_capacity(count as usize);
    for index in 0..count {
        let time = number(field(gradient, &format!("{clock}{index}"))?)? / 65_535.0;
        let colour = vector(field(gradient, &format!("key{index}"))?, channels)?;
        keys.push((time, colour));
    }
    if keys.windows(2).any(|pair| pair[0].0 > pair[1].0) {
        return Err("Invalid result particle gradient order".into());
    }
    Ok(keys)
}

pub(super) fn gradient_sample<const N: usize>(keys: &[(f64, [f64; N])], time: f64) -> [f64; N] {
    let index = keys.partition_point(|(key, _)| *key <= time);
    if index == 0 {
        keys[0].1
    } else if index == keys.len() {
        keys[index - 1].1
    } else {
        let (first, from) = keys[index - 1];
        let (last, to) = keys[index];
        let phase = (time - first) / (last - first);
        std::array::from_fn(|i| lerp([from[i], to[i]], phase))
    }
}
