use image::{Rgba,RgbaImage};
use respect2mania::{gear::Affine,scene_render::*};
use std::sync::Arc;
fn bounds(w:f64,h:f64)->Bounds{Bounds{left:0.,bottom:0.,right:w,top:h}}
fn layer(image:RgbaImage,rect:Bounds)->Layer{
    Layer{image:Arc::new(image),matrix:Affine::IDENTITY,rect,order:0,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None}
}
fn draw(layer:Layer)->Draw{Draw{layer,mask:None}}
#[test]
fn authored_world_coordinates_and_rotation(){
    let view=Viewport{bounds:bounds(4.,4.),width:4,height:4};
    let mut l=layer(RgbaImage::from_fn(2,2,|x,y|Rgba([x as u8*100,y as u8*100,10,255])),bounds(2.,2.));
    l.matrix=Affine([1.,0.,0.,1.,1.,1.]);
    let image=render(view,&[draw(l.clone())]).unwrap();
    assert_eq!(image.get_pixel(1,1).0,[0,0,10,255]);assert_eq!(image.get_pixel(2,2).0,[100,100,10,255]);assert_eq!(image.get_pixel(0,0)[3],0);
    l.matrix=Affine([0.,-1.,1.,0.,3.,1.]);
    let image=render(view,&[draw(l)]).unwrap();
    assert_eq!(image.get_pixel(1,1).0,[100,0,10,255]);assert_eq!(image.get_pixel(2,2).0,[0,100,10,255]);
}
#[test]
fn alpha_mask_clip_and_additive(){
    let view=Viewport{bounds:bounds(2.,2.),width:2,height:2};
    let back=layer(RgbaImage::from_pixel(2,2,Rgba([0,0,255,255])),bounds(2.,2.));
    let mut front=layer(RgbaImage::from_pixel(2,2,Rgba([255,0,0,255])),bounds(2.,2.));
    front.order=1;front.colour[3]=128;
    let mask=Arc::new(RgbaImage::from_fn(2,2,|x,_|Rgba([0,0,0,if x==0{255}else{0}])));
    let image=render(view,&[Draw{layer:front.clone(),mask:Some(Mask{image:mask.clone(),inverse:false})},draw(back.clone())]).unwrap();
    assert_eq!(image.get_pixel(0,0).0,[128,0,127,255]);assert_eq!(image.get_pixel(1,0).0,[0,0,255,255]);
    front.blend=Blend::Add;front.clip_bottom=Some(1.);
    let image=render(view,&[draw(back),Draw{layer:front,mask:Some(Mask{image:mask.clone(),inverse:true})}]).unwrap();
    assert_eq!(image.get_pixel(1,0).0,[128,0,255,255]);assert_eq!(image.get_pixel(1,1).0,[0,0,255,255]);
}
#[test]
fn nine_slice_and_premultiplied_sampling(){
    let img=RgbaImage::from_fn(3,1,|x,_|Rgba([match x{0=>255,1=>100,_=>0},0,0,255]));
    let mut l=layer(img,bounds(5.,1.));l.slice=Some(Slice{border:[1.,0.,1.,0.],units:1.});
    let result=render(Viewport{bounds:bounds(5.,1.),width:5,height:1},&[draw(l)]).unwrap();
    assert_eq!(result.get_pixel(0,0)[0],255);assert_eq!(result.get_pixel(2,0)[0],100);assert_eq!(result.get_pixel(4,0)[0],0);
    let img=RgbaImage::from_fn(2,1,|x,_|if x==0{Rgba([255,0,0,255])}else{Rgba([0,255,0,0])});
    let l=layer(img,bounds(1.,1.));
    let pixel=render(Viewport{bounds:bounds(1.,1.),width:1,height:1},&[draw(l)]).unwrap();
    assert_eq!(pixel.get_pixel(0,0).0,[255,0,0,128]);
}
