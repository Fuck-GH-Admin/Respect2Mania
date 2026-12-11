//! Original DJMAX note artwork processing independent of the Unity metadata adapter.
use crate::{layout::source_lanes,note_design::{Colour,Lane,NoteDesign,transform_lane}};
use image::{imageops::{self,FilterType},RgbaImage};
use std::{collections::{BTreeMap,HashMap,HashSet},io,sync::Arc};

pub type SourceLanes=BTreeMap<usize,Vec<Arc<Lane>>>;
fn invalid(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,message)}
pub fn resized(image:&RgbaImage,max_size:u32)->io::Result<RgbaImage>{
    let (w,h)=image.dimensions();
    if w==0||h==0||max_size==0{return Err(invalid("Empty image or resize limit"));}
    if w.max(h)<=max_size{return Ok(image.clone());}
    let scale=f64::from(max_size)/f64::from(w.max(h));
    let width=(f64::from(w)*scale).round_ties_even().max(1.0)as u32;
    let height=(f64::from(h)*scale).round_ties_even().max(1.0)as u32;
    Ok(imageops::resize(image,width,height,FilterType::Lanczos3))
}
fn alpha_span(image:&RgbaImage,row:u32)->Option<(u32,u32)>{
    let mut first=None;let mut last=0;
    for x in 0..image.width(){if image.get_pixel(x,row)[3]>=128{first.get_or_insert(x);last=x+1;}}
    first.map(|start|(start,last))
}
pub fn align_hold_cap(cap:&RgbaImage,body:&RgbaImage,seam_row:u32)->io::Result<RgbaImage>{
    if cap.width()==0||cap.height()==0||body.width()==0||seam_row>=body.height(){return Err(invalid("Invalid hold seam"));}
    let seam=alpha_span(body,seam_row);let middle=alpha_span(cap,cap.height()/2);
    let expand=seam.is_some_and(|(left,right)|middle.is_none_or(|(a,b)|left.saturating_add(1)<a||right>b.saturating_add(1)));
    if !expand{return Ok(cap.clone());}
    let height=cap.height().checked_mul(2).ok_or_else(||invalid("Hold cap size overflow"))?;
    let mut out=RgbaImage::new(cap.width(),height);
    imageops::replace(&mut out,cap,0,i64::from(cap.height()));Ok(out)
}
/// Original sprite rectangle size and left/bottom/right/top border are in source pixels.
/// The supplied sprite is the restored, unpacked RGBA image, top-down.
pub fn hold_parts(sprite:&RgbaImage,tap:&RgbaImage,rect:[f64;2],border:[f64;4])->io::Result<[RgbaImage;3]>{
    if rect.iter().any(|n|!n.is_finite()||*n<=0.0)||border.iter().any(|n|!n.is_finite()||*n<0.0)||tap.width()==0||tap.height()==0{
        return Err(invalid("Invalid original sprite rectangle/border"));
    }
    let image=resized(sprite,512)?;let(w,h)=image.dimensions();
    let scale=f64::from(h)/rect[1].max(1.0);
    let top=(border[3]*scale).round_ties_even().clamp(0.0,f64::from(h-1))as u32;
    let bottom=(border[1]*scale).round_ties_even().clamp(0.0,f64::from(h-top-1))as u32;
    if top!=0||bottom!=0{
        let body=imageops::crop_imm(&image,0,top,w,h-top-bottom).to_image();
        let aspect=f64::from(w)/f64::from(h);
        if top>0&&bottom>0&&border[0]+border[2]>=rect[0]*0.7&&(0.7..=1.35).contains(&aspect){
            let margin=(f64::from(w)*0.30).round_ties_even()as u32;
            let mut ribbon=RgbaImage::new(body.width(),body.height());
            if w>margin*2{
                let centre=imageops::crop_imm(&body,margin,0,w-margin*2,body.height()).to_image();
                imageops::replace(&mut ribbon,&centre,i64::from(margin),0);
            }
            let tail=imageops::flip_vertical(&image);
            return Ok([image,ribbon,tail]);
        }
        let head=if bottom>0{
            let cap=imageops::crop_imm(&image,0,h-bottom,w,bottom).to_image();
            align_hold_cap(&cap,&body,body.height()-1)?
        }else{tap.clone()};
        let tail=if top>0{
            let cap=imageops::flip_vertical(&imageops::crop_imm(&image,0,0,w,top).to_image());
            align_hold_cap(&cap,&body,0)?
        }else{RgbaImage::new(16,16)};
        Ok([head,body,tail])
    }else{
        let middle=h/2;
        let height=(h/5).max(1).min(h-middle);
        let body=imageops::crop_imm(&image,0,middle,w,height).to_image();
        let body=if body.pixels().all(|p|p[3]==0){image}else{body};
        Ok([tap.clone(),body,tap.clone()])
    }
}
/// Resample animation to the legacy reference cycle while preserving every source frame.
pub fn note_sequence(frames:&[Arc<RgbaImage>],fallback:&Arc<RgbaImage>,body:bool)->io::Result<Vec<Arc<RgbaImage>>>{
    if frames.is_empty(){return Ok(vec![]);}
    if frames.len()>10000||fallback.width()==0||fallback.height()==0||frames.iter().any(|f|f.width()==0||f.height()==0){
        return Err(invalid("Invalid animation frames"));
    }
    let normalized=frames.iter().map(|img|if img.dimensions()==fallback.dimensions(){img.clone()}else{
        Arc::new(imageops::resize(img.as_ref(),fallback.width(),fallback.height(),FilterType::Lanczos3))
    }).collect::<Vec<_>>();
    if frames[1..].iter().all(|img|img.as_ref()==frames[0].as_ref()){
        return if normalized[0].as_ref()==fallback.as_ref(){Ok(vec![])}else{Ok(vec![normalized[0].clone()])};
    }
    let body_count=frames.len().max(33);
    let count=if body{body_count}else{(body_count as f64*30.0*60.0/1000.0).round_ties_even()as usize};
    Ok((0..count).map(|i|normalized[i*normalized.len()/count].clone()).collect())
}
pub fn prepare_original_notes(sources:&SourceLanes,modes:&[usize],design:&NoteDesign,djmax_8k_lr:bool)->io::Result<SourceLanes>{
    design.validate()?;
    if modes.is_empty()||modes.iter().collect::<HashSet<_>>().len()!=modes.len(){return Err(invalid("Empty or duplicate mode list"));}
    let mut result=SourceLanes::new();
    let mut cache=HashMap::<(*const Lane,Option<Colour>),Arc<Lane>>::new();
    for &mode in modes{
        let mapped=source_lanes(mode,djmax_8k_lr).ok_or_else(||invalid("Unsupported key count"))?;
        let tracks=design.for_mode(mode)?;
        let mut lanes=Vec::with_capacity(mode);
        for ((source_mode,index),track) in mapped.into_iter().zip(tracks){
            let source=sources.get(&source_mode).and_then(|lanes|lanes.get(index)).ok_or_else(||invalid("Required original lane is missing"))?;
            let colour=track.note_colour;
            if colour.is_none()&&design.scale==100{lanes.push(source.clone());continue;}
            let key=(Arc::as_ptr(source),colour);
            if let Some(lane)=cache.get(&key){lanes.push(lane.clone());}
            else{
                let lane=Arc::new(transform_lane(source,colour,design.scale)?);
                cache.insert(key,lane.clone());lanes.push(lane);
            }
        }
        result.insert(mode,lanes);
    }
    Ok(result)
}
