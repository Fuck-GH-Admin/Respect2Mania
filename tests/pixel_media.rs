use image::{Rgba,RgbaImage};
use respect2mania::{texture::{decode_mip0,decode_unity,mip0_size,Format},sprite::*,audio_mix::*};
use std::io::Cursor;

#[test]
fn raw_pixel_channels_mips_and_orientation(){
    let data=[255,0,0,128,0,255,0,255,99,99,99,99];
    let image=decode_unity(4,1,2,&data).unwrap();
    assert_eq!(image.get_pixel(0,0).0,[0,255,0,255]);
    assert_eq!(image.get_pixel(0,1).0,[255,0,0,128]);
    for (format,data,expected) in [
        (Format::Alpha8,&[77][..],[255,255,255,77]),
        (Format::Rgb24,&[2,3,4][..],[2,3,4,255]),
        (Format::Argb32,&[77,2,3,4][..],[2,3,4,77]),
        (Format::Bgra32,&[4,3,2,77][..],[2,3,4,77]),
        (Format::Rgb565,&[0,0xf8][..],[255,0,0,255]),
        (Format::Argb4444,&[0x23,0xf1][..],[17,34,51,255]),
        (Format::Rgba4444,&[0x3f,0x12][..],[17,34,51,255]),
    ]{
        assert_eq!(decode_mip0(format,1,1,data,false).unwrap().get_pixel(0,0).0,expected);
        assert!(decode_mip0(format,1,1,&data[..data.len()-1],false).is_err());
    }
    assert!(decode_unity(999,1,1,&data).is_err());
    assert!(mip0_size(Format::Rgba32,8192,8192).is_err());
    assert!(mip0_size(Format::AstcLdr(7),4,4).is_err());
}
fn put_bits(out:&mut[u8;16],position:&mut usize,value:u32,bits:usize){
    for i in 0..bits{out[*position/8]|=(((value>>i)&1)as u8)<<(*position%8);*position+=1;}
}
#[test]
fn compressed_known_blocks(){
    let bc1=[0x00,0xf8,0,0,0,0,0,0];
    let mut bc3=[0;16];bc3[0]=128;bc3[8..].copy_from_slice(&bc1);
    let mut bc7=[0;16];let mut pos=0;put_bits(&mut bc7,&mut pos,64,7);
    for component in [127,0,0,127]{put_bits(&mut bc7,&mut pos,component,7);put_bits(&mut bc7,&mut pos,component,7);}
    put_bits(&mut bc7,&mut pos,1,1);put_bits(&mut bc7,&mut pos,1,1);
    let mut astc=[255;16];astc[0]=0xfc;astc[1]=0xfd;
    for(i,byte)in[255u8,0,0,128].into_iter().enumerate(){astc[8+2*i]=byte;astc[9+2*i]=byte;}
    for(format,data,expected)in[(Format::Bc1,&bc1[..],[255,0,0,255]),(Format::Bc3,&bc3[..],[255,0,0,128]),
        (Format::Bc7,&bc7[..],[255,1,1,255]),(Format::AstcLdr(4),&astc[..],[255,0,0,128])]{
        assert!(decode_mip0(format,3,2,data,false).unwrap().pixels().all(|p|p.0==expected));
        assert!(decode_mip0(format,3,2,&data[..data.len()-1],false).is_err());
    }
    for block in [5,6,8,10,12]{
        assert_eq!(mip0_size(Format::AstcLdr(block),block+1,block).unwrap(),32);
        assert!(decode_mip0(Format::AstcLdr(block),block,block,&astc,false).unwrap().pixels().all(|p|p.0==[255,0,0,128]));
    }
}
#[test]
fn sprite_geometry_and_flip(){
    let atlas=RgbaImage::from_fn(4,4,|x,y|Rgba([x as u8,y as u8,0,255]));
    let crop=crop_bottom_rect(&atlas,BottomRect{x:1,y:0,width:2,height:2}).unwrap();
    assert_eq!(crop.get_pixel(0,0).0,[1,2,0,255]);
    assert_eq!(crop.get_pixel(1,1).0,[2,3,0,255]);
    assert!(crop_bottom_rect(&atlas,BottomRect{x:4,y:0,width:1,height:1}).is_err());
    let rotated=unpack_image(crop.clone(),UnpackTransform::RotateClockwise90);
    assert_eq!(rotated.get_pixel(0,0),crop.get_pixel(0,1));
    let restored=restore_canvas(&crop,[5,5],[1,1]).unwrap();
    assert_eq!(restored.get_pixel(1,2),crop.get_pixel(0,0));assert_eq!(restored.get_pixel(0,0)[3],0);
    let mut sprite=SpriteImage::new(restored,[0.25,0.125],100.0,[1.0,2.0,3.0,4.0]).unwrap();
    sprite.flip(true,true);assert_eq!(sprite.pivot,[0.75,0.875]);assert_eq!(sprite.border,[3.0,4.0,1.0,2.0]);
}

#[test]
fn region_decode_keeps_atlas_orientation_across_compressed_block_edges() {
    use respect2mania::texture::decode_region;
    let bytes = [
        [0, 0xf8, 0, 0, 0, 0, 0, 0],
        [0xe0, 7, 0, 0, 0, 0, 0, 0],
        [0x1f, 0, 0, 0, 0, 0, 0, 0],
        [0xff, 0xff, 0, 0, 0, 0, 0, 0],
    ].concat();
    let full = decode_mip0(Format::Bc1, 7, 6, &bytes, true).unwrap();
    let rect = BottomRect { x: 3, y: 3, width: 4, height: 3 };
    let crop = decode_region(Format::Bc1, [7, 6], rect, &mut Cursor::new(&bytes), 0).unwrap();
    assert_eq!(crop, crop_bottom_rect(&full, rect).unwrap());
    assert!(decode_region(Format::Bc1, [7, 6], rect, &mut Cursor::new(&bytes[..31]), 0).is_err());
}
#[test]
fn pcm_mixing_and_clock(){
    let mut mix=PracticeMixer::from_pcm(vec![32000,-32000,100,200],vec![20000,-20000,1000]);
    assert!(mix.queue_hit());assert!(mix.queue_hit());
    let mut buffer=[0;2];let first=mix.render(&mut buffer);
    assert_eq!(buffer,[32767,-32768]);assert_eq!(first.offset,0);
    let second=mix.render(&mut buffer);
    assert_eq!(buffer,[1200,200]);assert_eq!(second.offset,2);assert_eq!(mix.active_hits(),0);
    mix.render(&mut buffer);assert_eq!(buffer,[0,0]);
    let mut clock=AudioClock::default();
    clock.observe(BlockPosition{offset:4410,frames:882},1000.0);
    assert_eq!(clock.time(1000.0),80.0);assert_eq!(clock.time(1010.0),90.0);assert_eq!(clock.time(1040.0),100.0);
    assert_eq!(clock.time(1010.0),100.0);
}
