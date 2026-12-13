use super::*;
use respect2mania::{
    legacy_animation::{Clip, KeyPhase, Node, Playback, Property, Scene, Track, WrapMode},
    unity_curves::Keyframe,
};

#[derive(Clone, Copy)]
pub(super) enum ClipRoute {
    Beat(f64),
    FeverRest,
    Event,
    ResultAccent,
    KeyGuide(ObjectId),
    SideWarning(usize),
    Health(super::original_health::HealthEvent),
    Fever { event: usize, settle: bool },
    Key(usize),
}

fn collection<'a>(object: &'a UnityObject, name: &str) -> Result<&'a [UnityValue], String> {
    object
        .get(name)
        .map(array)
        .transpose()
        .map(|rows| rows.unwrap_or_default())
}

fn flag(object: &UnityObject, name: &str, fallback: bool) -> Result<bool, String> {
    object
        .get(name)
        .map(boolean)
        .transpose()
        .map(|val| val.unwrap_or(fallback))
}

fn value_component(key: &UnityValue, name: &str, axis: Option<&str>) -> Option<f64> {
    let value = field(key, name).ok()?;
    let value = match axis {
        Some(axis) => field(value, axis).ok()?,
        None => value,
    };
    value.as_f64()
}

pub(super) fn read_keys(curve: &UnityValue, axis: Option<&str>) -> Result<Vec<Keyframe>, String> {
    let rows = array(field(curve, "m_Curve")?)?;
    if rows.len() > 65_536 {
        return Err("AnimationClip key count exceeds budget".into());
    }
    let mut keys = Vec::with_capacity(rows.len());
    for row in rows {
        let time = number(field(row, "time")?)?;
        let value = value_component(row, "value", axis)
            .filter(|n| n.is_finite())
            .ok_or("Invalid animation key value")?;
        let weight_mode = field(row, "weightedMode")
            .ok()
            .and_then(UnityValue::as_i64)
            .unwrap_or(0);
        let key = Keyframe {
            time,
            value,
            in_slope: value_component(row, "inSlope", axis).unwrap_or(0.0),
            out_slope: value_component(row, "outSlope", axis).unwrap_or(0.0),
            in_weight: value_component(row, "inWeight", axis).unwrap_or(1.0 / 3.0),
            out_weight: value_component(row, "outWeight", axis).unwrap_or(1.0 / 3.0),
            weighted_mode: u8::try_from(weight_mode)
                .map_err(|_| "Invalid animation key weighting")?,
        };
        if !key.in_weight.is_finite() || !key.out_weight.is_finite() {
            return Err("Invalid animation key weights".into());
        }
        if keys
            .last()
            .is_some_and(|prior: &Keyframe| prior.time > key.time)
        {
            return Err("AnimationClip keys are out of order".into());
        }
        keys.push(key);
    }
    Ok(keys)
}

fn float_property(name: &str, has_colour_driver: bool) -> Option<Property> {
    let normalized;
    let name = if has_colour_driver {
        if let Some(channel) = name.strip_prefix("m_color.") {
            normalized = format!("m_Color.{channel}");
            normalized.as_str()
        } else {
            name
        }
    } else {
        name
    };
    Some(match name {
        "m_IsActive" => Property::Active,
        "m_alpha" => Property::Alpha,
        "material._Alpha" => Property::MaterialAlpha,
        "m_Size.x" => Property::Size(0),
        "m_Size.y" => Property::Size(1),
        "m_Color.r" => Property::Colour(0),
        "m_Color.g" => Property::Colour(1),
        "m_Color.b" => Property::Colour(2),
        "m_Color.a" => Property::Colour(3),
        _ => return None,
    })
}

impl AssetStore {
    pub(super) fn key_clips(
        &mut self,
        player: ObjectId,
        state: &UnityObject,
        fallback: Option<ObjectId>,
    ) -> Result<Vec<(UnityObject, Option<KeyPhase>)>, String> {
        let mut result = Vec::new();
        for reference in collection(state, "m_Animations")? {
            let Some(id) = self.resolve_value(player.cab, reference)? else {
                continue;
            };
            let clip = self.read(id)?;
            let name = clip
                .get("m_Name")
                .and_then(UnityValue::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let phase = if name.ends_with("intro") || name.ends_with("in") {
                KeyPhase::Press
            } else if name.ends_with("outro") || name.ends_with("out") {
                KeyPhase::Release
            } else if name.ends_with("loop") {
                KeyPhase::Hold
            } else {
                continue;
            };
            if !result.iter().any(|(_, prior)| *prior == Some(phase)) {
                result.push((clip, Some(phase)));
            }
        }
        if let Some(id) = fallback {
            if !result
                .iter()
                .any(|(_, phase)| *phase == Some(KeyPhase::Press))
            {
                result.push((self.read(id)?, Some(KeyPhase::Press)));
            }
        }
        Ok(result)
    }

    pub(super) fn decoration_motion(
        &mut self,
        nodes: &[GameNode],
        hidden: &mut HashSet<ObjectId>,
        routes: &HashMap<ObjectId, ClipRoute>,
        variants: &HashMap<ObjectId, Vec<(ObjectId, usize)>>,
        forced_active: &HashSet<ObjectId>,
        score_text_nodes: &HashMap<ObjectId, bool>,
        authored_time: bool,
    ) -> Result<Scene, String> {
        let indices: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect();
        let mut paths = HashMap::new();
        let mut authored = Vec::with_capacity(nodes.len());
        let mut players = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            let parent = node.parent.map(|id| indices[&id]);
            if hidden.contains(&node.id) || node.parent.is_some_and(|id| hidden.contains(&id)) {
                hidden.insert(node.id);
                authored.push(Node {
                    parent,
                    position: [0.0; 2],
                    scale: [1.0; 2],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    active: false,
                });
                continue;
            }
            paths.entry(node.path.clone()).or_insert(index);
            let mut transform = None;
            for &id in &node.components {
                match self.class_id(id)? {
                    id_type @ (4 | 224) => transform = Some((id, id_type)),
                    111 => players.push((index, id)),
                    _ => {}
                }
            }
            let (transform, transform_class) =
                transform.ok_or("Decoration object has no Transform")?;
            let tr = self.read(transform)?;
            let object = self.read(node.id)?;
            let position = if transform_class == 224 && score_text_nodes.contains_key(&node.id) {
                "m_AnchoredPosition"
            } else {
                "m_LocalPosition"
            };
            authored.push(Node {
                parent,
                position: vector(property(&tr, position)?, ["x", "y"])?,
                scale: vector(property(&tr, "m_LocalScale")?, ["x", "y"])?,
                rotation: vector(property(&tr, "m_LocalRotation")?, ["x", "y", "z", "w"])?,
                active: forced_active.contains(&node.id) || flag(&object, "m_IsActive", true)?,
            });
        }

        let mut clips = Vec::new();
        let mut colour_drivers = HashMap::new();
        for (owner, player) in players {
            let route = routes.get(&player).copied();
            let variant_clips = variants.get(&player);
            if matches!(route, Some(ClipRoute::Event)) && variant_clips.is_none() {
                continue;
            }
            let state = self.read(player)?;
            let automatic = flag(&state, "m_PlayAutomatically", false)?;
            if !flag(&state, "m_Enabled", true)? || (route.is_none() && !automatic) {
                continue;
            }
            let mut reference = self.resolve_value(player.cab, property(&state, "m_Animation")?)?;
            if route.is_some() && !matches!(route, Some(ClipRoute::Key(_))) && reference.is_none() {
                if let Some(first) = collection(&state, "m_Animations")?.first() {
                    reference = self.resolve_value(player.cab, first)?;
                }
            }
            let sources = if let Some(variants) = variant_clips {
                let mut clips = Vec::new();
                for &(clip, event) in variants {
                    clips.push((
                        self.read(clip)?,
                        None,
                        Some(ClipRoute::Fever {
                            event,
                            settle: false,
                        }),
                    ));
                }
                clips
            } else if let Some(ClipRoute::KeyGuide(clip)) = route {
                vec![(self.read(clip)?, None, route)]
            } else if matches!(route, Some(ClipRoute::Key(_))) {
                self.key_clips(player, &state, reference)?
                    .into_iter()
                    .map(|(clip, phase)| (clip, phase, route))
                    .collect()
            } else if matches!(route, Some(ClipRoute::Health(_))) {
                let mut clips = Vec::new();
                for pointer in collection(&state, "m_Animations")? {
                    if let Some(clip) = self.resolve_value(player.cab, pointer)? {
                        clips.push((self.read(clip)?, None, route));
                    }
                }
                clips
            } else if let Some(clip) = reference {
                vec![(self.read(clip)?, None, route)]
            } else {
                continue;
            };
            for (clip, phase, route) in sources {
                let wrap = clip
                    .get("m_WrapMode")
                    .and_then(UnityValue::as_i64)
                    .unwrap_or(0);
                let wrap_mode = match wrap {
                    2 => WrapMode::Loop,
                    4 => WrapMode::PingPong,
                    _ => WrapMode::Once,
                };
                let playback = match (route, wrap) {
                    (Some(ClipRoute::Beat(rate)), _) => Playback::Beat {
                        rate,
                        idle: automatic.then_some(wrap_mode),
                    },
                    (Some(ClipRoute::Key(channel)), _) => {
                        let phase = phase.expect("selected a key animation");
                        Playback::Key {
                            channel,
                            phase,
                            wrap: if phase == KeyPhase::Hold {
                                WrapMode::Loop
                            } else {
                                wrap_mode
                            },
                        }
                    }
                    (Some(ClipRoute::Health(event)), _) => {
                        let name = clip
                            .get("m_Name")
                            .and_then(UnityValue::as_str)
                            .unwrap_or("");
                        if name.to_ascii_lowercase().ends_with("init") {
                            Playback::Settled
                        } else {
                            Playback::Triggered {
                                event: event as usize,
                                wrap: wrap_mode,
                                settle: false,
                            }
                        }
                    }
                    (Some(ClipRoute::SideWarning(event)), _) => Playback::Triggered {
                        event,
                        wrap: wrap_mode,
                        settle: false,
                    },
                    (Some(ClipRoute::Fever { event, settle }), _) => Playback::Triggered {
                        event,
                        wrap: wrap_mode,
                        settle: settle && wrap != 2,
                    },
                    (Some(ClipRoute::ResultAccent | ClipRoute::KeyGuide(_)), _) => Playback::Once,
                    (None, 2) => Playback::Loop,
                    (None, 4) => Playback::PingPong,
                    (None, _) if authored_time => Playback::Once,
                    (None | Some(ClipRoute::FeverRest), _) => Playback::Settled,
                    (Some(ClipRoute::Event), _) => continue,
                };
                if matches!(route, Some(ClipRoute::FeverRest)) && wrap == 2 {
                    continue;
                }
                let mut tracks = Vec::new();
                let mut duration = 0.0_f64;
                let all_fields = [
                    "m_PositionCurves",
                    "m_ScaleCurves",
                    "m_RotationCurves",
                    "m_EulerCurves",
                    "m_FloatCurves",
                ];
                for source in all_fields {
                    for track in collection(&clip, source)? {
                        let mut path = nodes[owner].path.clone();
                        let relative = string(field(track, "path")?, "AnimationClip path")?;
                        path.extend(
                            relative
                                .split('/')
                                .filter(|part| !part.is_empty())
                                .map(str::to_owned),
                        );
                        let Some(&node) = paths.get(&path) else {
                            continue;
                        };
                        let curve = field(track, "curve").or_else(|_| field(track, "m_Curve"))?;
                        let mut push = |property, axis| -> Result<(), String> {
                            let keys = read_keys(curve, axis)?;
                            if let Some(key) = keys.last() {
                                duration = duration.max(key.time);
                                tracks.push(Track {
                                    node,
                                    property,
                                    keys,
                                });
                            }
                            Ok(())
                        };
                        match source {
                            "m_PositionCurves" | "m_ScaleCurves" => {
                                for (i, axis) in ["x", "y"].into_iter().enumerate() {
                                    let property = if source == "m_PositionCurves" {
                                        Property::Position(i)
                                    } else {
                                        Property::Scale(i)
                                    };
                                    push(property, Some(axis))?;
                                }
                            }
                            "m_RotationCurves" => {
                                for (i, axis) in ["x", "y", "z", "w"].into_iter().enumerate() {
                                    push(Property::Rotation(i), Some(axis))?;
                                }
                            }
                            "m_EulerCurves" => push(Property::EulerZ, Some("z"))?,
                            _ => {
                                let property =
                                    string(field(track, "attribute")?, "AnimationClip attribute")?;
                                let mut has_driver = false;
                                if property.starts_with("m_color.") {
                                    has_driver = if let Some(&flag) = colour_drivers.get(&node) {
                                        flag
                                    } else {
                                        let mut enabled = false;
                                        for &component in &nodes[node].components {
                                            if self.script_name(component)?.as_deref()
                                                == Some("cvq")
                                            {
                                                enabled |= flag(
                                                    &self.read(component)?,
                                                    "m_Enabled",
                                                    false,
                                                )?;
                                            }
                                        }
                                        colour_drivers.insert(node, enabled);
                                        enabled
                                    };
                                }
                                let property = if property == "alpha"
                                    && score_text_nodes.get(&nodes[node].id) == Some(&true)
                                {
                                    Some(Property::TextAlpha)
                                } else if matches!(route, Some(ClipRoute::ResultAccent)) {
                                    match property {
                                        "material._TintColor.r" => Some(Property::Colour(0)),
                                        "material._TintColor.g" => Some(Property::Colour(1)),
                                        "material._TintColor.b" => Some(Property::Colour(2)),
                                        "material._TintColor.a" => Some(Property::Colour(3)),
                                        _ => float_property(property, has_driver),
                                    }
                                } else {
                                    float_property(property, has_driver)
                                };
                                if let Some(property) = property {
                                    push(property, None)?;
                                }
                            }
                        }
                    }
                }
                if !tracks.is_empty() {
                    clips.push(Clip {
                        tracks,
                        playback,
                        duration,
                    });
                }
            }
        }
        Ok(Scene {
            nodes: authored,
            clips,
        })
    }
}
