//! Pixel geometry shared by exported sprites and native preview rendering.
//! Packed atlas enum interpretation belongs to the Unity metadata adapter, not here.
use image::{imageops,RgbaImage};
use std::io;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BottomRect{pub x:u32,pub y:u32,pub width:u32,pub height:u32}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum UnpackTransform{Identity,FlipX,FlipY,Rotate180,RotateClockwise90,RotateCounterclockwise90}
#[derive(Clone,Debug)]
pub struct SpriteImage{
    pub image:RgbaImage,
    pub pivot:[f64;2],
    pub pixels_per_unit:f64,
    /// Left, bottom, right, top, in original sprite pixels.
    pub border:[f64;4],
}
fn invalid(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,message)}
pub fn crop_bottom_rect(image:&RgbaImage,rect:BottomRect)->io::Result<RgbaImage>{
    if rect.width==0||rect.height==0{return Err(invalid("Empty sprite rectangle"));}
    let right=rect.x.checked_add(rect.width).ok_or_else(||invalid("Sprite rectangle overflow"))?;
    let top=rect.y.checked_add(rect.height).ok_or_else(||invalid("Sprite rectangle overflow"))?;
    if right>image.width()||top>image.height(){return Err(invalid("Sprite rectangle outside atlas"));}
    Ok(imageops::crop_imm(image,rect.x,image.height()-top,rect.width,rect.height).to_image())
}
pub fn unpack_image(image:RgbaImage,transform:UnpackTransform)->RgbaImage{
    match transform{
        UnpackTransform::Identity=>image,UnpackTransform::FlipX=>imageops::flip_horizontal(&image),
        UnpackTransform::FlipY=>imageops::flip_vertical(&image),UnpackTransform::Rotate180=>imageops::rotate180(&image),
        UnpackTransform::RotateClockwise90=>imageops::rotate90(&image),
        UnpackTransform::RotateCounterclockwise90=>imageops::rotate270(&image),
    }
}
/// Restore a trimmed sprite on its authored transparent canvas.
/// Offset uses Unity's lower-left coordinate system after unpacking.
pub fn restore_canvas(image:&RgbaImage,canvas:[u32;2],offset:[i64;2])->io::Result<RgbaImage>{
    let [w,h]=canvas;
    if w==0||h==0||u64::from(w)*u64::from(h)>16_777_216{return Err(invalid("Sprite canvas outside pixel budget"));}
    let x=offset[0];
    let y=i64::from(h).checked_sub(i64::from(image.height())).and_then(|n|n.checked_sub(offset[1])).ok_or_else(||invalid("Sprite offset overflow"))?;
    // Atlas trims may legitimately clip at canvas edges. Avoid arithmetic overflow in overlay.
    if x.abs_diff(0)>1_000_000_000||y.abs_diff(0)>1_000_000_000{return Err(invalid("Sprite offset outside limit"));}
    let mut restored=RgbaImage::new(w,h);
    imageops::overlay(&mut restored,image,x,y);
    Ok(restored)
}
impl SpriteImage{
    pub fn new(image:RgbaImage,pivot:[f64;2],pixels_per_unit:f64,border:[f64;4])->io::Result<Self>{
        if image.width()==0||image.height()==0||!pixels_per_unit.is_finite()||pixels_per_unit<=0.0||
            pivot.iter().chain(border.iter()).any(|v|!v.is_finite()){
            return Err(invalid("Invalid sprite geometry"));
        }
        Ok(Self{image,pivot,pixels_per_unit,border})
    }
    pub fn flip(&mut self,x:bool,y:bool){
        if x{
            imageops::flip_horizontal_in_place(&mut self.image);
            self.pivot[0]=1.0-self.pivot[0];self.border.swap(0,2);
        }
        if y{
            imageops::flip_vertical_in_place(&mut self.image);
            self.pivot[1]=1.0-self.pivot[1];self.border.swap(1,3);
        }
    }
}
