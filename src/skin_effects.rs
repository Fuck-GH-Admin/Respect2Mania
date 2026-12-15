//! Skin component composition independent of Unity metadata.
use crate::osk::Skin;
use image::{RgbaImage,imageops::{self,FilterType}};
use std::{collections::{BTreeMap,HashMap},io,sync::Arc};

pub const JUDGEMENT_MAP:[(&str,&str);6]=[("300g","MAX"),("300","100"),("200","80"),("100","60"),("50","40"),("0","BREAK")];
pub const JUDGEMENT_FRAME_MS: f64 = 50.0;
pub const JUDGEMENT_VISIBLE_MS: f64 = 220.0;
const RANKING_JUDGEMENT_WIDTH: u32 = 192;
const RANKING_JUDGEMENT_HEIGHT: u32 = 32;
#[derive(Clone,Debug)]
pub struct Effect{pub frames:Vec<Arc<RgbaImage>>,pub fps:f64}
#[derive(Clone,Debug)]
pub struct Glyph{pub image:Arc<RgbaImage>,pub x:f64,pub top:f64,pub width:f64,pub height:f64,pub advance:f64}
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,s)}
fn set_row(skin:&mut Skin,key:&str,value:&str){
    for (_,row) in &mut skin.rows{
        if let Some((_,old))=row.iter_mut().find(|(k,_)|k==key){*old=value.to_owned();}
        else{row.push((key.to_owned(),value.to_owned()));}
    }
}
pub fn add_judgements(skin:&mut Skin,source:&BTreeMap<String,Arc<RgbaImage>>)->io::Result<Vec<String>>{
    if source.is_empty(){return Err(invalid("No judgement artwork"));}
    let mut missing=vec![];let mut count=0;
    for (target,original) in JUDGEMENT_MAP{
        if let Some(img)=source.get(original){
            if img.width()==0||img.height()==0{return Err(invalid("Empty judgement image"));}
            let prefix = gameplay_judgement(skin, target);
            skin.images.insert(format!("{prefix}.png"), img.clone());
            let ranking = ranking_judgement(img);
            skin.images.insert(format!("mania-hit{target}.png"), Arc::new(ranking));
            count+=1;
        }else{missing.push(original.to_owned());}
    }
    if count==0{return Err(invalid("No recognized judgement artwork"));}
    Ok(missing)
}

// Stable's results screen reads the root sprite, even when gameplay uses a custom path.
fn ranking_judgement(image: &RgbaImage) -> RgbaImage {
    let Some([left, top, right, bottom]) = crate::decoration::alpha_bounds(image) else {
        return RgbaImage::new(1, 1);
    };
    let visible = imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
    let scale = (f64::from(RANKING_JUDGEMENT_WIDTH) / f64::from(visible.width()))
        .min(f64::from(RANKING_JUDGEMENT_HEIGHT) / f64::from(visible.height()));
    if scale >= 1.0 {
        return visible;
    }
    let width = (f64::from(visible.width()) * scale).round().max(1.0) as u32;
    let height = (f64::from(visible.height()) * scale).round().max(1.0) as u32;
    imageops::resize(&visible, width, height, FilterType::Lanczos3)
}

fn gameplay_judgement(skin: &mut Skin, grade: &str) -> String {
    let prefix = format!("judgement/mania-hit{grade}");
    set_row(skin, &format!("Hit{grade}"), &prefix);
    prefix
}

pub fn add_judgement_animation(skin: &mut Skin, grade: &str, frames: Vec<RgbaImage>) {
    if frames.is_empty() {
        return;
    }
    let prefix = gameplay_judgement(skin, grade);
    for (index, frame) in frames.into_iter().enumerate() {
        skin.images.insert(format!("{prefix}-{index}.png"), Arc::new(frame));
    }
}
pub fn pad_effect(images:Vec<Option<Arc<RgbaImage>>>,fps:f64)->io::Result<Effect>{
    if images.is_empty()||images.len()>1000{return Err(invalid("Invalid effect frame count"));}
    let w=images.iter().flatten().map(|image|image.width()).max().ok_or_else(||invalid("Empty effect"))?;
    let h=images.iter().flatten().map(|image|image.height()).max().ok_or_else(||invalid("Empty effect"))?;
    if w==0||h==0||u64::from(w)*u64::from(h)*images.len()as u64>67_108_864{return Err(invalid("Effect pixel budget exceeded"));}
    let mut blank=None;
    let mut cache=HashMap::<*const RgbaImage,Arc<RgbaImage>>::new();
    let frames=images.into_iter().map(|image|{
        let Some(img)=image else{return blank.get_or_insert_with(||Arc::new(RgbaImage::new(w,h))).clone();};
        if img.dimensions()==(w,h){return img;}
        let key=Arc::as_ptr(&img);
        cache.entry(key).or_insert_with(||{
            let mut canvas=RgbaImage::new(w,h);
            imageops::replace(&mut canvas,img.as_ref(),i64::from((w-img.width())/2),i64::from((h-img.height())/2));
            Arc::new(canvas)
        }).clone()
    }).collect();
    Ok(Effect{frames,fps})
}
fn fit(image:&RgbaImage,limit:u32)->io::Result<RgbaImage>{
    let (w,h)=image.dimensions();
    if w==0||h==0{return Err(invalid("Empty effect frame"));}
    let ratio=f64::from(limit)/f64::from(w.max(h));
    let width=(f64::from(w)*ratio).round_ties_even().max(1.0)as u32;
    let height=(f64::from(h)*ratio).round_ties_even().max(1.0)as u32;
    Ok(if (width,height)==(w,h){image.clone()}else{imageops::resize(image,width,height,FilterType::Lanczos3)})
}
pub fn add_coolbomb(skin:&mut Skin,effect:&Effect)->io::Result<()>{
    if effect.frames.is_empty()||effect.frames.len()>1000{return Err(invalid("Invalid Coolbomb sequence"));}
    let fps=if (1.0..=240.0).contains(&effect.fps){effect.fps}else{60.0};
    let count=(effect.frames.len()as f64*60.0/fps).round_ties_even().clamp(1.0,180.0)as usize;
    let mut cache=HashMap::<usize,(Arc<RgbaImage>,Arc<RgbaImage>)>::new();
    for index in 0..count{
        let source=((index as f64*fps/60.0)as usize).min(effect.frames.len()-1);
        if !cache.contains_key(&source){
            let hd=fit(&effect.frames[source],144)?;
            let w=(f64::from(hd.width())/2.0).round_ties_even().max(1.0)as u32;
            let h=(f64::from(hd.height())/2.0).round_ties_even().max(1.0)as u32;
            let sd=imageops::resize(&hd,w,h,FilterType::Lanczos3);
            cache.insert(source,(Arc::new(sd),Arc::new(hd)));
        }
        let (sd,hd)=&cache[&source];
        for prefix in ["lightingN","lightingL"]{
            let name=if count==1{prefix.to_owned()}else{format!("{prefix}-{index}")};
            skin.images.insert(format!("{name}.png"),sd.clone());
            skin.images.insert(format!("{name}@2x.png"),hd.clone());
        }
    }
    set_row(skin,"LightingN","lightingN");set_row(skin,"LightingL","lightingL");Ok(())
}
pub fn disable_hit_explosions(skin:&mut Skin){
    skin.images.retain(|name,_|!name.starts_with("lightingN")&&!name.starts_with("lightingL"));
    let clear=Arc::new(RgbaImage::new(16,16));
    skin.images.insert("lightingN.png".into(),clear.clone());skin.images.insert("lightingL.png".into(),clear);
    set_row(skin,"LightingN","lightingN");set_row(skin,"LightingL","lightingL");
}
fn dimension(n:f64)->io::Result<u32>{
    if !n.is_finite()||n<0.0||n>8192.0{return Err(invalid("Combo glyph geometry exceeds limit"));}
    Ok(n as u32)
}
pub fn pack_combo_digits(glyphs:&BTreeMap<char,Glyph>)->io::Result<(BTreeMap<char,Arc<RgbaImage>>,i32)>{
    if glyphs.len()!=10||!('0'..='9').all(|c|glyphs.contains_key(&c)){return Err(invalid("Combo font must contain ten digits"));}
    for glyph in glyphs.values(){
        if [glyph.x,glyph.top,glyph.width,glyph.height,glyph.advance].iter().any(|v|!v.is_finite())||
            glyph.width<=0.0||glyph.height<=0.0||glyph.advance<=0.0||glyph.image.width()==0||glyph.image.height()==0{return Err(invalid("Invalid combo glyph"));}
    }
    let max_height=glyphs.values().map(|g|g.height).fold(0.0,f64::max);
    let scale=40.0/max_height;
    let left=glyphs.values().map(|g|g.x).fold(0.0,f64::min);
    let top=glyphs.values().map(|g|g.top).fold(f64::NEG_INFINITY,f64::max);
    let bottom=glyphs.values().map(|g|g.top-g.height).fold(f64::INFINITY,f64::min);
    let mut placements=Vec::new();let mut overlap=0u32;let mut canvas_height=dimension(((top-bottom)*scale).ceil())?;
    for (&digit,glyph) in glyphs{
        let x=dimension(((glyph.x-left)*scale).round_ties_even())?;
        let y=dimension(((top-glyph.top)*scale).round_ties_even())?;
        let right=dimension(((glyph.x-left+glyph.width)*scale).round_ties_even())?;
        let width=right.saturating_sub(x).max(1);
        let height=dimension((glyph.height*scale).round_ties_even().max(1.0))?;
        let advance=dimension((glyph.advance*scale).round_ties_even().max(1.0))?;
        overlap=overlap.max((x+width).saturating_sub(advance));canvas_height=canvas_height.max(y+height);
        placements.push((digit,glyph,x,y,width,height,advance));
    }
    let mut images=BTreeMap::new();
    for (digit,glyph,x,y,w,h,advance) in placements{
        let width=advance+overlap;
        if u64::from(width)*u64::from(canvas_height)>16_777_216{return Err(invalid("Combo glyph canvas exceeds pixel budget"));}
        let mut canvas=RgbaImage::new(width,canvas_height);
        let resized=imageops::resize(glyph.image.as_ref(),w,h,FilterType::Lanczos3);
        imageops::replace(&mut canvas,&resized,i64::from(x),i64::from(y));
        images.insert(digit,Arc::new(canvas));
    }
    Ok((images,overlap as i32))
}
pub fn add_combo(skin:&mut Skin,glyphs:&BTreeMap<char,Glyph>)->io::Result<()>{
    let (digits,overlap)=pack_combo_digits(glyphs)?;
    for (digit,image) in digits{skin.images.insert(format!("combo-{digit}.png"),image);}
    skin.combo_overlap=Some(overlap);set_row(skin,"ComboPosition","140");Ok(())
}
