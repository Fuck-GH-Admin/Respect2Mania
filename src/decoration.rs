//! Idle stage decoration timing and packed artwork. No runtime scene/3D library.
use crate::{gear::{HIT_Y,LEGACY_SCALE},scene_render::{self,Bounds,Draw,Layer,Mask,Slice,Viewport}};
use image::{RgbaImage,ImageEncoder,codecs::png::PngEncoder,imageops::{self,FilterType}};
use std::{collections::{BTreeMap,HashMap},io,sync::Arc};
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
pub enum Timing{Static,Automatic{fps:f64,looping:bool},Beat{cycles_per_measure:f64}}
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
            Timing::Beat{cycles_per_measure} if cycles_per_measure>0.0=>Some(MEASURE_SECONDS*LEGACY_FPS/cycles_per_measure),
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
            Timing::Beat{cycles_per_measure} if !cycles_per_measure.is_finite()||cycles_per_measure<=0.0=>return Err(invalid("Invalid decoration beat rate")),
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
            let value=match opacity.mode{0=>phase,1=>1.0-phase,2=>1.0-(2.0*phase-1.0).abs(),_=> (2.0*phase-1.0).abs()};
            (value*255.0).round_ties_even()as u8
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
    if layers.len()!=modes.len()||masks.len()>1000{return Err(invalid("Invalid decoration mask binding count"));}
    if layers.is_empty(){return Ok(None);}
    let mut bounds=None::<Bounds>;let mut periods=Vec::new();
    for layer in layers{
        layer.validate()?;
        for p in [layer.period(),layer.opacity_period()].into_iter().flatten(){periods.push(p.max(1.0));}
        for frame in std::iter::once(usize::MAX).chain(0..layer.frames.len()){
            let rect=layer.sample((frame,255)).bounds();
            if rect.valid(){bounds=Some(bounds.map_or(rect,|b|b.union(rect)));}
        }
    }
    let Some(bounds)=bounds else{return Ok(None);};
    let bounds=viewport_for(slot,bounds);
    let w=bounds.width();let h=bounds.height();
    if !bounds.valid()||w>8192.0||h>8192.0||w*h>16_777_216.0{return Err(invalid("Decoration viewport exceeds budget"));}
    let view=Viewport{bounds,width:w.round_ties_even().max(1.0)as u32,height:h.round_ties_even().max(1.0)as u32};
    // Masks are static world-space layers for this bake. Reuse identical sorting
    // selections and bound their viewport buffers; do not copy them per frame.
    let mut mask_cache=HashMap::<Vec<usize>,Arc<RgbaImage>>::new();
    let mut bound_masks=Vec::<(bool,Option<Mask>)>::with_capacity(layers.len());
    let mut mask_bytes=0u64;
    for (layer,mode) in layers.iter().zip(modes){
        if *mode==MaskMode::None{bound_masks.push((true,None));continue;}
        let ids=masks.iter().enumerate().filter_map(|(i,m)|m.accepts(layer.base.order).then_some(i)).collect::<Vec<_>>();
        if ids.is_empty(){bound_masks.push((*mode==MaskMode::Outside,None));continue;}
        let mask=if let Some(mask)=mask_cache.get(&ids){mask.clone()}else{
            mask_bytes=mask_bytes.checked_add(u64::from(view.width)*u64::from(view.height)*4).filter(|&n|n<=128*1024*1024).ok_or_else(||invalid("Decoration mask memory budget exceeded"))?;
            let parts=ids.iter().map(|&i|Draw{layer:masks[i].layer.clone(),mask:None}).collect::<Vec<_>>();
            let mask=Arc::new(scene_render::render(view,&parts)?);
            mask_cache.insert(ids,mask.clone());mask
        };
        bound_masks.push((true,Some(Mask{image:mask,inverse:*mode==MaskMode::Outside})));
    }
    let period=loop_period(&periods)?;let count=sample_count(period)?;
    let mut cached=HashMap::<Vec<(usize,u8)>,Arc<PackedFrame>>::new();
    let mut stored=0usize;let mut frames=Vec::new();
    for index in 0..count{
        let states=layers.iter().map(|l|l.sampled(index,count,period)).collect::<Vec<_>>();
        let packed=if let Some(frame)=cached.get(&states){frame.clone()}else{
            let draw=layers.iter().zip(&states).zip(&bound_masks).filter_map(|((l,&s),(visible,mask))|visible.then(||Draw{layer:l.sample(s),mask:mask.clone()})).collect::<Vec<_>>();
            let frame=Arc::new(PackedFrame::encode(&scene_render::render(view,&draw)?)?);
            stored=stored.checked_add(frame.png.len()).filter(|&n|n<=MAX_PNG_BYTES).ok_or_else(||invalid("Packed decoration memory budget exceeded"))?;
            cached.insert(states,frame.clone());frame
        };
        if still{if packed.alpha.is_some(){frames.push(packed);break;}}else{frames.push(packed);}
    }
    let mut visible=frames.iter().filter_map(|frame|frame.alpha);
    let Some(first)=visible.next()else{return Ok(None);};
    let union=visible.fold(first,|a,b|[a[0].min(b[0]),a[1].min(b[1]),a[2].max(b[2]),a[3].max(b[3])]);
    let mut overlap=0;
    if slot!=Slot::Bottom{
        let edge=if slot==Slot::Left{-240.0}else{240.0};
        let seam=(edge-bounds.left).round_ties_even().clamp(0.0,w)as u32;
        let x0=union[0].min(seam);let x1=union[2].max(seam);
        let overlap_px=if slot==Slot::Left{x1-seam}else{seam-x0};
        let scale=216.0*LEGACY_SCALE*2.0/480.0;
        overlap=(f64::from(overlap_px)*scale).round_ties_even()as u32;
        let outer=(f64::from(x1-x0-overlap_px)*scale).round_ties_even()as u32;
        let width=(outer+overlap).max(1);
        let mut transformed=HashMap::<*const PackedFrame,Arc<PackedFrame>>::new();
        let mut stored=0usize;
        for frame in &mut frames{
            let key=Arc::as_ptr(frame);
            if let Some(new)=transformed.get(&key){*frame=new.clone();continue;}
            let image=frame.decode()?;
            let crop=imageops::crop_imm(&image,x0,0,x1-x0,view.height).to_image();
            let image=imageops::resize(&crop,width,view.height,FilterType::Lanczos3);
            let new=Arc::new(PackedFrame::encode(&image)?);
            stored=stored.checked_add(new.png.len()).filter(|&n|n<=MAX_PNG_BYTES).ok_or_else(||invalid("Cropped decoration memory budget exceeded"))?;
            transformed.insert(key,new.clone());*frame=new;
        }
    }
    if frames.iter().skip(1).all(|frame|frame.png.as_slice()==frames[0].png.as_slice()){frames.truncate(1);}
    Ok(Some(BakedSlot{slot,bounds,frames,fps:count as f64*LEGACY_FPS/period,overlap,pixel_ratio:2}))
}
