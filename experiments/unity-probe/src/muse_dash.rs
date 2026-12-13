//! The shared Legacy Animation behind the Muse Dash Gear's character poses.
use super::{legacy_clips::read_keys, preview_random::PreviewRandom, *};
use respect2mania::{legacy_animation::KeyPhase, original_demo::KeyInterval};
use std::{collections::BTreeMap, sync::Mutex};

const FRAME_EPSILON: f64 = 1e-7;

#[derive(PartialEq)]
struct ButtonClip {
    switches: Vec<(u64, bool)>,
    duration: u64,
    looping: bool,
}

impl ButtonClip {
    fn sample(&self, mut start: u64, end: u64, mut state: (bool, u64)) -> (bool, u64) {
        let mut elapsed = end - start;
        if self.looping && elapsed >= self.duration {
            start += elapsed / self.duration * self.duration;
            elapsed %= self.duration;
            state = (self.switches[0].1, start);
        }
        for &(offset, value) in self
            .switches
            .iter()
            .take_while(|(offset, _)| *offset <= elapsed)
        {
            if value != state.0 {
                state = (value, start + offset);
            }
        }
        state
    }
}

struct SharedButton {
    tracks: Vec<u8>,
    rate: f64,
    clips: [ButtonClip; 3],
}

impl SharedButton {
    fn clip(&self, phase: KeyPhase) -> &ButtonClip {
        &self.clips[phase_index(phase)]
    }

    fn playback(&self, intervals: &[KeyInterval]) -> Vec<(u64, KeyPhase)> {
        let mut edges = BTreeMap::<u64, [Option<KeyPhase>; 16]>::new();
        for interval in intervals
            .iter()
            .filter(|input| self.tracks.contains(&input.track))
        {
            let track = usize::from(interval.track);
            let first = (interval.down * self.rate - FRAME_EPSILON).ceil() as u64;
            edges.entry(first).or_default()[track] = Some(KeyPhase::Press);
            if let Some(up) = interval.up {
                let last = ((up * self.rate - FRAME_EPSILON).ceil() as u64).max(first + 1);
                edges.entry(last).or_default()[track].get_or_insert(KeyPhase::Release);
            }
        }
        let mut edges = edges.into_iter().peekable();
        let mut ready = None;
        let (mut start, mut phase) = (0, None);
        let press_duration = self.clip(KeyPhase::Press).duration.max(1);
        let mut pending = 0_u16;
        let mut playback = Vec::new();
        while let Some(frame) = edges
            .peek()
            .map(|(frame, _)| *frame)
            .into_iter()
            .chain(ready)
            .min()
        {
            let changes = edges
                .next_if(|(when, _)| *when == frame)
                .map_or([None; 16], |(_, changes)| changes);
            for &track in &self.tracks {
                let mask = 1 << track;
                if let Some(edge) = changes[usize::from(track)] {
                    if edge == KeyPhase::Press {
                        pending |= mask;
                    } else {
                        pending &= !mask;
                    }
                    // A play request for an already running clip keeps its start time.
                    if phase != Some(edge) || frame >= start + self.clip(edge).duration.max(1) {
                        (start, phase) = (frame, Some(edge));
                    }
                }
                if pending & mask != 0
                    && (phase != Some(KeyPhase::Press) || frame >= start + press_duration)
                {
                    pending &= !mask;
                    if phase != Some(KeyPhase::Hold) {
                        (start, phase) = (frame, Some(KeyPhase::Hold));
                    }
                }
            }
            if let Some(phase) = phase.filter(|_| start == frame) {
                playback.push((frame, phase));
            }
            ready = (pending != 0).then_some((frame + 1).max(start + press_duration));
        }
        playback
    }

    fn pose(&self, time: f64, playback: &[(u64, KeyPhase)]) -> (bool, u64) {
        let frame = (time * self.rate + FRAME_EPSILON).floor() as u64;
        let (mut start, mut phase) = (0, None);
        let mut result = (false, 0);
        for &(switch, next) in playback.iter().take_while(|(switch, _)| *switch <= frame) {
            if let Some(phase) = phase {
                result = self.clip(phase).sample(start, switch - 1, result);
            }
            (start, phase) = (switch, Some(next));
        }
        phase.map_or(result, |phase| {
            self.clip(phase).sample(start, frame, result)
        })
    }
}

fn phase_index(phase: KeyPhase) -> usize {
    match phase {
        KeyPhase::Press => 0,
        KeyPhase::Hold => 1,
        KeyPhase::Release => 2,
    }
}

pub(super) struct MuseBindings {
    pub player: ObjectId,
    pub player_owner: ObjectId,
    pub characters: Vec<[(ObjectId, ObjectId); 5]>,
    button: SharedButton,
}

pub(super) struct MuseDash {
    poses: HashSet<usize>,
    characters: Vec<[usize; 5]>,
    button: SharedButton,
    seed: u32,
    cache: Mutex<Timeline>,
}

#[derive(Default)]
struct Timeline {
    inputs: Vec<KeyInterval>,
    playback: Vec<(u64, KeyPhase)>,
}

pub(super) struct MusePose {
    active: Vec<usize>,
    pub age: f64,
    pub attacking: bool,
}

impl MuseBindings {
    pub fn bind(self, nodes: &[GameNode], visible: &[bool], seed: u32) -> MuseDash {
        let mut characters = Vec::new();
        let mut poses = HashSet::new();
        let indices: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect();
        for actor in self.characters {
            let indices = actor.map(|(owner, _)| indices.get(&owner).copied());
            let [Some(run), Some(a), Some(b), Some(c), Some(d)] = indices else {
                continue;
            };
            if visible[run] {
                let character = [run, a, b, c, d];
                poses.extend(character);
                characters.push(character);
            }
        }
        MuseDash {
            poses,
            characters,
            button: self.button,
            seed,
            cache: Mutex::new(Timeline::default()),
        }
    }
}

impl MuseDash {
    pub fn has_pose(&self, index: usize) -> bool {
        self.poses.contains(&index)
    }

    pub fn pose(&self, time: f64, inputs: &[KeyInterval]) -> MusePose {
        let mut timeline = self.cache.lock().expect("Muse Dash timeline");
        if timeline.inputs != inputs {
            timeline.inputs.clear();
            timeline.inputs.extend_from_slice(inputs);
            timeline.playback = self.button.playback(inputs);
        }
        let (attacking, changed) = self.button.pose(time, &timeline.playback);
        let age = (time - changed as f64 / self.button.rate).max(0.0) + 1e-9;
        let mut random = PreviewRandom::new(self.seed.wrapping_add(changed as u32));
        let active = self
            .characters
            .iter()
            .map(|poses| {
                let index = if attacking {
                    1 + random.choose(4).expect("four attack poses")
                } else {
                    0
                };
                poses[index]
            })
            .collect();
        MusePose {
            active,
            age,
            attacking,
        }
    }

    pub fn hides(&self, index: usize, pose: &MusePose) -> bool {
        self.has_pose(index) && !pose.active.contains(&index)
    }

    pub fn frame_age(&self, pose: &MusePose, measure: Option<f64>) -> Option<f64> {
        (pose.attacking || measure.is_none()).then_some(pose.age)
    }
}

impl AssetStore {
    pub(super) fn read_muse_dash(
        &mut self,
        nodes: &[GameNode],
        mode: i64,
    ) -> Result<MuseBindings, String> {
        let root = nodes.first().ok_or("Missing Muse Dash root")?;
        let mut controller = None;
        for &id in &root.components {
            if self.script_name(id)?.as_deref() == Some("SteamGearButtonsController") {
                controller = Some(id);
                break;
            }
        }
        let controller = required(controller, "Muse Dash key controller")?;
        let keys = self.read(controller)?;
        let mut tracks = Vec::new();
        let mut player = None;
        for row in array(property(&keys, "m_trackButtons")?)? {
            if get_int(row, "m_keyMode")? != mode {
                continue;
            }
            let animation = required(
                self.resolve_value(controller.cab, field(row, "m_btnPressAnim")?)?,
                "Muse Dash shared key animation",
            )?;
            if self.class_id(animation)? != 111 || player.is_some_and(|id| id != animation) {
                return Err("Muse Dash keys do not share the same Animation".into());
            }
            player = Some(animation);
            let track = u8::try_from(get_int(row, "m_trackId")?)
                .ok()
                .filter(|&track| track < 16)
                .ok_or("Invalid Muse Dash track")?;
            tracks.push(track);
        }
        let player = required(player, "Muse Dash shared Animation")?;
        let player_owner = self.owner(player)?;
        let player_path = &nodes
            .iter()
            .find(|node| node.id == player_owner)
            .ok_or("Missing Muse Dash button node")?
            .path;
        let mut characters = Vec::new();
        let mut paths = HashSet::new();
        for node in nodes {
            for &id in &node.components {
                if self.script_name(id)?.as_deref() != Some("SteamGearMDashFxFunction") {
                    continue;
                }
                let path = node
                    .path
                    .strip_prefix(player_path.as_slice())
                    .ok_or("Muse Dash controller is outside the shared button")?;
                paths.insert(path.join("/"));
                let component = self.read(id)?;
                let run = property(&component, "m_spriteAnimDefault")?;
                let attacks = array(property(&component, "m_spriteAnimators")?)?;
                let frames: [(ObjectId, ObjectId); 5] = std::iter::once(run)
                    .chain(attacks)
                    .map(|ptr| {
                        let animator =
                            required(self.resolve_value(id.cab, ptr)?, "Muse Dash pose animator")?;
                        Ok((self.owner(animator)?, animator))
                    })
                    .collect::<Result<Vec<_>, String>>()?
                    .try_into()
                    .map_err(|_| "Expected one run and four Muse Dash attack poses")?;
                characters.push(frames);
            }
        }
        if characters.is_empty() {
            return Err("Missing Muse Dash character controller".into());
        }
        let state = self.read(player)?;
        let mut rate = None;
        let mut clips = [None, None, None];
        for (clip, phase) in self.key_clips(player, &state, None)? {
            let phase = phase.ok_or("Missing Muse Dash clip phase")?;
            let sample_rate = number(property(&clip, "m_SampleRate")?)?;
            if !(1.0..=240.0).contains(&sample_rate) || rate.is_some_and(|rate| rate != sample_rate)
            {
                return Err("Inconsistent Muse Dash key clip rates".into());
            }
            rate = Some(sample_rate);
            let mut switches = None;
            let mut seen = HashSet::new();
            for curve in array(property(&clip, "m_FloatCurves")?)? {
                let path = string(field(curve, "path")?, "Muse Dash clip path")?;
                if !paths.contains(path) || field(curve, "attribute")?.as_str() != Some("m_Enabled")
                {
                    continue;
                }
                seen.insert(path);
                let keys = read_keys(field(curve, "curve")?, None)?;
                let values: Vec<_> = keys
                    .into_iter()
                    .map(|key| {
                        (
                            (key.time * sample_rate).round_ties_even() as u64,
                            key.value != 0.0,
                        )
                    })
                    .collect();
                if switches
                    .as_ref()
                    .is_some_and(|reference| reference != &values)
                {
                    return Err("Muse Dash characters do not use the same enable curve".into());
                }
                switches = Some(values);
            }
            if seen.len() != paths.len() {
                return Err("Missing Muse Dash enable curve".into());
            }
            let switches = switches
                .filter(|keys| keys.first().is_some_and(|key| key.0 == 0))
                .ok_or("Missing Muse Dash initial state")?;
            let duration = switches.last().expect("validated enable curve").0;
            let looping = phase == KeyPhase::Hold;
            if looping && duration == 0 {
                return Err("Empty Muse Dash hold loop".into());
            }
            clips[phase_index(phase)] = Some(ButtonClip {
                switches,
                duration,
                looping,
            });
        }
        let [Some(press), Some(hold), Some(release)] = clips else {
            return Err("Incomplete Muse Dash key animation".into());
        };
        let button = SharedButton {
            tracks,
            rate: rate.expect("validated key animations"),
            clips: [press, hold, release],
        };
        Ok(MuseBindings {
            player,
            player_owner,
            characters,
            button,
        })
    }
}
