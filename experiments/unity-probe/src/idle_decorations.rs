//! Gear decoration extraction with authored automatic and beat-driven motion.
use super::*;
use super::legacy_clips::ClipRoute;
use respect2mania::{decoration::{self,AnimatedLayer,BeatOpacity,Decorations,FrameArt,MotionBindings,Slot,Timing,MaskMode,StaticMask},
    legacy_animation::{KeyPhase, Playback, Scene}, scene_render::{Blend,Bounds,Layer,Slice,Viewport}};
use std::{collections::{BTreeMap,BTreeSet}, sync::atomic::{AtomicBool,Ordering}};

#[derive(Default)]
struct SlotSource {
    layers: Vec<AnimatedLayer>,
    modes: Vec<MaskMode>,
    nodes: Vec<(usize, bool)>,
}

pub(crate) struct DecorationSource {
    slots: BTreeMap<Slot, SlotSource>,
    motion: Scene,
    masks: Vec<StaticMask>,
    mask_nodes: Vec<usize>,
}

#[derive(Clone, Copy)]
struct KeyGate {
    track: u8,
    press: bool,
    channel: Option<usize>,
}

#[derive(Clone, Copy, Default)]
pub struct GearKeys {
    pressed: u16,
    changed: [Option<f64>; 16],
}

impl GearKeys {
    pub fn set(&mut self, pressed: u16, time: f64) {
        for (index, changed) in self.changed.iter_mut().enumerate() {
            if (self.pressed ^ pressed) & (1 << index) != 0 {
                *changed = Some(time);
            }
        }
        self.pressed = pressed;
    }

    pub fn pressed(&self) -> u16 {
        self.pressed
    }
}

#[derive(Default)]
struct KeyChannel {
    track: u8,
    press: f64,
    hold: bool,
    release: f64,
}

struct SpeedDigits {
    divisor: u16,
    digits: [Option<SpeedDigit>; 10],
}

struct SpeedDigit {
    art: FrameArt,
    size: [f64; 2],
}

impl SpeedDigits {
    fn update(&self, layer: &mut Layer, speed: u16, resizable: bool) {
        let Some(digit) = &self.digits[usize::from((speed / self.divisor) % 10)] else {
            return;
        };
        let [width, height] = if resizable { [layer.rect.width(), layer.rect.height()] } else { digit.size };
        let [x, y] = digit.art.pivot;
        layer.image = digit.art.image.clone();
        layer.slice = digit.art.slice;
        layer.rect = Bounds { left: -x * width, bottom: -y * height, right: (1.0-x) * width, top: (1.0-y) * height };
    }
}

impl KeyChannel {
    fn phase(&self, keys: &GearKeys, time: f64) -> Option<(KeyPhase, f64)> {
        let age = (time - keys.changed[self.track as usize]?).max(0.0);
        if keys.pressed & (1 << self.track) != 0 {
            if self.hold && age >= self.press {
                Some((KeyPhase::Hold, age - self.press))
            } else {
                Some((KeyPhase::Press, age))
            }
        } else {
            (age < self.release).then_some((KeyPhase::Release, age))
        }
    }
}

/// Source-space Gear artwork. Its stage uses Unity's 1920 by 1080 world,
/// including the original hit line, non-column 8B buttons, and overlays.
pub struct GearScene {
    art: SlotSource,
    motion: Scene,
    masks: Vec<StaticMask>,
    mask_nodes: Vec<usize>,
    gates: Vec<Option<KeyGate>>,
    channels: Vec<KeyChannel>,
    speed_art: HashMap<usize, SpeedDigits>,
}

impl GearScene {
    pub const VIEW: Bounds = Bounds { left: -960.0, right: 960.0, bottom: -540.0, top: 540.0 };

    pub fn animated(&self) -> bool {
        self.motion.clips.iter().any(|clip| !matches!(clip.playback, Playback::Settled | Playback::Key { .. }))
            || self.art.layers.iter().any(|layer| !layer.frames.is_empty() || layer.opacity.is_some())
    }

    pub fn key_release_seconds(&self) -> f64 {
        self.channels.iter().map(|channel| channel.release).fold(0.0, f64::max)
    }

    pub fn frame(
        &self, width: u32, height: u32, elapsed: f64, measure: Option<f64>, keys: &GearKeys,
        speed_tenths: u16,
    ) -> Result<RgbaImage, String> {
        if !elapsed.is_finite() || measure.is_some_and(|measure| !measure.is_finite()) {
            return Err("Invalid source Gear time".into());
        }
        let elapsed = elapsed.max(0.0);
        let events: Vec<_> = self.channels.iter().map(|channel| channel.phase(keys, elapsed)).collect();
        let hidden = |index| self.gates.get(index).copied().flatten().is_some_and(|gate: KeyGate| {
            let down = keys.pressed & (1 << gate.track) != 0;
            if gate.press {
                let fading = gate.channel.and_then(|channel| events[channel]).is_some_and(|(phase, _)| phase == KeyPhase::Release);
                !down && !fading
            } else {
                down
            }
        });
        let poses = self.motion.sample_authored(elapsed, measure, &events, hidden).map_err(|error| error.to_string())?;
        let masks: Vec<_> = self.masks.iter().zip(&self.mask_nodes).filter_map(|(mask, &index)| {
            let pose = poses[index];
            pose.active.then(|| {
                let mut mask = mask.clone();
                mask.layer.matrix = pose.world;
                mask
            })
        }).collect();
        let layers = self.art.layers.iter().zip(&self.art.nodes).zip(&self.art.modes).enumerate()
            .filter_map(|(sprite, ((layer, &(index, resize)), &mode))| {
                let mut layer = layer.authored_layer(elapsed, measure, poses[index], resize)?;
                if let Some(digits) = self.speed_art.get(&sprite) {
                    digits.update(&mut layer, speed_tenths, resize);
                }
                Some((layer, mode))
            });
        let view = Viewport { bounds: Self::VIEW, width, height };
        decoration::render_authored(view, layers, &masks).map_err(|error| error.to_string())
    }
}

impl DecorationSource {
    pub(crate) fn bake(
        &self, slot: Slot, still: bool, cancelled: Option<&AtomicBool>,
    ) -> Result<Option<decoration::BakedSlot>, String> {
        let Some(source) = self.slots.get(&slot) else { return Ok(None); };
        let bindings = MotionBindings {
            scene: &self.motion, layers: &source.nodes, masks: &self.mask_nodes, cancelled,
        };
        decoration::bake_slot_with_motion(slot, &source.layers, &source.modes, &self.masks, still, &bindings)
            .map_err(|error| format!("{} decoration: {error}", slot.name()))
    }
}

fn optional_bool(obj:&UnityObject,key:&str,fallback:bool)->Result<bool,String>{
    obj.get(key).map(boolean).transpose().map(|v|v.unwrap_or(fallback))
}
fn optional_integer(obj:&UnityObject,key:&str,fallback:i64)->Result<i64,String>{
    obj.get(key).map(|v|v.as_i64().ok_or_else(||format!("Invalid integer {key}"))).transpose().map(|v|v.unwrap_or(fallback))
}
#[derive(Default)]
struct Bindings{
    hidden:HashSet<ObjectId>, omitted:HashSet<ObjectId>,
    forced_active: HashSet<ObjectId>, keys: HashMap<ObjectId, KeyGate>,
    channels: Vec<u8>,
    speed_fields: HashMap<ObjectId, u16>,
    backdrops: HashSet<ObjectId>, initial_opacity: HashMap<ObjectId, u8>,
    beat_rates:HashMap<ObjectId,f64>, beat_alpha:HashMap<ObjectId,BeatOpacity>,
    triggered:HashSet<ObjectId>, clip_routes:HashMap<ObjectId,ClipRoute>, warnings:BTreeSet<String>,
}
impl AssetStore{
    fn owner_or_object(&mut self,id:ObjectId)->Result<ObjectId,String>{
        if self.class_id(id)?==1{Ok(id)}else{self.owner(id)}
    }
    fn material_blend(&mut self,renderer:ObjectId,obj:&UnityObject)->Result<Blend,String>{
        let Some(mats)=obj.get("m_Materials")else{return Ok(Blend::Over)};
        let Some(ptr)=array(mats)?.first()else{return Ok(Blend::Over)};
        let Some(material)=self.resolve_value(renderer.cab,ptr)?else{return Ok(Blend::Over)};
        let data=self.read(material)?;
        let Some(ptr)=data.get("m_Shader")else{return Ok(Blend::Over)};
        let Some(shader)=self.resolve_value(material.cab,ptr)?else{return Ok(Blend::Over)};
        let data=self.read(shader)?;
        let name=data.get("m_ParsedForm").and_then(|v|v.as_object()).and_then(|v|v.get("m_Name")).and_then(UnityValue::as_str)
            .or_else(||data.get("m_Name").and_then(UnityValue::as_str)).unwrap_or("");
        Ok(if name.contains("Additive")||name=="Steam/SteamGearScreen"{Blend::Add}else{Blend::Over})
    }

    fn speed_sheet(&mut self, sprite: ObjectId, object: &UnityObject) -> Result<Option<ObjectId>, String> {
        if let Some(ptr) = object.get("m_SpriteAtlas") {
            if let Some(atlas) = self.resolve_value(sprite.cab, ptr)? {
                return Ok(Some(atlas));
            }
        }
        self.resolve_value(sprite.cab, field(property(object, "m_RD")?, "texture")?)
    }

    fn speed_digits(
        &mut self, renderer: ObjectId, object: &UnityObject, divisor: u16,
        draw_mode: i64, flip_x: bool, flip_y: bool,
    ) -> Result<SpeedDigits, String> {
        let original = required(self.resolve_value(renderer.cab, property(object, "m_Sprite")?)?, "speed sprite")?;
        let original_data = self.read(original)?;
        let Some(sheet) = self.speed_sheet(original, &original_data)? else {
            return Ok(SpeedDigits { divisor, digits: std::array::from_fn(|_| None) });
        };
        let prefix = if divisor == 10 { "effect_speed_" } else { "effect_speed_p_" };
        let mut digits: [Option<SpeedDigit>; 10] = std::array::from_fn(|_| None);
        for sprite in self.objects_of_class(original.cab, 213)? {
            let data = self.read(sprite)?;
            let Some(digit) = data.get("m_Name").and_then(UnityValue::as_str)
                .and_then(|name| name.strip_prefix(prefix))
                .filter(|name| name.len() == 1)
                .and_then(|number| number.parse::<usize>().ok()) else { continue };
            if digits[digit].is_some() || self.speed_sheet(sprite, &data)? != Some(sheet) { continue; }
            let decoded = self.decode_sprite(sprite, flip_x, flip_y)?;
            let size = [f64::from(decoded.image.width()) / decoded.pixels_per_unit, f64::from(decoded.image.height()) / decoded.pixels_per_unit];
            let slice = (draw_mode == 1).then_some(Slice { border: decoded.border, units: decoded.pixels_per_unit });
            let art = FrameArt { image: Arc::new(decoded.image), pivot: decoded.pivot, slice };
            digits[digit] = Some(SpeedDigit { art, size });
            if digits.iter().all(Option::is_some) { break; }
        }
        Ok(SpeedDigits { divisor, digits })
    }

    fn route_clips(&mut self, bindings: &mut Bindings, controller: ObjectId, data: &UnityObject,
        field_name: &str, entry_key: Option<&str>, route: ClipRoute) -> Result<(), String> {
        let Some(rows) = data.get(field_name) else { return Ok(()); };
        for row in array(rows)? {
            let value = match entry_key { Some(key) => field(row, key)?, None => row };
            if let Some(player) = self.resolve_value(controller.cab, value)? {
                bindings.clip_routes.insert(player, route);
            }
        }
        Ok(())
    }
    fn gear_bindings(&mut self, root: &GameNode, mode: Option<i64>) -> Result<Bindings, String> {
        let mut b=Bindings::default();
        for &id in &root.components{
            let Some(name)=self.script_name(id)?else{continue;};
            let data=self.read(id)?;
            match name.as_str(){
                "SteamGearButtonsController"=>{
                    if let Some(rows)=data.get("m_buttonRoots"){
                        for row in array(rows)?{
                            let selected = match mode {
                                Some(mode) => get_int(row, "m_keyMode")? == mode,
                                None => false,
                            };
                            if let Some(owner) = self.resolve_value(id.cab, field(row, "m_root")?)? {
                                let owner = self.owner_or_object(owner)?;
                                if selected {
                                    b.forced_active.insert(owner);
                                } else {
                                    b.hidden.insert(owner);
                                }
                            }
                        }
                    }
                    for row in array(property(&data,"m_trackButtons")?)?{
                        let selected = match mode {
                            Some(mode) => get_int(row, "m_keyMode")? == mode,
                            None => false,
                        };
                        for key in ["m_btnDefault","m_btnPressAnim","m_keyPressBarAnim"]{
                            if let Some(ptr)=row.as_object().and_then(|r|r.get(key)){
                                if let Some(component) = self.resolve_value(id.cab, ptr)? {
                                    let owner = self.owner_or_object(component)?;
                                    if selected {
                                        let track = u8::try_from(get_int(row, "m_trackId")?)
                                            .ok().filter(|&track| track < 16).ok_or("Gear track outside preview range")?;
                                        let press = key != "m_btnDefault";
                                        let channel = if press && self.class_id(component)? == 111 {
                                            let index = b.channels.len();
                                            b.channels.push(track);
                                            b.clip_routes.insert(component, ClipRoute::Key(index));
                                            Some(index)
                                        } else {
                                            None
                                        };
                                        b.keys.insert(owner, KeyGate { track, press, channel });
                                        if press {
                                            b.forced_active.insert(owner);
                                        }
                                    } else if mode.is_none() {
                                        b.hidden.insert(owner);
                                    }
                                }
                            }
                        }
                    }
                },
                "SteamGearControllerV2"=>{
                    if mode.is_some() {
                        for (field, divisor) in [("m_speedIcon", 10), ("m_speedIconD", 1)] {
                            if let Some(ptr) = data.get(field) {
                                if let Some(renderer) = self.resolve_value(id.cab, ptr)? {
                                    b.speed_fields.insert(renderer, divisor);
                                }
                            }
                        }
                    }
                    for key in ["m_backgroundSprite","m_backgroundCover","m_faderIcon","m_chaosIcon","m_mixupIcon"]{
                        if let Some(ptr) = data.get(key) {
                            if let Some(renderer) = self.resolve_value(id.cab, ptr)? {
                                if mode.is_some() && matches!(key, "m_backgroundSprite" | "m_backgroundCover") {
                                    b.backdrops.insert(renderer);
                                } else {
                                    b.omitted.insert(renderer);
                                }
                            }
                        }
                    }
                    if let Some(hp)=data.get("m_hp").filter(|_| mode.is_none()){
                        if let Some(hp)=self.resolve_value(id.cab,hp)?{
                            let hp_data=self.read(hp)?;
                            if let Some(ptr)=hp_data.get("m_spriteProgressBar"){
                                if let Some(progress)=self.resolve_value(hp.cab,ptr)?{
                                    let data=self.read(progress)?;
                                    if let Some(ptr)=data.get("m_spriteBar"){
                                        if let Some(renderer)=self.resolve_value(progress.cab,ptr)?{b.omitted.insert(renderer);}
                                    }
                                }
                            }
                        }
                    }
                },
                "SteamGearBeatSensingContoller"=>{
                    if let Some(rows)=data.get("m_spriteAnims"){
                        for row in array(rows)?{
                            let rate=number(field(row,"BeatPerMeasure")?)?;
                            if rate>0.0{if let Some(anim)=self.resolve_value(id.cab,field(row,"SpriteAnim")?)?{b.beat_rates.insert(anim,rate);}}
                        }
                    }
                    if let Some(rows)=data.get("m_animatedAlpha"){
                        for row in array(rows)?{
                            let rate=number(field(row,"BeatPerMeasure")?)?;let mode=get_int(row,"PlayMode")?;
                            if rate<=0.0||!(0..=3).contains(&mode){continue;}
                            if let Some(alpha)=self.resolve_value(id.cab,field(row,"SpriteRendererAnimatedAlpha")?)?{
                                let obj=self.read(alpha)?;
                                if optional_bool(&obj,"m_Enabled",true)?{
                                    let go=required(self.resolve_value(alpha.cab,property(&obj,"m_GameObject")?)?,"beat alpha owner")?;
                                    b.beat_alpha.insert(go,BeatOpacity{cycles_per_measure:rate,mode:mode as u8});
                                    if let Some(alpha) = obj.get("m_alpha") {
                                        b.initial_opacity.insert(go, (number(alpha)?.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(rows)=data.get("m_animations"){
                        for row in array(rows)?{
                            let rate = number(field(row, "BeatPerMeasure")?)?;
                            if rate > 0.0 {
                                if let Some(anim) = self.resolve_value(id.cab, field(row, "Anim")?)? {
                                    b.clip_routes.entry(anim).or_insert(ClipRoute::Beat(rate));
                                }
                            }
                        }
                    }
                },
                "SteamGearFeverSensingController"=>{
                    if let Some(rows)=data.get("m_spriteAnimators"){for row in array(rows)?{if let Some(anim)=self.resolve_value(id.cab,row)?{b.triggered.insert(anim);}}}
                    let opening = if root.path[0] == "GearVex2" { ClipRoute::FeverRest } else { ClipRoute::Event };
                    self.route_clips(&mut b, id, &data, "m_anim", None, opening)?;
                    self.route_clips(&mut b, id, &data, "m_stopAnim", None, ClipRoute::Event)?;
                    self.route_clips(&mut b, id, &data, "m_levelAnimSets", Some("m_anim"), ClipRoute::Event)?;
                },
                "SteamGearJudgSensingController"=>{
                    if let Some(rows)=data.get("m_typeSpriteAnims"){for row in array(rows)?{if let Some(anim)=self.resolve_value(id.cab,field(row,"SpriteAnim")?)?{b.triggered.insert(anim);}}}
                    self.route_clips(&mut b, id, &data, "m_animations", None, ClipRoute::Event)?;
                    self.route_clips(&mut b, id, &data, "m_typeAnims", Some("Anim"), ClipRoute::Event)?;
                    self.route_clips(&mut b, id, &data, "m_typeAnimSets", Some("Anim"), ClipRoute::Event)?;
                },
                "SteamGearFirsttKissExFunction"|"SteamGirlsFrontierFxFunction"|"SteamGearSongDetectSpriteRenderer"=>{
                    b.warnings.insert(format!("Original variant controller {name} is not yet reproduced; authored idle variant only"));
                },
                _=>{}
            }
        }
        b.hidden.retain(|id| !b.forced_active.contains(id));
        Ok(b)
    }
    fn read_static_mask(&mut self,id:ObjectId)->Result<Option<StaticMask>,String>{
        let obj=self.read(id)?;
        if !optional_bool(&obj,"m_Enabled",true)?{return Ok(None);}
        let Some(sprite_id)=self.resolve_value(id.cab,property(&obj,"m_Sprite")?)?else{return Ok(None)};
        let sprite=self.decode_sprite(sprite_id,false,false)?;
        let cutoff=number(property(&obj,"m_MaskAlphaCutoff")?)?;
        let pixels=decoration::threshold_mask(&sprite.image,cutoff).map_err(|e|e.to_string())?;
        let w=f64::from(pixels.width())/sprite.pixels_per_unit;
        let h=f64::from(pixels.height())/sprite.pixels_per_unit;
        let transform=self.transform_of(id)?;let matrix=self.world_matrix(transform)?;
        let sorting_range=if optional_bool(&obj,"m_IsCustomRangeActive",false)?{
            let back=i32::try_from(optional_integer(&obj,"m_BackSortingOrder",0)?).map_err(|_|"Invalid mask back order")?;
            let front=i32::try_from(optional_integer(&obj,"m_FrontSortingOrder",0)?).map_err(|_|"Invalid mask front order")?;
            Some((back,front))
        }else{None};
        let rect=Bounds{left:-sprite.pivot[0]*w,bottom:-sprite.pivot[1]*h,right:(1.0-sprite.pivot[0])*w,top:(1.0-sprite.pivot[1])*h};
        Ok(Some(StaticMask{layer:Layer{image:Arc::new(pixels),matrix,rect,order:0,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None},sorting_range}))
    }
    pub fn extract_idle_decorations(&mut self,root:ObjectId)->Result<(Decorations,Vec<String>),String>{
        let (source, warnings) = self.decoration_source(root)?;
        let mut baked = Decorations::new();
        for &slot in source.slots.keys() {
            if let Some(sequence) = source.bake(slot, false, None)? { baked.insert(slot, sequence); }
        }
        Ok((baked, warnings))
    }

    pub(crate) fn decoration_source(&mut self, root: ObjectId) -> Result<(DecorationSource, Vec<String>), String> {
        let (slots, scene, warnings) = self.gear_artwork(root, None, None)?;
        let GearScene { motion, masks, mask_nodes, .. } = scene;
        Ok((DecorationSource { slots, motion, masks, mask_nodes }, warnings))
    }

    pub fn extract_gear_scene(
        &mut self, root: ObjectId, mode: usize, cancelled: Option<&AtomicBool>,
    ) -> Result<(GearScene, Vec<String>), String> {
        if !matches!(mode, 4 | 5 | 6 | 8) {
            return Err("Original Gear supports 4B, 5B, 6B and 8B".into());
        }
        let (_, scene, warnings) = self.gear_artwork(root, Some(mode as i64), cancelled)?;
        Ok((scene, warnings))
    }

    fn gear_artwork(
        &mut self, root: ObjectId, mode: Option<i64>, cancelled: Option<&AtomicBool>,
    ) -> Result<(BTreeMap<Slot, SlotSource>, GearScene, Vec<String>), String> {
        let nodes=self.walk_gameobjects(root)?;
        let mut b=self.gear_bindings(nodes.first().ok_or("Empty Gear prefab")?, mode)?;
        if mode.is_some() {
            for node in &nodes {
                if node.path.len() == 3 && node.path[1] == "FgPanel" && node.path[2] == "AnalogGuide" {
                    b.hidden.insert(node.id);
                }
            }
        }
        let motion = self.decoration_motion(&nodes, &mut b.hidden, &b.clip_routes, &b.forced_active, mode.is_some())?;
        let mut channels: Vec<_> = b.channels.iter().map(|&track| KeyChannel { track, ..KeyChannel::default() }).collect();
        for clip in &motion.clips {
            if let Playback::Key { channel, phase, .. } = clip.playback {
                match phase {
                    KeyPhase::Press => channels[channel].press = clip.duration,
                    KeyPhase::Hold => channels[channel].hold = true,
                    KeyPhase::Release => channels[channel].release = clip.duration,
                }
            }
        }
        let visible = motion.potentially_visible();
        let authored = motion.sample(&[], 0.0, 1.0).map_err(|error| error.to_string())?;
        let mut slots = BTreeMap::<Slot, SlotSource>::new();
        let mut art = SlotSource::default();
        let mut speed_art = HashMap::new();
        let mut masks = Vec::new();
        let mut mask_nodes = Vec::new();
        let gates = nodes.iter().map(|node| b.keys.get(&node.id).copied()).collect();
        let mut sprite_cache=HashMap::<(ObjectId,bool,bool),FrameArt>::new();
        for (index, node) in nodes.into_iter().enumerate() {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err("Original Gear preview cancelled".into());
            }
            if !visible[index] { continue; }
            for &id in &node.components{
                if self.class_id(id)?==331{
                    if let Some(mask)=self.read_static_mask(id)?{
                        masks.push(mask);
                        mask_nodes.push(index);
                    }
                }
            }
            if mode.is_none() && (node.path.len()<3 || !matches!(node.path[1].as_str(),"GearPanel"|"FgPanel")){continue;}
            let mut animators=HashMap::new();
            for &animator in &node.components{
                if self.script_name(animator)?.as_deref()!=Some("SpriteAnimator"){continue;}
                if b.triggered.contains(&animator){continue;}
                let object=self.read(animator)?;
                let beat=b.beat_rates.get(&animator).copied();
                let automatic=optional_bool(&object,"m_playAutomatically",false)?;
                let fps=object.get("m_fps").map(number).transpose()?.unwrap_or(0.0);
                if beat.is_none()&&(!automatic||fps<=0.0){continue;}
                let Some(target)=self.resolve_value(animator.cab,property(&object,"m_targetSprite")?)?else{continue};
                let Some(frames)=object.get("m_sprites")else{continue};
                let frames=array(frames)?;
                if frames.is_empty(){continue;}
                if frames.len()>MAX_FRAMES{return Err("Decoration SpriteAnimator frame budget exceeded".into());}
                let pointers=frames.iter().map(|ptr|self.resolve_value(animator.cab,ptr)).collect::<Result<Vec<_>,_>>()?;
                let looping = optional_bool(&object, "m_looping", false)?;
                let timing = if let Some(rate) = beat {
                    Timing::Beat { cycles_per_measure: rate, idle_fps: if automatic { fps } else { 0.0 }, looping }
                } else {
                    Timing::Automatic { fps, looping }
                };
                animators.insert(target,(pointers,timing));
            }
            let mut alpha=b.beat_alpha.get(&node.id).copied();
            for &renderer in &node.components{
                if b.omitted.contains(&renderer)||self.class_id(renderer)?!=212{continue;}
                let object=self.read(renderer)?;
                if !optional_bool(&object,"m_Enabled",true)?||optional_integer(&object,"m_SortingLayerID",0)?!=0{continue;}
                let Some((sprite,size,mut colour))=self.renderer_sprite(renderer)?else{continue};
                if size.iter().any(|v|!v.is_finite()||*v<=0.0){continue;}
                let matrix = authored[index].world;
                let rect=Bounds{left:-sprite.pivot[0]*size[0],bottom:-sprite.pivot[1]*size[1],right:(1.0-sprite.pivot[0])*size[0],top:(1.0-sprite.pivot[1])*size[1]};
                let source = if mode.is_some() {
                    if b.backdrops.contains(&renderer) {
                        colour[3] = 255;
                    } else if alpha.is_some() {
                        if let Some(&initial) = b.initial_opacity.get(&node.id) {
                            colour[3] = initial;
                        }
                    }
                    &mut art
                } else {
                    let Some(slot) = decoration::classify(&node.path, rect.transformed(matrix)) else { continue };
                    slots.entry(slot).or_default()
                };
                let mask_mode=match optional_integer(&object,"m_MaskInteraction",0)?{
                    0=>MaskMode::None,1=>MaskMode::Inside,2=>MaskMode::Outside,
                    _=>return Err(format!("Unknown SpriteMask interaction at {}",node.path.join("/"))),
                };
                let draw_mode=optional_integer(&object,"m_DrawMode",0)?;
                let slice=(draw_mode==1).then_some(Slice{border:sprite.border,units:sprite.pixels_per_unit});
                let order=i32::try_from(optional_integer(&object,"m_SortingOrder",0)?).map_err(|_|"Invalid decoration sorting order")?;
                let blend=self.material_blend(renderer,&object)?;
                let flip_x=boolean(property(&object,"m_FlipX")?)?;let flip_y=boolean(property(&object,"m_FlipY")?)?;
                if let Some(&divisor) = b.speed_fields.get(&renderer) {
                    speed_art.insert(source.layers.len(), self.speed_digits(renderer, &object, divisor, draw_mode, flip_x, flip_y)?);
                }
                let base_frame=FrameArt{image:Arc::new(sprite.image),pivot:sprite.pivot,slice};
                let mut frames=vec![];let mut timing=Timing::Static;
                if let Some((pointers,kind))=animators.remove(&renderer){
                    timing=kind;
                    for id in pointers{
                        let Some(id)=id else{frames.push(base_frame.clone());continue};
                        let key=(id,flip_x,flip_y);
                        let frame=if let Some(frame)=sprite_cache.get(&key){frame.clone()}else{
                            let decoded=self.decode_sprite(id,flip_x,flip_y)?;
                            let frame=FrameArt{image:Arc::new(decoded.image),pivot:decoded.pivot,slice:(draw_mode==1).then_some(Slice{border:decoded.border,units:decoded.pixels_per_unit})};
                            sprite_cache.insert(key,frame.clone());frame
                        };
                        frames.push(frame);
                    }
                }
                let layer=Layer{image:base_frame.image,matrix,rect,order,colour,blend,slice,clip_bottom:None};
                source.layers.push(AnimatedLayer{base:layer,frames,timing,opacity:alpha.take()});
                source.modes.push(mask_mode);
                source.nodes.push((index, draw_mode != 0));
            }
        }
        Ok((slots, GearScene { art, motion, masks, mask_nodes, gates, channels, speed_art }, b.warnings.into_iter().collect()))
    }
}
