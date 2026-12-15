//! Gear artwork conversion, independent of serialized Unity objects.
//! The native health-placement HUD and animated decoration layers are separate stages.
use crate::{decoration::{Decorations,Slot},layout::{column_widths,source_lanes},osk::Skin};
use image::{Rgba,RgbaImage,imageops::{self,FilterType}};
use std::{collections::{BTreeMap,HashMap},io,sync::Arc};

pub const LEGACY_SCALE:f64=1.6;
pub const STABLE_HEALTH_SCALE: f64 = 0.7;
pub const STAGE_HEIGHT:u32=480;
pub const SOURCE_SCALE:f64=480.0/1080.0;
pub const HIT_Y:f64=-214.0;
pub const FIXED_HIT_POSITION:u32=335;
const MAX_PIXELS:u64=16_777_216;
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,s)}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Affine(pub [f64;6]);
impl Affine{
    pub const IDENTITY:Self=Self([1.0,0.0,0.0,1.0,0.0,0.0]);
    pub fn from_pose(position:[f64;2],scale:[f64;2],rotation:[f64;4])->io::Result<Self>{
        if position.iter().chain(&scale).chain(&rotation).any(|v|!v.is_finite()){return Err(invalid("Non-finite transform"));}
        let [x,y,z,w]=rotation;
        let theta=(2.0*(w*z+x*y)).atan2(1.0-2.0*(y*y+z*z));
        let (s,c)=theta.sin_cos();
        Ok(Self([scale[0]*c,-scale[1]*s,scale[0]*s,scale[1]*c,position[0],position[1]]))
    }
    pub fn compose(self,child:Self)->Self{
        let [a,b,c,d,x,y]=self.0;let [e,f,g,h,u,v]=child.0;
        Self([a*e+b*g,a*f+b*h,c*e+d*g,c*f+d*h,a*u+b*v+x,c*u+d*v+y])
    }
    pub fn point(self,p:[f64;2])->[f64;2]{
        let [a,b,c,d,x,y]=self.0;[a*p[0]+b*p[1]+x,c*p[0]+d*p[1]+y]
    }
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct KeyPose{pub width:f64,pub height:f64,pub center_x:f64,pub center_y:f64}
impl KeyPose{
    pub fn from_sprite(matrix:Affine,size:[f64;2],pivot:[f64;2])->io::Result<Self>{
        let [w,h]=size;
        if matrix.0.iter().chain(&size).chain(&pivot).any(|v|!v.is_finite())||w<=0.0||h<=0.0{return Err(invalid("Invalid sprite pose"));}
        let [a,b,c,d,_,_]=matrix.0;
        let [center_x,center_y]=matrix.point([(0.5-pivot[0])*w,(0.5-pivot[1])*h]);
        let result=Self{width:a.abs()*w+b.abs()*h,height:c.abs()*w+d.abs()*h,center_x,center_y};
        if !result.valid(){return Err(invalid("Invalid projected sprite pose"));}Ok(result)
    }
    fn valid(self)->bool{
        [self.width,self.height,self.center_x,self.center_y].iter().all(|v|v.is_finite()&&v.abs()<=1_000_000.0)&&self.width>0.0&&self.height>0.0
    }
}
#[derive(Clone,Debug)]
pub struct KeyArt{pub image:Arc<RgbaImage>,pub pose:Option<KeyPose>}
#[derive(Clone,Debug,Default)]
pub struct KeyPair{pub idle:Option<KeyArt>,pub down:Option<KeyArt>,pub beam:Option<KeyBeam>}
#[derive(Clone,Debug)]
pub struct KeyBeam{pub image:Arc<RgbaImage>,pub offset:i32,pub colour:[u8;4]}
#[derive(Clone,Debug)]
pub struct StageLight{pub image:Arc<RgbaImage>,pub offset:i32,pub colours:Vec<[u8;4]>}
#[derive(Clone,Debug)]
pub struct HealthPlacement{
    pub x:f64,pub y:f64,pub length:f64,pub thickness:f64,
    pub direction:i32,pub slots:Vec<Slot>,pub flip_y:bool,
}
impl HealthPlacement{
    pub fn from_sprite(image:&RgbaImage,pivot:[f64;2],height:f64,matrix:Affine)->io::Result<Option<Self>>{
        if matrix.0.iter().chain(&pivot).any(|v|!v.is_finite())||!height.is_finite()||height<=0.0{
            return Err(invalid("Invalid health renderer geometry"));
        }
        let [a,b,c,d,mut x,mut y]=matrix.0;
        if a.abs()>1e-4||d.abs()>1e-4||b==0.0||c==0.0||bbox(image).is_none(){return Ok(None);}
        let direction=if c>0.0{1}else{-1};
        y-=c*pivot[0]*f64::from(image.width());
        let top=(1.0-pivot[1])*height;
        let across=-b*height;let length=c.abs()*f64::from(image.width());
        x+=b*top;
        let flip_y=across*f64::from(direction)<0.0;
        if flip_y{x+=across;}
        let center=x+f64::from(direction)*across.abs()/2.0;
        let slots=if center.abs()>=200.0{vec![if center<0.0{Slot::Left}else{Slot::Right}]}
            else if y.max(y+f64::from(direction)*length)<=HIT_Y{vec![Slot::Bottom]}
            else{vec![Slot::Left,Slot::Right]};
        Ok(Some(Self{x,y,length,thickness:across.abs(),direction,slots,flip_y}))
    }
}
#[derive(Clone,Debug)]
pub struct Gear{
    /// Source modes 4B/5B/6B/8B; vectors retain missing tracks explicitly.
    pub keys:BTreeMap<usize,Vec<KeyPair>>,
    pub line:Option<Arc<RgbaImage>>,
    pub colour:[u8;3],
    pub health:Option<Arc<RgbaImage>>,
    pub health_placement:Option<HealthPlacement>,
}
impl Default for Gear{
    fn default()->Self{Self{keys:BTreeMap::new(),line:None,colour:[15,19,27],health:None,health_placement:None}}
}
fn dim(n:f64)->io::Result<u32>{
    if !n.is_finite()||n<0.0||n>8192.0{return Err(invalid("Gear image dimension outside budget"));}
    Ok(n.round_ties_even()as u32)
}
fn size(w:u32,h:u32)->io::Result<()>{
    if w==0||h==0||u64::from(w)*u64::from(h)>MAX_PIXELS{return Err(invalid("Gear image pixel budget exceeded"));}
    Ok(())
}
fn bbox(img:&RgbaImage)->Option<[u32;4]>{
    let(mut x0,mut y0,mut x1,mut y1)=(img.width(),img.height(),0,0);
    for(x,y,p)in img.enumerate_pixels(){if p[3]!=0{x0=x0.min(x);y0=y0.min(y);x1=x1.max(x+1);y1=y1.max(y+1);}}
    (x1>x0&&y1>y0).then_some([x0,y0,x1,y1])
}
pub fn background_colour(img:&RgbaImage)->io::Result<[u8;3]>{
    size(img.width(),img.height())?;
    let mut sum=[0u64;3];let mut alpha=0u64;let n=u64::from(img.width())*u64::from(img.height());
    for p in img.pixels(){alpha+=u64::from(p[3]);for i in 0..3{sum[i]+=u64::from(p[i])*u64::from(p[3]);}}
    if alpha==0{return Ok([15,19,27]);}
    // Equivalent premultiplied average, apart from PIL's intermediate resize rounding.
    Ok(std::array::from_fn(|i|(sum[i]as f64/(255.0*n as f64)).round_ties_even()as u8))
}
pub fn compact_hit_line(img:&RgbaImage)->io::Result<Option<RgbaImage>>{
    let Some([x,y,r,b])=bbox(img)else{return Ok(None);};
    let crop=imageops::crop_imm(img,x,y,r-x,b-y).to_image();
    Ok(Some(imageops::resize(&crop,crop.width().min(432),5,FilterType::Lanczos3)))
}
pub fn compact_health_strip(img:&RgbaImage)->io::Result<RgbaImage>{
    size(img.width(),img.height())?;
    let coverage:Vec<u32>=img.rows().map(|row|row.filter(|p|p[3]>=32).count()as u32).collect();
    let maximum=coverage.iter().copied().max().unwrap_or(0);
    if maximum==0{return Ok(img.clone());}
    let peak=coverage.iter().position(|&n|n==maximum).unwrap();
    let(mut top,mut bottom)=(peak,peak+1);
    while top>0&&coverage[top-1]*4>=maximum{top-=1;}
    while bottom<coverage.len()&&coverage[bottom]*4>=maximum{bottom+=1;}
    let strip=imageops::crop_imm(img,0,top as u32,img.width(),(bottom-top)as u32).to_image();
    let [x,y,r,b]=bbox(&strip).ok_or_else(||invalid("Empty health strip"))?;
    Ok(imageops::crop_imm(&strip,x,y,r-x,b-y).to_image())
}
fn put_hd(skin:&mut Skin,name:&str,hd:RgbaImage)->io::Result<()>{
    size(hd.width(),hd.height())?;
    let w=(f64::from(hd.width())/2.0).round_ties_even().max(1.0)as u32;
    let h=(f64::from(hd.height())/2.0).round_ties_even().max(1.0)as u32;
    let sd=imageops::resize(&hd,w,h,FilterType::Lanczos3);
    skin.images.insert(format!("{name}.png"),Arc::new(sd));
    skin.images.insert(format!("{name}@2x.png"),Arc::new(hd));Ok(())
}
pub fn add_health(skin:&mut Skin,img:&RgbaImage)->io::Result<()>{
    add_health_at_offset(skin, img, 0)
}

pub(crate) fn add_health_at_offset(skin: &mut Skin, img: &RgbaImage, padding: u32) -> io::Result<()> {
    let strip=compact_health_strip(img)?;
    let w=(f64::from(strip.width())*SOURCE_SCALE).round_ties_even().clamp(88.0,156.0)as u32;
    let h=(f64::from(strip.height())*f64::from(w)/f64::from(strip.width())).round_ties_even().clamp(4.0,13.0)as u32;
    let fill=imageops::resize(&strip,2*w,2*h,FilterType::Lanczos3);
    let dimmed=RgbaImage::from_fn(fill.width(),fill.height(),|x,y|{
        let [r,g,b,a]=fill.get_pixel(x,y).0;
        Rgba([(f64::from(r)*0.24)as u8,(f64::from(g)*0.24)as u8,(f64::from(b)*0.24)as u8,a])
    });
    let bg_size = (2 * (w + 10), 2 * (padding + h + 20));
    size(bg_size.0, bg_size.1)?;
    let mut bg = RgbaImage::new(bg_size.0, bg_size.1);
    imageops::replace(&mut bg, &dimmed, 10, i64::from(2 * (padding + 16)));
    let mut padded = RgbaImage::new(2 * w, 2 * (padding + h));
    imageops::replace(&mut padded, &fill, 0, i64::from(2 * padding));
    put_hd(skin, "scorebar-bg", bg)?;
    put_hd(skin, "scorebar-colour", padded)
}
pub fn project_stage_light(beams:&[Option<KeyBeam>])->io::Result<Option<StageLight>>{
    let present=beams.iter().flatten().collect::<Vec<_>>();
    if present.is_empty(){return Ok(None);}
    let mut profiles=HashMap::<*const RgbaImage,[f64;3]>::new();
    for beam in &present{
        let image=&beam.image;
        size(image.width(),image.height())?;
        let key=Arc::as_ptr(image);
        profiles.entry(key).or_insert_with(||{
            let n=f64::from(image.width())*f64::from(image.height());let mut sum=[0.0;3];
            for p in image.pixels(){for i in 0..3{sum[i]+=(u32::from(p[i])*u32::from(p[3])/255)as f64;}}
            sum.map(|s|s/n)
        });
    }
    let profile=|b:&KeyBeam|profiles[&Arc::as_ptr(&b.image)];
    let score=|b:&KeyBeam|profile(b).into_iter().fold(f64::INFINITY,f64::min);
    let mut carrier=present[0];for beam in &present[1..]{if score(beam)>score(carrier){carrier=beam;}}
    let reference=profile(carrier);
    let colours=beams.iter().map(|beam|{
        let Some(beam)=beam else{return [0,0,0,1]};
        let measured=profile(beam);
        let mut rgb=beam.colour;
        for i in 0..3{if reference[i]>0.0{rgb[i]=(f64::from(rgb[i])*measured[i]/reference[i]).round_ties_even().clamp(0.0,255.0)as u8;}}
        rgb[3]=rgb[3].max(1);rgb
    }).collect();
    let mut offsets=present.iter().map(|b|b.offset).collect::<Vec<_>>();offsets.sort_unstable();
    let mid=offsets.len()/2;
    let offset=if offsets.len()%2==1{offsets[mid]}else{((f64::from(offsets[mid-1])+f64::from(offsets[mid]))/2.0).round_ties_even()as i32};
    Ok(Some(StageLight{image:carrier.image.clone(),offset,colours}))
}
pub fn project_key_cap(art:Option<&KeyArt>,lane_width:u32,top:u32,bottom:u32,lane_center:Option<f64>)->io::Result<RgbaImage>{
    let key_axis = lane_center.map(|center| center * 480.0 / 216.0);
    project_key_cap_scaled(art,lane_width,top,bottom,key_axis,SOURCE_SCALE,None)
}
fn project_key_cap_scaled(art:Option<&KeyArt>,lane_width:u32,top:u32,bottom:u32,key_axis:Option<f64>,source_scale:f64,backdrop:Option<&RgbaImage>)->io::Result<RgbaImage>{
    if lane_width<2||top>=bottom||bottom>STAGE_HEIGHT{return Err(invalid("Invalid key band"));}
    let w=dim(f64::from(lane_width)*LEGACY_SCALE)?;
    let h=dim(f64::from(STAGE_HEIGHT-top)*LEGACY_SCALE)?;
    size(w,h)?;
    let mut canvas=RgbaImage::new(w,h);
    if let Some(backdrop)=backdrop{
        let band_height=dim(f64::from(bottom-top)*LEGACY_SCALE)?.max(1);
        let backdrop=imageops::resize(backdrop,w,band_height,FilterType::Triangle);
        imageops::replace(&mut canvas,&backdrop,0,0);
    }
    if let Some(art)=art{
        if let Some(pose)=art.pose{
            if !pose.valid(){return Err(invalid("Invalid key pose"));}
            if bbox(&art.image).is_some(){
                let scale=source_scale.min(f64::from(lane_width-1)/pose.width.max(1.0));
                let pw=dim(pose.width*scale*LEGACY_SCALE)?.max(1);
                let ph=dim(pose.height*scale*LEGACY_SCALE)?.max(1);size(pw,ph)?;
                let y=((540.0-pose.center_y)*source_scale-f64::from(top))*LEGACY_SCALE-f64::from(ph)/2.0;
                let mut x=(i64::from(w)-i64::from(pw)).div_euclid(2);
                if let Some(axis) = key_axis {
                    let displacement = (pose.center_x - axis) * 216.0 / 480.0 * LEGACY_SCALE;
                    x = (x + displacement.round_ties_even() as i64).clamp(0, i64::from(w.saturating_sub(pw)));
                }
                let pixels=imageops::resize(art.image.as_ref(),pw,ph,FilterType::Lanczos3);
                imageops::overlay(&mut canvas,&pixels,x,y.round_ties_even()as i64);
            }
        }
    }
    Ok(canvas)
}
fn scale_key(image:&RgbaImage,ratio:f64)->io::Result<RgbaImage>{
    let w=dim(f64::from(image.width())*ratio)?.max(1);
    let h=dim(f64::from(image.height())*ratio)?.max(1);size(w,h)?;
    Ok(if (w,h)==image.dimensions(){image.clone()}else{imageops::resize(image,w,h,FilterType::Lanczos3)})
}
fn fit_key(image:&RgbaImage,height:u32)->io::Result<RgbaImage>{
    if image.height()<=height||height==0{return Ok(image.clone());}
    let w=dim(f64::from(image.width())*f64::from(height)/f64::from(image.height()))?.max(1);
    let art=imageops::resize(image,w,height,FilterType::Lanczos3);
    let mut out=RgbaImage::new(image.width(),height);
    imageops::replace(&mut out,&art,i64::from((image.width()-w)/2),0);Ok(out)
}
fn set(row:&mut Vec<(String,String)>,key:&str,value:impl ToString){
    let value=value.to_string();if let Some((_,old))=row.iter_mut().find(|(k,_)|k==key){*old=value;}
    else{row.push((key.to_owned(),value));}
}
fn has(row:&[(String,String)],key:&str)->bool{row.iter().any(|(k,_)|k==key)}
fn rgba_string(rgb:[u8;4])->String{format!("{},{},{},{}",rgb[0],rgb[1],rgb[2],rgb[3])}
impl Gear{
    /// Match Python's authored source lanes, including explicit 8B L/R selection.
    pub fn for_mode(&self,mode:usize,lr:bool)->io::Result<Vec<(usize,usize,&KeyPair)>>{
        source_lanes(mode,lr).ok_or_else(||invalid("Unsupported Gear target mode"))?.into_iter().map(|(source,index)|{
            let pair=self.keys.get(&source).and_then(|v|v.get(index)).ok_or_else(||invalid("Gear source lane absent"))?;
            Ok((source,index,pair))
        }).collect()
    }
}
/// Add base Gear to an existing note/effect skin. Preserve explicit per-column custom colours.
/// No dynamic decoration or native health HUD is implied by this operation.
pub fn apply_gear(skin:&mut Skin,gear:&Gear,lr:bool,stage_lights:bool)->io::Result<Vec<String>>{
    apply_gear_with_layout(skin,gear,lr,stage_lights,SOURCE_SCALE,&BTreeMap::new())
}
pub fn key_band(gear:&Gear,mode:usize,lr:bool,hint:bool,source_scale:f64)->io::Result<Option<(u32,u32)>>{
    if !source_scale.is_finite()||source_scale<=0.0||source_scale>2.0{return Err(invalid("Invalid Gear source scale"));}
    let lanes=gear.for_mode(mode,lr)?;
    let visible=lanes.iter().flat_map(|(_,_,pair)|[pair.idle.as_ref(),pair.down.as_ref()]).flatten().filter_map(|a|a.pose).collect::<Vec<_>>();
    if visible.iter().any(|p|!p.valid()){return Err(invalid("Invalid authored Gear pose"));}
    if visible.is_empty(){return Ok(None);}
    let top=visible.iter().map(|p|((540.0-p.center_y-p.height/2.0)*source_scale).trunc()).fold(f64::INFINITY,f64::min)
        .max(f64::from(FIXED_HIT_POSITION)+if hint{2.0}else{0.0});
    let bottom=visible.iter().map(|p|((540.0-p.center_y+p.height/2.0)*source_scale).ceil()).fold(f64::NEG_INFINITY,f64::max).min(480.0);
    Ok(if bottom>top{Some((top as u32,bottom as u32))}else{None})
}
pub fn apply_gear_with_layout(skin:&mut Skin,gear:&Gear,lr:bool,stage_lights:bool,source_scale:f64,backdrops:&BTreeMap<usize,Arc<RgbaImage>>)->io::Result<Vec<String>>{
    let mut warnings=Vec::new();
    let hint=if let Some(image)=&gear.line{
        if let Some(line)=compact_hit_line(image)?{put_hd(skin,"mania-stage-hint",line)?;true}else{false}
    }else{false};
    if !hint {
        // Preserve Gear without a separate line sprite without drawing a client fallback.
        put_hd(skin, "mania-stage-hint", RgbaImage::new(2, 2))?;
    }
    if let Some(health)=&gear.health{add_health(skin,health)?;}
    let transparent=Arc::new(RgbaImage::new(16,16));
    let colour=gear.colour.map(|v|(f64::from(v)*0.48).round_ties_even()as u8);
    for (mode,row) in &mut skin.rows{
        let mode=*mode;
        let widths=column_widths(mode).ok_or_else(||invalid("Invalid Gear mode"))?;
        let lanes=gear.for_mode(mode,lr)?;
        let total=widths.iter().sum::<u32>();
        set(row,"ColourColumnLine","255,255,255,70");
        set(row,"HitPosition",FIXED_HIT_POSITION);
        set(row,"StageHint","mania-stage-hint");
        set(row,"JudgementLine",0);
        let band=key_band(gear,mode,lr,hint,source_scale)?;
        let cap_height=lanes.iter().flat_map(|(_,_,pair)|[pair.idle.as_ref(),pair.down.as_ref()]).flatten().filter(|a|bbox(&a.image).is_some()).map(|a|a.image.height()).max().unwrap_or(0);
        let mut missing=0;let mut offset=0u32;
        for (index,((source,source_index,pair),&width)) in lanes.iter().zip(widths).enumerate(){
            let key=format!("Colour{}",index+1);
            if !has(row,&key){set(row,&key,rgba_string([colour[0],colour[1],colour[2],255]));}
            let key_axis = match mode {
                // Some 4B caps are grouped more closely than the osu!mania lanes.
                // Centre the resting cap and keep the authored press displacement.
                4 => pair.idle.as_ref().and_then(|art| art.pose)
                    .or_else(|| pair.down.as_ref().and_then(|art| art.pose))
                    .map(|pose| pose.center_x),
                5 | 6 => Some((f64::from(offset) + (f64::from(width) - f64::from(total)) / 2.0) * 480.0 / 216.0),
                _ => None,
            };
            let local=backdrops.get(&mode).and_then(|backdrop|{
                let x=offset*backdrop.width()/total;
                let right=(offset+width)*backdrop.width()/total;
                (right>x&&backdrop.height()>0).then(||imageops::crop_imm(backdrop.as_ref(),x,0,right-x,backdrop.height()).to_image())
            });
            offset+=width;
            let prefix=format!("gear-{mode}k-key{index}");
            if pair.idle.is_none()&&pair.down.is_none()&&band.is_none(){missing+=1;continue;}
            let source_width=column_widths(*source).ok_or_else(||invalid("Invalid source width"))?[*source_index];
            let key_image=|art:Option<&KeyArt>|->io::Result<Arc<RgbaImage>>{
                if let Some((top,bottom))=band{return project_key_cap_scaled(art,width,top,bottom,key_axis,source_scale,local.as_ref()).map(Arc::new);}
                if let Some(art)=art{
                    // Original Gear normally has a key_layout. Scale fallback is only used
                    // for unposed input art, and retain cap height consistency.
                    let image=if art.pose.is_none(){scale_key(&art.image,f64::from(width)/f64::from(source_width))?}else{art.image.as_ref().clone()};
                    return fit_key(&image,cap_height).map(Arc::new);
                }
                Ok(transparent.clone())
            };
            skin.images.insert(format!("{prefix}.png"),key_image(pair.idle.as_ref())?);
            set(row,&format!("KeyImage{index}"),&prefix);
            if pair.down.is_some(){
                let down=format!("{prefix}d");
                skin.images.insert(format!("{down}.png"),key_image(pair.down.as_ref())?);
                set(row,&format!("KeyImage{index}D"),down);
            }else{set(row,&format!("KeyImage{index}D"),&prefix);}
        }
        if missing>0{warnings.push(format!("{mode}K: {missing} missing Gear tracks; osu! defaults used"));}
        let light=if stage_lights{project_stage_light(&lanes.iter().map(|(_,_,p)|p.beam.clone()).collect::<Vec<_>>())?}else{None};
        if let Some(light)=light{
            let prefix=format!("mania-stage-light-{mode}k");
            skin.images.insert(format!("{prefix}.png"),light.image);
            set(row,"StageLight",prefix);set(row,"LightPosition",(FIXED_HIT_POSITION as i32+light.offset).clamp(0,STAGE_HEIGHT as i32));
            for(index,colour)in light.colours.into_iter().enumerate(){set(row,&format!("ColourLight{}",index+1),rgba_string(colour));}
        }else{
            skin.images.insert("mania-stage-light-clear.png".into(),transparent.clone());
            set(row,"StageLight","mania-stage-light-clear");set(row,"LightPosition",FIXED_HIT_POSITION);
            for index in 1..=mode{set(row,&format!("ColourLight{index}"),"255,255,255,0");}
        }
    }
    Ok(warnings)
}

/// Explicitly disable the client's fallback stage-light texture, even without Gear selected.
pub fn disable_stage_lights(skin:&mut Skin){
    skin.images.insert("mania-stage-light-clear.png".into(),Arc::new(RgbaImage::new(16,16)));
    for (mode,row) in &mut skin.rows{
        let hit=row.iter().find(|(k,_)|k=="HitPosition").map(|(_,v)|v.clone()).unwrap_or_else(||"405".to_owned());
        set(row,"StageLight","mania-stage-light-clear");set(row,"LightPosition",hit);
        for index in 1..=*mode{set(row,&format!("ColourLight{index}"),"255,255,255,0");}
    }
}


/// Lazer's legacy health display has a known native inset; preserve the Python
/// baseline's fixed anchor, scale and rotation. All JSON keys/types are constants;
/// only validated finite numeric geometry is interpolated.
#[derive(Clone)]
pub struct HealthHud {
    pub x: f64,
    pub rows: Vec<f64>,
    pub direction: i32,
}

fn hud_layout(layout: &HealthHud)->io::Result<Vec<u8>>{
    let HealthHud { x, rows, direction } = layout;
    if !x.is_finite()||x.abs()>10000.0||rows.is_empty()||rows.len()>2||
       rows.iter().any(|v|!v.is_finite()||v.abs()>10000.0)||!matches!(*direction,-1|1){
        return Err(invalid("Invalid native health HUD placement"));
    }
    fn component(kind:&str,x:f64,y:f64,anchor:&str,origin:&str,rotation:i32,scale:f64)->String{
        format!(r#"{{"Type":"osu.Game.{kind}, osu.Game","Position":{{"x":{x:.4},"y":{y:.4}}},"Rotation":{rotation},"Scale":{{"x":{scale},"y":{scale}}},"Anchor":"{anchor}","Origin":"{origin}","UsesFixedAnchor":true}}"#)
    }
    let mut components=vec![
        component("Skinning.LegacyScoreCounter",0.,0.,"TopRight","TopRight",0,1.),
        component("Skinning.LegacyAccuracyCounter",0.,48.,"TopRight","TopRight",0,1.),
        component("Skinning.LegacySongProgress",-100.,64.,"TopRight","CentreRight",0,1.),
        component("Screens.Play.HUD.HitErrorMeters.BarHitErrorMeter",0.,0.,"BottomCentre","CentreLeft",-90,1.),
    ];
    for &y in rows{
        components.push(component("Skinning.LegacyHealthDisplay",(x-16.0*f64::from(*direction))*LEGACY_SCALE,
            (y+4.8*f64::from(*direction))*LEGACY_SCALE,"TopCentre","TopLeft",-90*direction,LEGACY_SCALE));
    }
    Ok(format!(r#"{{"Version":1,"DrawableInfo":{{"global":[{}]}}}}"#,components.join(",")).into_bytes())
}
/// Apply native source-position health only when its authored decoration slots are
/// present. Otherwise leave the compact fallback health bar intact.
pub fn add_native_health(skin:&mut Skin,gear:&Gear,decos:&Decorations,source_scale:f64,source_bottom:f64,upscroll:bool)->io::Result<bool>{
    let (Some(source),Some(image))=(&gear.health_placement,&gear.health)else{return Ok(false);};
    if source.slots.is_empty()||source.slots.iter().any(|slot|!decos.contains_key(slot)){return Ok(false);}
    if !source_scale.is_finite()||source_scale<=0.0||!source_bottom.is_finite()||
        [source.x,source.y,source.length,source.thickness].iter().any(|v|!v.is_finite())||
        source.length<=0.0||source.thickness<=0.0||!matches!(source.direction,-1|1){
        return Err(invalid("Invalid native health geometry"));
    }
    let bottom_slot=source.slots.as_slice()==[Slot::Bottom];
    let scale_x=if bottom_slot{source_scale}else{216.0/480.0};
    let x=source.x*scale_x;let mut y=(540.0-source.y)*source_scale;
    let length=dim(source.length*source_scale)?.max(1);
    let thickness=dim(source.thickness*scale_x)?.max(1);
    let mut rows=vec![y];
    if upscroll{
        if let Some(footer)=decos.get(&Slot::Bottom){
            let height=dim(footer.bounds.height()*source_scale)?.max(1);
            let padding=dim((footer.bounds.bottom-source_bottom)*source_scale)?;
            if bottom_slot{rows=vec![y+f64::from(height+2*padding)-f64::from(STAGE_HEIGHT)];}
            else{
                y+=f64::from(height+padding);
                rows=[y-f64::from(STAGE_HEIGHT),y].into_iter().filter(|origin|{
                    let end=*origin-f64::from(source.direction)*f64::from(length);
                    origin.min(end)<f64::from(STAGE_HEIGHT)&&origin.max(end)>0.0
                }).collect();
            }
        }
    }
    if rows.is_empty(){return Ok(false);}
    let w=length.checked_mul(2).ok_or_else(||invalid("Health length overflow"))?;
    let h=thickness.checked_mul(2).ok_or_else(||invalid("Health thickness overflow"))?;
    size(w,h)?;size(2*(length+5),2*(thickness+16))?;
    let image=if source.flip_y{imageops::flip_vertical(image.as_ref())}else{image.as_ref().clone()};
    let fill=imageops::resize(&image,w,h,FilterType::Lanczos3);
    let layout = HealthHud { x, rows, direction: source.direction };
    let hud = hud_layout(&layout)?;
    put_hd(skin,"scorebar-bg",RgbaImage::new(2*(length+5),2*(thickness+16)))?;
    put_hd(skin,"scorebar-colour",fill)?;
    skin.extra.insert("MainHUDComponents.json".into(),hud);
    skin.health_hud = Some(layout);
    Ok(true)
}
