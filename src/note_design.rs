//! Custom note generation and reusable RGBA note transforms.
use image::{imageops::{self, FilterType}, GrayImage, Luma, Rgba, RgbaImage};
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

pub type Colour = [u8; 3];
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "note-settings", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "lowercase"))]
pub enum Shape { #[default] Ball, Brick }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "note-settings", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackDesign {
    pub shape: Option<Shape>,
    pub note_colour: Option<Colour>,
    pub track_colour: Option<Colour>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "note-settings", derive(serde::Serialize, serde::Deserialize))]
pub struct NoteDesign {
    pub scale: u8,
    pub shape: Shape,
    pub ball_colour: Colour,
    pub brick_colour: Colour,
    pub tracks: BTreeMap<usize, Vec<TrackDesign>>,
}
impl Default for NoteDesign {
    fn default() -> Self {
        Self { scale:100, shape:Shape::Ball, ball_colour:[122,214,255],
               brick_colour:[255,185,113], tracks:BTreeMap::new() }
    }
}
fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput,message) }
impl NoteDesign {
    pub fn validate(&self) -> io::Result<()> {
        if !(50..=100).contains(&self.scale) || self.tracks.iter().any(|(&mode, tracks)| !(1..=10).contains(&mode) || tracks.len()!=mode) {
            return Err(invalid("无效的音符缩放比例或轨道配置。"));
        }
        Ok(())
    }
    pub fn for_mode(&self, mode: usize) -> io::Result<Vec<TrackDesign>> {
        if !(1..=10).contains(&mode) { return Err(invalid("无效键数。")); }
        self.validate()?;
        Ok(self.tracks.get(&mode).cloned().unwrap_or_else(||vec![TrackDesign::default();mode]))
    }
    pub fn colour(&self, shape: Shape) -> Colour {
        match shape { Shape::Ball=>self.ball_colour, Shape::Brick=>self.brick_colour }
    }
}
#[derive(Clone, Debug)]
pub struct Lane {
    pub parts: [Arc<RgbaImage>; 4], // tap, head, body, tail
    pub animations: [Vec<Arc<RgbaImage>>;4],
}

pub fn recolour(img: &RgbaImage, colour: Colour) -> RgbaImage {
    RgbaImage::from_fn(img.width(),img.height(),|x,y|{
        let [r,g,b,a]=img.get_pixel(x,y).0;
        // Pillow RGB -> L uses a rounded integer luminance.
        let shade=(u32::from(r)*19595+u32::from(g)*38470+u32::from(b)*7471+32768)>>16;
        Rgba([(shade*u32::from(colour[0])/255) as u8,
              (shade*u32::from(colour[1])/255) as u8,
              (shade*u32::from(colour[2])/255) as u8,a])
    })
}
pub fn scale_note(img: &RgbaImage, percent: u8) -> io::Result<RgbaImage> {
    if !(50..=100).contains(&percent) { return Err(invalid("音符大小必须为 50–100%。")); }
    if percent == 100 { return Ok(img.clone()); }
    let width = (f64::from(img.width())*100.0/f64::from(percent)).round_ties_even();
    if width > f64::from(u32::MAX) { return Err(invalid("音符尺寸溢出。")); }
    let width=width as u32;
    let mut out=RgbaImage::new(width,img.height());
    imageops::replace(&mut out,img,i64::from((width-img.width())/2),0);
    Ok(out)
}
pub fn transform_lane(source: &Lane, colour: Option<Colour>, scale: u8) -> io::Result<Lane> {
    if !(50..=100).contains(&scale) { return Err(invalid("无效音符大小。")); }
    if colour.is_none() && scale==100 { return Ok(source.clone()); }
    let transform=|img:&Arc<RgbaImage>| {
        let recoloured=colour.map(|c|recolour(img,c));
        scale_note(recoloured.as_ref().unwrap_or(img),scale).map(Arc::new)
    };
    let mut result=source.clone();
    for i in 0..4 {
        result.parts[i]=transform(&source.parts[i])?;
        result.animations[i]=source.animations[i].iter().map(&transform).collect::<io::Result<_>>()?;
    }
    Ok(result)
}
fn template(shape: Shape) -> GrayImage {
    let (h,inset,radius) = match shape {Shape::Ball=>(108,10,54),Shape::Brick=>(28,4,6)};
    let d=3u32;
    let mask=GrayImage::from_fn(128*d,h*d,|x,y|{
        let x=(f64::from(x)+0.5)/f64::from(d);
        let y=(f64::from(y)+0.5)/f64::from(d);
        let dx=(x-64.0).abs()-(64.0-f64::from(inset+radius));
        let dy=(y-f64::from(h)/2.0).abs()-(f64::from(h)/2.0-f64::from(radius));
        let distance=dx.max(0.0).hypot(dy.max(0.0))+dx.max(dy).min(0.0)-f64::from(radius);
        Luma([if distance<=0.0 {255}else{0}])
    });
    imageops::resize(&mask,128,h,FilterType::Lanczos3)
}
pub fn custom_note_parts(shape: Shape, colour: Colour, percent: u8) -> io::Result<Lane> {
    let mask=template(shape);
    let (w,h)=mask.dimensions();
    let tap=RgbaImage::from_fn(w,h,|x,y|{
        let position=f64::from(x)/f64::from(w);
        let shade=(149.0+87.0*(-((position-0.39)/0.33).powi(2)).exp()+14.0*(-((position-0.75)/0.18).powi(2)).exp()).round_ties_even().min(235.0) as u32;
        Rgba([(shade*u32::from(colour[0])/235) as u8,
              (shade*u32::from(colour[1])/235) as u8,
              (shade*u32::from(colour[2])/235) as u8,mask.get_pixel(x,y)[0]])
    });
    let middle=h/2;
    let body=imageops::crop_imm(&tap,0,middle,w,1).to_image();
    let mut head=RgbaImage::new(w,h);
    imageops::replace(&mut head,&imageops::crop_imm(&tap,0,middle,w,h-middle).to_image(),0,i64::from(h-middle));
    let mut tail=RgbaImage::new(w,h);
    imageops::replace(&mut tail,&imageops::flip_vertical(&imageops::crop_imm(&tap,0,0,w,middle).to_image()),0,i64::from(middle));
    let [tap,head,body,tail]=[tap,head,body,tail];
    let parts=[Arc::new(scale_note(&tap,percent)?),Arc::new(scale_note(&head,percent)?),Arc::new(scale_note(&body,percent)?),Arc::new(scale_note(&tail,percent)?)];
    Ok(Lane{parts,animations:std::array::from_fn(|_|Vec::new())})
}
