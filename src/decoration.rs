//! Idle stage decoration timing and packed artwork. No runtime scene/3D library.
use crate::{gear::{HIT_Y,LEGACY_SCALE},legacy_animation::{Pose, Scene, Style},scene_render::{self,Bounds,Draw,Layer,Mask,Slice,Viewport}};
use image::{RgbaImage,ImageEncoder,codecs::png::PngEncoder,imageops::{self,FilterType}};
use std::{collections::{BTreeMap,HashMap},io,sync::{Arc, atomic::{AtomicBool, Ordering}}};
const LEGACY_FPS:f64=60.0;
const MEASURE_SECONDS:f64=2.0;
const MAX_SAMPLES:usize=180;
const MAX_PNG_BYTES:usize=256*1024*1024;
const MAX_SAMPLE_COUNT:usize=3600;
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,s)}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord,Hash)]
pub enum Slot{Left,Right,Bottom}
impl Slot{
    pub fn name(self)->&'static str{match self{Self::Left=>"left",Self::Right=>"right",Self::Bottom=>"bottom"}}
    pub fn viewport(self)->Bounds{
        match self{
            Self::Left=>Bounds{left:-960.,bottom:-540.,right:-240.,top:540.},
            Self::Right=>Bounds{left:240.,bottom:-540.,right:960.,top:540.},
            Self::Bottom=>Bounds{left:-260.,bottom:-545.,right:260.,top:-345.},
        }
    }
}
pub fn classify(path:&[String],bounds:Bounds)->Option<Slot>{
    if path.len()<3||!matches!(path[1].as_str(),"GearPanel"|"FgPanel")||!bounds.valid(){return None;}
    let names=path[2..].iter().map(|s|s.to_ascii_lowercase()).collect::<Vec<_>>();
    let starts=|s:&str,values:&[&str]|values.iter().any(|v|s.starts_with(v));
    let named=names.iter().any(|s|starts(s,&["gearleft","gearright","leftdeco","rightdeco"]));
    let excluded=names.iter().any(|name|{
        let button=name.strip_prefix("btn").is_some_and(|s|s.starts_with("analog")||s.as_bytes().first().is_some_and(u8::is_ascii_digit));
        let control=button||starts(name,&["hp","analogguide","effector","gameover"])||["score","speed","controller","keymode","progress"].iter().any(|word|name.contains(word));
        control&&!(name=="hp"&&named)
    });
    if excluded{return None;}
    let center_x=(bounds.left+bounds.right)/2.0;let center_y=(bounds.bottom+bounds.top)/2.0;
    let side=if center_x<0.0{Slot::Left}else{Slot::Right};
    if bounds.right<=-240.0||bounds.left>=240.0||named&&(bounds.left< -240.0&&center_x< -120.0||bounds.right>240.0&&center_x>120.0){return Some(side);}
    if path[1]=="FgPanel"{return None;}
    if center_x.abs()>=240.0&&bounds.top> -250.0{return Some(side);}
    if names.iter().any(|n|starts(n,&["bottom","buttom"])){return Some(Slot::Bottom);}
    if center_x.abs()>=240.0{return Some(side);}
    if bounds.bottom< -345.0&&center_y<= -300.0&&bounds.top< -190.0{return Some(Slot::Bottom);}
    None
}
#[derive(Clone,Debug)]
pub struct FrameArt{
    pub image:Arc<RgbaImage>,pub pivot:[f64;2],pub slice:Option<Slice>,
}
#[derive(Clone,Copy,Debug)]
pub enum Timing{Static,Automatic{fps:f64,looping:bool},Beat{cycles_per_measure:f64,idle_fps:f64,looping:bool},Triggered{fps:f64,looping:bool,beat:Option<f64>}}
#[derive(Clone,Copy,Debug)]
pub struct BeatOpacity{pub cycles_per_measure:f64,pub mode:u8}
#[derive(Clone,Debug)]
pub struct AnimatedLayer{
    pub base:Layer,
    pub frames:Vec<FrameArt>,
    pub timing:Timing,
    pub opacity:Option<BeatOpacity>,
}
impl AnimatedLayer{
    fn period(&self)->Option<f64>{
        if self.frames.len()<2{return None;}
        match self.timing{
            Timing::Automatic{fps,looping:true} if fps>0.0=>Some(self.frames.len()as f64*LEGACY_FPS/fps),
            Timing::Beat{cycles_per_measure,..} if cycles_per_measure>0.0=>Some(MEASURE_SECONDS*LEGACY_FPS/cycles_per_measure),
            _=>None,
        }
    }
    fn opacity_period(&self)->Option<f64>{self.opacity.filter(|o|o.cycles_per_measure>0.0).map(|o|MEASURE_SECONDS*LEGACY_FPS/o.cycles_per_measure)}
    fn validate(&self)->io::Result<()>{
        if self.frames.len()>1000||self.frames.iter().any(|f|f.image.width()==0||f.image.height()==0||f.pivot.iter().any(|v|!v.is_finite())){
            return Err(invalid("Invalid decoration animation frames"));
        }
        match self.timing{
            Timing::Automatic{fps,..} if !fps.is_finite()||fps<=0.0=>return Err(invalid("Invalid decoration FPS")),
            Timing::Beat{cycles_per_measure,..} if !cycles_per_measure.is_finite()||cycles_per_measure<=0.0=>return Err(invalid("Invalid decoration beat rate")),
            _=>{}
        }
        if self.opacity.is_some_and(|o|!o.cycles_per_measure.is_finite()||o.cycles_per_measure<=0.0||o.mode>3){return Err(invalid("Invalid beat opacity"));}
        Ok(())
    }
    fn sampled(&self,index:usize,count:usize,period:f64)->(usize,u8){
        let frame=if self.frames.is_empty(){usize::MAX}
        else if let Some(p)=self.period(){
            let cycles=(period/p).round_ties_even().max(1.0);
            let phase=(index as f64*cycles/count as f64).fract();
            ((phase*self.frames.len()as f64)as usize).min(self.frames.len()-1)
        }else{
            match self.timing{Timing::Automatic{looping:false,..}=>self.frames.len()-1,_=>0}
        };
        let opacity=if let (Some(opacity),Some(p))=(self.opacity,self.opacity_period()){
            let cycles=(period/p).round_ties_even().max(1.0);
            let phase=(index as f64*cycles/count as f64).fract();
            beat_alpha(opacity, phase)
        }else{self.base.colour[3]};
        (frame,opacity)
    }
    fn sample(&self,state:(usize,u8))->Layer{
        let (frame,alpha)=state;let mut layer=self.base.clone();layer.colour[3]=alpha;
        if let Some(frame)=self.frames.get(frame){
            let w=layer.rect.width();let h=layer.rect.height();
            layer.image=frame.image.clone();layer.slice=frame.slice;
            layer.rect=Bounds{left:-frame.pivot[0]*w,bottom:-frame.pivot[1]*h,right:(1.0-frame.pivot[0])*w,top:(1.0-frame.pivot[1])*h};
        }
        layer
    }

    pub fn authored_layer(&self, elapsed: f64, measure: Option<f64>, pose: Pose, resize: bool, trigger_age: Option<f64>) -> Option<Layer> {
        let frames = self.frames.len();
        let timed = |seconds, fps, looping| {
            let index = (seconds * fps) as usize;
            if looping { index % frames } else { index.min(frames - 1) }
        };
        let beat_frame = |measure: f64, rate: f64| ((measure * rate).rem_euclid(1.0) * frames as f64) as usize;
        let frame = if frames == 0 {
            usize::MAX
        } else {
            match self.timing {
                Timing::Static => usize::MAX,
                Timing::Automatic { fps, looping } => timed(elapsed, fps, looping),
                Timing::Beat { cycles_per_measure, idle_fps, looping } => match measure {
                    Some(measure) => beat_frame(measure, cycles_per_measure),
                    None if idle_fps > 0.0 => timed(elapsed, idle_fps, looping),
                    None => usize::MAX,
                },
                Timing::Triggered { fps, looping, beat } => match trigger_age {
                    Some(age) => timed(age, fps, looping),
                    None => measure.zip(beat).map_or(usize::MAX, |(measure, rate)| beat_frame(measure, rate)),
                },
            }
        };
        let opacity = match (measure, self.opacity) {
            (Some(measure), Some(opacity)) => beat_alpha(opacity, (measure * opacity.cycles_per_measure).rem_euclid(1.0)),
            _ => self.base.colour[3],
        };
        project_pose(self.sample((frame, opacity)), pose, resize, self.opacity.is_some())
    }
}

fn beat_alpha(opacity: BeatOpacity, phase: f64) -> u8 {
    let value = match opacity.mode {
        0 => phase,
        1 => 1.0 - phase,
        2 => 1.0 - (2.0 * phase - 1.0).abs(),
        _ => (2.0 * phase - 1.0).abs(),
    };
    (value * 255.0).round_ties_even() as u8
}
/// Choose the longest-aligned common period with minimum speed adjustment, bounded by
/// the 60-second reference budget unless one source already exceeds that duration.
pub fn loop_period(periods:&[f64])->io::Result<f64>{
    if periods.is_empty(){return Ok(1.0);}
    if periods.iter().any(|p|!p.is_finite()||*p<=0.0||*p>216_000.0){return Err(invalid("Decoration loop period outside budget"));}
    let longest=periods.iter().copied().fold(1.0,f64::max);
    let limit=longest.max(3600.0);
    let mut best=longest;let mut error=f64::INFINITY;
    for repeats in 1..=((limit/longest).floor()as usize).max(1){
        let duration=longest*repeats as f64;
        let e=periods.iter().map(|p|(p*(duration/p).round_ties_even().max(1.0)/duration-1.0).abs()).fold(0.0,f64::max);
        if e+1e-12<error{best=duration;error=e;}
        if error<1e-12{break;}
    }
    Ok(best)
}
pub fn sample_count(period:f64)->io::Result<usize>{
    if !period.is_finite()||period<=0.0{return Err(invalid("Invalid stage period"));}
    let seconds=period/LEGACY_FPS;
    let limit=MAX_SAMPLES.max((seconds*6.0).ceil()as usize);
    let count=limit.min((seconds*20.0).ceil()as usize).max(1);
    if count>MAX_SAMPLE_COUNT{return Err(invalid("Stage frame count outside supported budget"));}
    Ok(count)
}
pub fn alpha_bounds(img:&RgbaImage)->Option<[u32;4]>{
    let(mut left,mut top,mut right,mut bottom)=(img.width(),img.height(),0,0);
    for(x,y,p)in img.enumerate_pixels(){if p[3]!=0{left=left.min(x);top=top.min(y);right=right.max(x+1);bottom=bottom.max(y+1);}}
    (right>left&&bottom>top).then_some([left,top,right,bottom])
}
#[derive(Clone,Debug)]
pub struct PackedFrame{
    pub png:Arc<Vec<u8>>,
    pub dimensions:[u32;2],
    pub alpha:Option<[u32;4]>,
}
impl PackedFrame{
    pub fn encode(img:&RgbaImage)->io::Result<Self>{
        let mut data=Vec::new();
        PngEncoder::new(&mut data).write_image(img.as_raw(),img.width(),img.height(),image::ExtendedColorType::Rgba8).map_err(io::Error::other)?;
        Ok(Self{png:Arc::new(data),dimensions:[img.width(),img.height()],alpha:alpha_bounds(img)})
    }
    pub fn decode(&self)->io::Result<RgbaImage>{
        let image=image::load_from_memory_with_format(&self.png,image::ImageFormat::Png).map_err(io::Error::other)?.to_rgba8();
        if image.dimensions()!=(self.dimensions[0],self.dimensions[1]){return Err(invalid("Packed stage frame size mismatch"));}
        Ok(image)
    }
}
#[derive(Clone,Debug)]
pub struct BakedSlot{
    pub slot:Slot,
    pub bounds:Bounds,
    pub frames:Vec<Arc<PackedFrame>>,
    pub fps:f64,
    pub overlap:u32,
    pub pixel_ratio:u32,
    side_crop: Option<SideCrop>,
    bottom_padding: u32,
}

#[derive(Clone, Copy, Debug)]
struct SideCrop {
    left: u32,
    width: u32,
    scaled_width: u32,
}

impl BakedSlot {
    pub fn new(slot: Slot, bounds: Bounds, frames: Vec<Arc<PackedFrame>>, fps: f64, overlap: u32) -> Self {
        Self { slot, bounds, frames, fps, overlap, pixel_ratio: 2, side_crop: None, bottom_padding: 0 }
    }

    pub fn frame_width(&self) -> u32 {
        self.side_crop.map_or_else(|| self.frames.first().map_or(0, |frame| frame.dimensions[0]), |crop| crop.scaled_width)
    }

    pub(crate) fn pad_bottom(&mut self, padding: u32) -> io::Result<()> {
        let height = self.frames[0].dimensions[1].checked_add(self.bottom_padding)
            .and_then(|height| height.checked_add(padding)).ok_or_else(|| invalid("Side padding overflow"))?;
        if height > 8192 || u64::from(height) * u64::from(self.frame_width()) > 16_777_216 {
            return Err(invalid("Padded decoration exceeds the stage pixel budget"));
        }
        self.bottom_padding += padding;
        Ok(())
    }

    /// Crop and pad the selected side image without retaining a second encoded sequence.
    pub fn decode_frame(&self, index: usize) -> io::Result<RgbaImage> {
        let frame = self.frames.get(index).ok_or_else(|| invalid("Decoration frame index out of range"))?;
        let image = frame.decode()?;
        let image = if let Some(crop) = self.side_crop {
            let part = imageops::crop_imm(&image, crop.left, 0, crop.width, image.height()).to_image();
            imageops::resize(&part, crop.scaled_width, image.height(), FilterType::Lanczos3)
        } else { image };
        if self.bottom_padding == 0 { return Ok(image); }
        let mut padded = RgbaImage::new(image.width(), image.height() + self.bottom_padding);
        imageops::replace(&mut padded, &image, 0, 0);
        Ok(padded)
    }
}
pub type Decorations=BTreeMap<Slot,BakedSlot>;
fn viewport_for(slot:Slot,bounds:Bounds)->Bounds{
    let mut view=slot.viewport();
    view.bottom=view.bottom.min(bounds.bottom.floor());
    match slot{
        Slot::Left=>{view.right=view.right.max(bounds.right.ceil()).min(240.);view.left=view.left.max(bounds.left.floor().min(-241.));},
        Slot::Right=>{view.left=view.left.min(bounds.left.floor()).max(-240.);view.right=view.right.min(bounds.right.ceil().max(241.));},
        Slot::Bottom=>{
            let half=260f64.max((-bounds.left).max(bounds.right).ceil()).min(960.);
            view.left=-half;view.right=half;view.top=view.top.max(bounds.top.ceil()).min(HIT_Y);
        }
    }
    view
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum MaskMode{None,Inside,Outside}
#[derive(Clone,Debug)]
pub struct StaticMask{
    pub layer:Layer,
    /// Unity's custom sorting order interval: back < order <= front.
    pub sorting_range:Option<(i32,i32)>,
}
impl StaticMask{
    fn accepts(&self,order:i32)->bool{self.sorting_range.is_none_or(|(back,front)|back<order&&order<=front)}
}

#[derive(Default)]
struct MaskRasters {
    images: HashMap<Vec<usize>, Arc<RgbaImage>>,
    bytes: u64,
}

impl MaskRasters {
    fn draw(
        &mut self, view: Viewport, layer: Layer, mode: MaskMode, ids: Vec<usize>,
        mask_layer: impl Fn(usize) -> Layer,
    ) -> io::Result<Option<Draw>> {
        let inverse = mode == MaskMode::Outside;
        let mask = if ids.is_empty() {
            if mode == MaskMode::Inside {
                return Ok(None);
            }
            None
        } else {
            let image = if let Some(image) = self.images.get(&ids) {
                image.clone()
            } else {
                self.bytes = self.bytes.checked_add(u64::from(view.width) * u64::from(view.height) * 4)
                    .filter(|bytes| *bytes <= 128 * 1024 * 1024).ok_or_else(|| invalid("Scene mask memory budget exceeded"))?;
                let parts: Vec<_> = ids.iter().map(|&index| Draw { layer: mask_layer(index), mask: None }).collect();
                let image = Arc::new(scene_render::render(view, &parts)?);
                self.images.insert(ids, image.clone());
                image
            };
            Some(Mask { image, inverse })
        };
        Ok(Some(Draw { layer, mask }))
    }
}

/// Apply the masks from one authored scene before composing it with other scenes.
pub fn authored_draws(
    view: Viewport, layers: impl IntoIterator<Item = (Layer, MaskMode)>, masks: &[StaticMask],
) -> io::Result<Vec<Draw>> {
    let mut rasters = MaskRasters::default();
    let mut draws = Vec::new();
    for (layer, mode) in layers {
        let matching = if mode == MaskMode::None { Vec::new() } else {
            masks.iter().enumerate().filter_map(|(index, mask)| mask.accepts(layer.order).then_some(index)).collect()
        };
        if let Some(draw) = rasters.draw(view, layer, mode, matching, |i| masks[i].layer.clone())? {
            draws.push(draw);
        }
    }
    Ok(draws)
}
pub fn threshold_mask(image:&RgbaImage,cutoff:f64)->io::Result<RgbaImage>{
    if !cutoff.is_finite()||!(0.0..=1.0).contains(&cutoff)||image.width()==0||image.height()==0{
        return Err(invalid("Invalid SpriteMask threshold"));
    }
    Ok(RgbaImage::from_fn(image.width(),image.height(),|x,y|{
        let alpha=if f64::from(image.get_pixel(x,y)[3])>cutoff*255.0{255}else{0};
        image::Rgba([255,255,255,alpha])
    }))
}
pub fn bake_slot(slot:Slot,layers:&[AnimatedLayer],still:bool)->io::Result<Option<BakedSlot>>{
    bake_slot_masked(slot,layers,&vec![MaskMode::None;layers.len()],&[],still)
}
pub fn bake_slot_masked(slot:Slot,layers:&[AnimatedLayer],modes:&[MaskMode],masks:&[StaticMask],still:bool)->io::Result<Option<BakedSlot>>{
    bake_slot_frames(slot, layers, modes, masks, still, None)
}

pub struct MotionBindings<'a> {
    pub scene: &'a Scene,
    /// The node index and whether the SpriteRenderer reads its serialized size.
    pub layers: &'a [(usize, bool)],
    pub masks: &'a [usize],
    pub cancelled: Option<&'a AtomicBool>,
}

pub fn bake_slot_with_motion(
    slot: Slot, layers: &[AnimatedLayer], modes: &[MaskMode], masks: &[StaticMask], still: bool,
    bindings: &MotionBindings<'_>,
) -> io::Result<Option<BakedSlot>> {
    if bindings.layers.len() != layers.len() || bindings.masks.len() != masks.len() {
        return Err(invalid("Decoration motion binding count differs from its layers"));
    }
    bake_slot_frames(slot, layers, modes, masks, still, Some(bindings))
}

fn project_pose(mut layer: Layer, pose: Pose, resizable: bool, beat_opacity: bool) -> Option<Layer> {
    if !pose.active { return None; }
    layer.matrix = pose.world;
    let Style { colour, alpha, playing_alpha, size, material_alpha, .. } = pose.style;
    for (index, tint) in colour[..3].iter().enumerate() {
        if let Some(tint) = tint { layer.colour[index] = (tint.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8; }
    }
    let alpha = if beat_opacity { playing_alpha } else { alpha.or(colour[3]) }
        .unwrap_or(f64::from(layer.colour[3]) / 255.0);
    layer.colour[3] = (alpha.clamp(0.0, 1.0) * material_alpha.unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
    if layer.colour[3] == 0 { return None; }
    if resizable {
        let rect = &mut layer.rect;
        if let Some(width) = size[0] {
            if width <= 0.0 { return None; }
            let ratio = width / rect.width();
            rect.left *= ratio;
            rect.right *= ratio;
        }
        if let Some(height) = size[1] {
            if height <= 0.0 { return None; }
            let ratio = height / rect.height();
            rect.top *= ratio;
            rect.bottom *= ratio;
        }
    }
    Some(layer)
}

fn bake_slot_frames(
    slot: Slot, layers: &[AnimatedLayer], modes: &[MaskMode], masks: &[StaticMask], still: bool,
    motion: Option<&MotionBindings<'_>>,
) -> io::Result<Option<BakedSlot>> {
    if layers.len()!=modes.len()||masks.len()>1000{return Err(invalid("Invalid decoration mask binding count"));}
    if layers.is_empty(){return Ok(None);}
    let cancellation = motion.and_then(|motion| motion.cancelled);
    let check_cancelled = || {
        if cancellation.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "Decoration preview cancelled"));
        }
        Ok(())
    };
    check_cancelled()?;
    let mut bounds=None::<Bounds>;let mut periods=Vec::new();
    for layer in layers{
        layer.validate()?;
        for p in [layer.period(),layer.opacity_period()].into_iter().flatten(){periods.push(p.max(1.0));}
    }
    let matching_masks: Vec<Vec<usize>> = layers.iter().zip(modes).map(|(layer, mode)| {
        if *mode == MaskMode::None { return Vec::new(); }
        masks.iter().enumerate().filter_map(|(i, mask)| mask.accepts(layer.base.order).then_some(i)).collect()
    }).collect();
    let mut mask_targets: Vec<_> = motion.map_or_else(Vec::new, |motion| {
        matching_masks.iter().flatten().map(|&index| motion.masks[index]).collect()
    });
    mask_targets.sort_unstable();
    mask_targets.dedup();
    let motion = motion.and_then(|motion| {
        let targets = motion.layers.iter().map(|&(node, _)| node).chain(mask_targets.iter().copied());
        let clips = motion.scene.clips_for(targets);
        (!clips.is_empty()).then_some((motion, clips))
    });
    if let Some((motion, clips)) = &motion {
        periods.extend(clips.iter().filter_map(|&index| motion.scene.clips[index].period().map(|seconds| (seconds * LEGACY_FPS).max(1.0))));
    }
    let period = loop_period(&periods)?;
    let count = sample_count(period)?;
    let period_seconds = period / LEGACY_FPS;
    let poses_at = |index| -> io::Result<Option<Vec<Pose>>> {
        motion.as_ref().map(|(motion, clips)| motion.scene.sample(clips, (index as f64 / count as f64) * period_seconds, period_seconds)).transpose()
    };
    let layer_at = |index: usize, states, poses: Option<&[Pose]>| {
        let source = &layers[index];
        let layer = source.sample(states);
        if let (Some((motion, _)), Some(poses)) = (&motion, poses) {
            let (node, resize) = motion.layers[index];
            project_pose(layer, poses[node], resize, source.opacity.is_some())
        } else { Some(layer) }
    };
    if motion.is_some() {
        for frame in 0..count {
            check_cancelled()?;
            let poses = poses_at(frame)?;
            for (index, layer) in layers.iter().enumerate() {
                if let Some(layer) = layer_at(index, layer.sampled(frame, count, period), poses.as_deref()) {
                    let rect = layer.bounds();
                    if rect.valid() { bounds = Some(bounds.map_or(rect, |bound| bound.union(rect))); }
                }
            }
        }
    } else {
        for layer in layers {
            for frame in std::iter::once(usize::MAX).chain(0..layer.frames.len()) {
                let rect = layer.sample((frame, 255)).bounds();
                if rect.valid() { bounds = Some(bounds.map_or(rect, |b| b.union(rect))); }
            }
        }
    }
    let Some(bounds)=bounds else{return Ok(None);};
    let bounds=viewport_for(slot,bounds);
    let w=bounds.width();let h=bounds.height();
    if !bounds.valid()||w>8192.0||h>8192.0||w*h>16_777_216.0{return Err(invalid("Decoration viewport exceeds budget"));}
    let view=Viewport{bounds,width:w.round_ties_even().max(1.0)as u32,height:h.round_ties_even().max(1.0)as u32};
    // Share mask rasters across frames when none of the mask nodes is animated.
    let animated_masks = motion.as_ref().is_some_and(|(motion, _)| !motion.scene.clips_for(mask_targets.iter().copied()).is_empty());
    let mut mask_rasters = MaskRasters::default();
    let mut cached=HashMap::<Vec<(usize,u8)>,Arc<PackedFrame>>::new();
    let mut previous = None::<(Vec<(usize, u8)>, Vec<Pose>, Arc<PackedFrame>)>;
    let mut stored=0usize;let mut frames=Vec::new();
    for index in 0..count{
        check_cancelled()?;
        let states=layers.iter().map(|l|l.sampled(index,count,period)).collect::<Vec<_>>();
        let packed=if let Some(frame)=cached.get(&states){frame.clone()}else{
            let poses = poses_at(index)?;
            if let (Some((motion, _)), Some(poses), Some((old_states, old_poses, old_frame))) = (&motion, &poses, &previous) {
                let same_pose = |node: usize| poses[node] == old_poses[node] || (!poses[node].active && !old_poses[node].active);
                if states == *old_states && motion.layers.iter().all(|&(node, _)| same_pose(node))
                    && mask_targets.iter().copied().all(same_pose) {
                    if !still { frames.push(old_frame.clone()); }
                    continue;
                }
            }
            if animated_masks { mask_rasters = MaskRasters::default(); }
            let mut draw = Vec::new();
            for (i, (state, mode)) in states.iter().copied().zip(modes).enumerate() {
                let Some(layer) = layer_at(i, state, poses.as_deref()) else { continue; };
                let ids = matching_masks[i].iter().copied().filter(|&index| {
                    match (&motion, &poses) {
                        (Some((motion, _)), Some(poses)) => poses[motion.masks[index]].active,
                        _ => true,
                    }
                }).collect();
                let mask_layer = |index: usize| {
                    let mut layer = masks[index].layer.clone();
                    if let (Some((motion, _)), Some(poses)) = (&motion, &poses) {
                        layer.matrix = poses[motion.masks[index]].world;
                    }
                    layer
                };
                if let Some(layer) = mask_rasters.draw(view, layer, *mode, ids, mask_layer)? {
                    draw.push(layer);
                }
            }
            let frame=Arc::new(PackedFrame::encode(&scene_render::render(view,&draw)?)?);
            stored=stored.checked_add(frame.png.len()).filter(|&n|n<=MAX_PNG_BYTES).ok_or_else(||invalid("Packed decoration memory budget exceeded"))?;
            if let Some(poses) = poses { previous = Some((states, poses, frame.clone())); }
            else { cached.insert(states, frame.clone()); }
            frame
        };
        if still{if packed.alpha.is_some(){frames.push(packed);break;}}else{frames.push(packed);}
    }
    let mut visible=frames.iter().filter_map(|frame|frame.alpha);
    let Some(first)=visible.next()else{return Ok(None);};
    let union=visible.fold(first,|a,b|[a[0].min(b[0]),a[1].min(b[1]),a[2].max(b[2]),a[3].max(b[3])]);
    let (overlap, side_crop) = if slot != Slot::Bottom {
        let edge=if slot==Slot::Left{-240.0}else{240.0};
        let seam=(edge-bounds.left).round_ties_even().clamp(0.0,w)as u32;
        let x0=union[0].min(seam);let x1=union[2].max(seam);
        let overlap_px=if slot==Slot::Left{x1-seam}else{seam-x0};
        let scale=216.0*LEGACY_SCALE*2.0/480.0;
        let overlap=(f64::from(overlap_px)*scale).round_ties_even()as u32;
        let outer=(f64::from(x1-x0-overlap_px)*scale).round_ties_even()as u32;
        let scaled_width = (outer + overlap).max(1);
        (overlap, Some(SideCrop { left: x0, width: x1 - x0, scaled_width }))
    } else { (0, None) };
    if frames.iter().skip(1).all(|frame|frame.png.as_slice()==frames[0].png.as_slice()){frames.truncate(1);}
    let mut baked = BakedSlot::new(slot, bounds, frames, count as f64 * LEGACY_FPS / period, overlap);
    baked.side_crop = side_crop;
    Ok(Some(baked))
}
