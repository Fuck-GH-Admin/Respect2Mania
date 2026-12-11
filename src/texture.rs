//! Unity texture mip0 decoding into top-down, unpremultiplied RGBA8.
//! Explicit format whitelist: no generic import/export or compression encoder.
use image::{imageops, RgbaImage};
use std::io;

const MAX_DIMENSION:usize=8192;
const MAX_PIXELS:usize=16_777_216;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Format{
    Alpha8,Rgb24,Rgba32,Argb32,Bgra32,Rgb565,Argb4444,Rgba4444,Bc1,Bc3,Bc7,AstcLdr(usize),
}
fn invalid(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,message)}
impl Format{
    pub fn from_unity(id:i32)->Option<Self>{
        Some(match id{
            1=>Self::Alpha8,2=>Self::Argb4444,3=>Self::Rgb24,4=>Self::Rgba32,5=>Self::Argb32,
            7=>Self::Rgb565,10=>Self::Bc1,12=>Self::Bc3,13=>Self::Rgba4444,14=>Self::Bgra32,25=>Self::Bc7,
            48..=53=>Self::AstcLdr([4,5,6,8,10,12][(id-48)as usize]),
            54..=59=>Self::AstcLdr([4,5,6,8,10,12][(id-54)as usize]),
            _=>return None,
        })
    }
    fn layout(self)->io::Result<(usize,usize)>{
        Ok(match self{
            Self::Alpha8=>(1,1),Self::Rgb24=>(1,3),
            Self::Rgba32|Self::Argb32|Self::Bgra32=>(1,4),
            Self::Rgb565|Self::Argb4444|Self::Rgba4444=>(1,2),
            Self::Bc1=>(4,8),Self::Bc3|Self::Bc7=>(4,16),
            Self::AstcLdr(n) if matches!(n,4|5|6|8|10|12)=>(n,16),
            Self::AstcLdr(_)=>return Err(invalid("Unsupported ASTC footprint")),
        })
    }
}
fn dimensions(width:usize,height:usize)->io::Result<usize>{
    if width==0||height==0||width>MAX_DIMENSION||height>MAX_DIMENSION{return Err(invalid("Texture dimensions outside limit"));}
    width.checked_mul(height).filter(|n|*n<=MAX_PIXELS).ok_or_else(||invalid("Texture pixel budget exceeded"))
}
pub fn mip0_size(format:Format,width:usize,height:usize)->io::Result<usize>{
    dimensions(width,height)?;
    let (block,bytes)=format.layout()?;
    width.div_ceil(block).checked_mul(height.div_ceil(block)).and_then(|n|n.checked_mul(bytes)).ok_or_else(||invalid("Texture byte size overflow"))
}
fn expand(value:u16,max:u16)->u8{((value as u32*255+max as u32/2)/max as u32)as u8}

/// Decode exactly the first mip; subsequent mip bytes are ignored deliberately.
pub fn decode_mip0(format:Format,width:usize,height:usize,data:&[u8],bottom_up:bool)->io::Result<RgbaImage>{
    let count=dimensions(width,height)?;
    let size=mip0_size(format,width,height)?;
    let data=data.get(..size).ok_or_else(||invalid("Truncated texture mip0"))?;
    let (block,stride)=format.layout()?;
    let mut output=Vec::with_capacity(count*4);
    if block==1{
        for pixel in data.chunks_exact(stride){
            let rgba=match format{
                Format::Alpha8=>[255,255,255,pixel[0]],
                Format::Rgb24=>[pixel[0],pixel[1],pixel[2],255],
                Format::Rgba32=>[pixel[0],pixel[1],pixel[2],pixel[3]],
                Format::Argb32=>[pixel[1],pixel[2],pixel[3],pixel[0]],
                Format::Bgra32=>[pixel[2],pixel[1],pixel[0],pixel[3]],
                Format::Rgb565=>{let v=u16::from_le_bytes([pixel[0],pixel[1]]);
                    [expand(v>>11,31),expand((v>>5)&63,63),expand(v&31,31),255]},
                Format::Argb4444=>{let v=u16::from_le_bytes([pixel[0],pixel[1]]);
                    [expand((v>>8)&15,15),expand((v>>4)&15,15),expand(v&15,15),expand(v>>12,15)]},
                Format::Rgba4444=>{let v=u16::from_le_bytes([pixel[0],pixel[1]]);
                    [expand(v>>12,15),expand((v>>8)&15,15),expand((v>>4)&15,15),expand(v&15,15)]},
                _=>return Err(invalid("Invalid raw texture format")),
            };
            output.extend_from_slice(&rgba);
        }
    }else{
        let mut decoded=vec![0u32;count];
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||match format{
            Format::Bc1=>texture2ddecoder::decode_bc1(data,width,height,&mut decoded),
            Format::Bc3=>texture2ddecoder::decode_bc3(data,width,height,&mut decoded),
            Format::Bc7=>texture2ddecoder::decode_bc7(data,width,height,&mut decoded),
            Format::AstcLdr(n)=>texture2ddecoder::decode_astc(data,width,height,n,n,&mut decoded),
            _=>Err("Invalid compressed texture format"),
        })).map_err(|_|invalid("Texture decoder panicked"))?;
        result.map_err(invalid)?;
        for pixel in decoded{
            let [b,g,r,a]=pixel.to_le_bytes();output.extend_from_slice(&[r,g,b,a]);
        }
    }
    let mut image=RgbaImage::from_raw(width as u32,height as u32,output).ok_or_else(||invalid("Invalid decoded texture dimensions"))?;
    if bottom_up{imageops::flip_vertical_in_place(&mut image);}
    Ok(image)
}
pub fn decode_unity(id:i32,width:usize,height:usize,data:&[u8])->io::Result<RgbaImage>{
    let format=Format::from_unity(id).ok_or_else(||invalid(&format!("Unsupported Unity texture format {id}")))?;
    decode_mip0(format,width,height,data,true)
}
