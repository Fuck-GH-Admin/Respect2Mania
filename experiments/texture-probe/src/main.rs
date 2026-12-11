//! Independent bounded decoder adapter and known-color checks.
//! Does not parse Unity object metadata; does not ship with the root binary.
#[derive(Clone, Copy, Debug)]
enum Format { Bc1, Bc3, Bc7, Astc4x4 }

fn decode_rgba(format:Format, data:&[u8],width:usize,height:usize)->Result<Vec<u8>,String>{
    if width==0||height==0||width>8192||height>8192{return Err("invalid dimensions".into());}
    let count=width.checked_mul(height).ok_or("pixel count overflow")?;
    if count>16_777_216{return Err("pixel limit exceeded".into());}
    let block_bytes=match format{Format::Bc1=>8,_=>16};
    let expected=width.div_ceil(4).checked_mul(height.div_ceil(4)).and_then(|n|n.checked_mul(block_bytes)).ok_or("block size overflow")?;
    if data.len()!=expected{return Err(format!("expected {expected} bytes, got {}",data.len()));}
    let mut pixels=vec![0u32;count];
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||match format{
        Format::Bc1=>texture2ddecoder::decode_bc1(data,width,height,&mut pixels),
        Format::Bc3=>texture2ddecoder::decode_bc3(data,width,height,&mut pixels),
        Format::Bc7=>texture2ddecoder::decode_bc7(data,width,height,&mut pixels),
        Format::Astc4x4=>texture2ddecoder::decode_astc_4_4(data,width,height,&mut pixels),
    })).map_err(|_|"texture decoder panicked")?;
    result.map_err(|e|e.to_owned())?;
    let mut rgba=Vec::with_capacity(count*4);
    for pixel in pixels{let [b,g,r,a]=pixel.to_le_bytes();rgba.extend_from_slice(&[r,g,b,a]);}
    Ok(rgba)
}

fn put_bits(out:&mut[u8;16],position:&mut usize,value:u32,bits:usize){
    for i in 0..bits{out[*position/8]|=(((value>>i)&1)as u8)<<(*position%8);*position+=1;}
}
// BC7 mode 6: constant endpoints R=255 G=B=1 A=255, index zero.
fn bc7_red()->[u8;16]{
    let mut block=[0;16];let mut p=0;
    put_bits(&mut block,&mut p,64,7);
    for component in [127,0,0,127]{put_bits(&mut block,&mut p,component,7);put_bits(&mut block,&mut p,component,7);}
    put_bits(&mut block,&mut p,1,1);put_bits(&mut block,&mut p,1,1);
    block
}
// ASTC LDR void-extent block, RGBA16 normalized red/green/blue/alpha.
fn astc_color()->[u8;16]{
    let mut block=[0xff;16];block[0]=0xfc;block[1]=0xfd;
    for (i,byte) in [255u8,0,0,128].into_iter().enumerate(){block[8+2*i]=byte;block[9+2*i]=byte;}
    block
}
fn check()->Result<(),String>{
    let bc1=[0x00,0xf8,0,0,0,0,0,0];
    let mut bc3=[0;16];bc3[0]=128;bc3[1]=0;bc3[8..].copy_from_slice(&bc1);
    let bc7=bc7_red();let astc=astc_color();
    for (format,data,expected) in [
        (Format::Bc1,&bc1[..],[255,0,0,255]),
        (Format::Bc3,&bc3[..],[255,0,0,128]),
        (Format::Bc7,&bc7[..],[255,1,1,255]),
        (Format::Astc4x4,&astc[..],[255,0,0,128]),
    ]{
        for (width,height) in [(4,4),(3,2)]{
            let pixels=decode_rgba(format,data,width,height)?;
            if pixels.len()!=width*height*4||!pixels.chunks_exact(4).all(|p|p==expected){
                return Err(format!("{format:?} {width}x{height}: expected {expected:?}, got {:?}",pixels.get(..4)));
            }
        }
        if decode_rgba(format,&data[..data.len()-1],4,4).is_ok(){return Err("truncated block accepted".into());}
        println!("{format:?}: RGBA {:?}, 4x4 and cropped 3x2 OK; short input rejected",expected);
    }
    if decode_rgba(Format::Bc1,&[],0,4).is_ok()||decode_rgba(Format::Bc1,&[],8192,8192).is_ok(){return Err("size limits not enforced".into());}
    Ok(())
}
fn main()->std::process::ExitCode{
    match check(){Ok(())=>std::process::ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");std::process::ExitCode::FAILURE}}
}
#[test]
fn known_colors_and_bounds(){check().unwrap();}
