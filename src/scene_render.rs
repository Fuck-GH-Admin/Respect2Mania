//! Small CPU Sprite compositor for legacy skin baking and source artwork.
//! World coordinates are Unity's X-right/Y-up; RGBA output is top-down.
use crate::gear::Affine;
use image::{Rgba,RgbaImage};
use std::{io,sync::Arc};
const MAX_PIXELS:u64=16_777_216;
const MAX_WORK:u64=268_435_456;
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,s)}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Bounds{pub left:f64,pub bottom:f64,pub right:f64,pub top:f64}
impl Bounds{
    pub fn width(self)->f64{self.right-self.left}
    pub fn height(self)->f64{self.top-self.bottom}
    pub fn valid(self)->bool{
        [self.left,self.right,self.top,self.bottom].iter().all(|n|n.is_finite()&&n.abs()<=1e7)&&self.width()>0.0&&self.height()>0.0
    }
    pub fn union(self,b:Self)->Self{
        Self{left:self.left.min(b.left),bottom:self.bottom.min(b.bottom),right:self.right.max(b.right),top:self.top.max(b.top)}
    }
    pub fn transformed(self,m:Affine)->Self{
        let pts=[m.point([self.left,self.bottom]),m.point([self.left,self.top]),m.point([self.right,self.bottom]),m.point([self.right,self.top])];
        Self{left:pts.iter().map(|p|p[0]).fold(f64::INFINITY,f64::min),bottom:pts.iter().map(|p|p[1]).fold(f64::INFINITY,f64::min),
            right:pts.iter().map(|p|p[0]).fold(f64::NEG_INFINITY,f64::max),top:pts.iter().map(|p|p[1]).fold(f64::NEG_INFINITY,f64::max)}
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Blend{Over,Add}
#[derive(Clone,Copy,Debug)]
pub struct Slice{pub border:[f64;4],pub units:f64}
#[derive(Clone,Debug)]
pub struct Layer{
    pub image:Arc<RgbaImage>,
    pub matrix:Affine,
    pub rect:Bounds,
    pub order:i32,
    pub colour:[u8;4],
    pub blend:Blend,
    pub slice:Option<Slice>,
    pub clip_bottom:Option<f64>,
}
impl Layer{
    pub fn bounds(&self)->Bounds{self.rect.transformed(self.matrix)}
}
#[derive(Clone,Debug)]
pub struct Mask{pub image:Arc<RgbaImage>,pub inverse:bool}
#[derive(Clone,Debug)]
pub struct Draw{pub layer:Layer,pub mask:Option<Mask>}
#[derive(Clone,Copy,Debug)]
pub struct Viewport{pub bounds:Bounds,pub width:u32,pub height:u32}
impl Viewport{
    fn validate(self)->io::Result<()>{
        if !self.bounds.valid()||self.width==0||self.height==0||self.width>8192||self.height>8192||u64::from(self.width)*u64::from(self.height)>MAX_PIXELS{
            return Err(invalid("Invalid compositor viewport"));
        }
        Ok(())
    }
    fn world(self,x:u32,y:u32)->[f64;2]{
        [self.bounds.left+(x as f64+0.5)*self.bounds.width()/f64::from(self.width),
         self.bounds.top-(y as f64+0.5)*self.bounds.height()/f64::from(self.height)]
    }
    fn window(self,world:Bounds)->[u32;4]{
        let x=|value:f64|((value-self.bounds.left)/self.bounds.width()*f64::from(self.width));
        let y=|value:f64|((self.bounds.top-value)/self.bounds.height()*f64::from(self.height));
        [x(world.left).floor().clamp(0.0,self.width as f64)as u32,y(world.top).floor().clamp(0.0,self.height as f64)as u32,
         x(world.right).ceil().clamp(0.0,self.width as f64)as u32,y(world.bottom).ceil().clamp(0.0,self.height as f64)as u32]
    }
}
fn inverse(m:Affine)->Option<Affine>{
    let [a,b,c,d,x,y]=m.0;let det=a*d-b*c;
    if !det.is_finite()||det.abs()<1e-12{return None;}
    let (a,b,c,d)=(d/det,-b/det,-c/det,a/det);
    Some(Affine([a,b,c,d,-a*x-b*y,-c*x-d*y]))
}
fn axis(p:f64,extent:f64,source:f64,before:f64,after:f64,units:f64)->f64{
    let before=before.max(0.0).min(source);let after=after.max(0.0).min(source-before);
    let fixed=(before+after)/units;
    let shrink=if fixed>0.0{(extent/fixed).min(1.0)}else{1.0};
    let left=before/units*shrink;let right=extent-after/units*shrink;
    if p<left&&left>0.0{p/left*before}
    else if p>=right&&extent>right{source-after+(p-right)/(extent-right)*after}
    else if right>left{before+(p-left)/(right-left)*(source-before-after)}
    else{before}
}
fn sample(img:&RgbaImage,x:f64,y:f64)->[f64;4]{
    // Coordinates are in source pixel-edge space; sample premultiplied to avoid
    // coloured fringes from RGB under transparent alpha.
    let x=(x-0.5).clamp(0.0,(img.width()-1)as f64);
    let y=(y-0.5).clamp(0.0,(img.height()-1)as f64);
    let (x0,y0)=(x.floor()as u32,y.floor()as u32);
    let(x1,y1)=((x0+1).min(img.width()-1),(y0+1).min(img.height()-1));
    let (fx,fy)=(x-f64::from(x0),y-f64::from(y0));
    let mut result=[0.0;4];
    for (px,py,w) in [(x0,y0,(1.0-fx)*(1.0-fy)),(x1,y0,fx*(1.0-fy)),(x0,y1,(1.0-fx)*fy),(x1,y1,fx*fy)]{
        let p=img.get_pixel(px,py);let alpha=f64::from(p[3])/255.0;
        for i in 0..3{result[i]+=f64::from(p[i])/255.0*alpha*w;}
        result[3]+=alpha*w;
    }
    result
}
fn blend(dst:&mut Rgba<u8>,src:[f64;4],mode:Blend){
    let a=f64::from(dst[3])/255.0;
    let mut old=[0.0;4];
    for i in 0..3{old[i]=f64::from(dst[i])/255.0*a;}old[3]=a;
    let mut out=[0.0;4];
    match mode{
        Blend::Over=>for i in 0..4{out[i]=src[i]+old[i]*(1.0-src[3]);},
        Blend::Add=>for i in 0..4{out[i]=(src[i]+old[i]).min(1.0);},
    }
    let a=out[3].clamp(0.0,1.0);
    if a==0.0{*dst=Rgba([0;4]);return;}
    *dst=Rgba(std::array::from_fn(|i|{
        let value=if i==3{a}else{(out[i]/a).clamp(0.0,1.0)};
        (value*255.0).round_ties_even()as u8
    }));
}
fn validate_layer(layer:&Layer)->io::Result<()>{
    if !layer.rect.valid()||layer.matrix.0.iter().any(|v|!v.is_finite())||layer.image.width()==0||layer.image.height()==0||
        layer.clip_bottom.is_some_and(|v|!v.is_finite()){
        return Err(invalid("Invalid source Sprite layer"));
    }
    if let Some(slice)=layer.slice{
        if !slice.units.is_finite()||slice.units<=0.0||slice.border.iter().any(|b|!b.is_finite()||*b<0.0){
            return Err(invalid("Invalid Sprite nine-slice"));
        }
    }
    Ok(())
}
pub fn render(view:Viewport,draws:&[Draw])->io::Result<RgbaImage>{
    view.validate()?;
    if draws.len()>10_000{return Err(invalid("Compositor layer budget exceeded"));}
    let mut order=(0..draws.len()).collect::<Vec<_>>();order.sort_by_key(|&i|draws[i].layer.order);
    let mut canvas=RgbaImage::new(view.width,view.height);let mut work=0u64;
    for index in order{
        let draw=&draws[index];let layer=&draw.layer;validate_layer(layer)?;
        if layer.colour[3]==0{continue;}
        if let Some(mask)=&draw.mask{
            if mask.image.dimensions()!=canvas.dimensions(){return Err(invalid("Viewport mask size mismatch"));}
        }
        let Some(inv)=inverse(layer.matrix)else{continue;}; // zero-scale transform is invisible
        let bounds=layer.bounds();
        if !bounds.valid(){continue;}
        let [x0,y0,x1,y1]=view.window(bounds);
        work=work.checked_add(u64::from(x1.saturating_sub(x0))*u64::from(y1.saturating_sub(y0))).filter(|n|*n<=MAX_WORK).ok_or_else(||invalid("Compositor raster work budget exceeded"))?;
        let source=layer.image.as_ref();let rect=layer.rect;
        for y in y0..y1{for x in x0..x1{
            let world=view.world(x,y);
            if layer.clip_bottom.is_some_and(|bottom|world[1]<bottom){continue;}
            let [u,v]=inv.point(world);
            if u<rect.left||u>=rect.right||v<rect.bottom||v>=rect.top{continue;}
            let (local_x,local_y)=(u-rect.left,rect.top-v);
            let (sx,sy)=if let Some(slice)=layer.slice{
                let [left,bottom,right,top]=slice.border;
                (axis(local_x,rect.width(),source.width()as f64,left,right,slice.units),
                 axis(local_y,rect.height(),source.height()as f64,top,bottom,slice.units))
            }else{(local_x/rect.width()*source.width()as f64,local_y/rect.height()*source.height()as f64)};
            let mut src=sample(source,sx,sy);
            let mask=draw.mask.as_ref().map_or(1.0,|mask|{
                let alpha=f64::from(mask.image.get_pixel(x,y)[3])/255.0;
                if mask.inverse{1.0-alpha}else{alpha}
            });
            let alpha=f64::from(layer.colour[3])/255.0*mask;
            for i in 0..3{src[i]*=f64::from(layer.colour[i])/255.0*alpha;}
            src[3]*=alpha;
            blend(canvas.get_pixel_mut(x,y),src,layer.blend);
        }}
    }
    Ok(canvas)
}
