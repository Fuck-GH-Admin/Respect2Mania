//! Bounded, memory-only Vorbis I decode from the pinned miniaudio extras source.
use std::{ffi::{c_int,c_void},ptr::NonNull};
const MAX_INPUT:usize=64*1024*1024;
pub(crate) const MAX_SAMPLES:usize=32*1024*1024; // 64 MiB signed PCM
unsafe extern "C"{
    fn r2m_vorbis_open(data:*const u8,size:c_int,channels:*mut u32,rate:*mut u32,error:*mut c_int)->*mut c_void;
    fn r2m_vorbis_read(handle:*mut c_void,channels:c_int,pcm:*mut i16,samples:c_int)->c_int;
    fn r2m_vorbis_close(handle:*mut c_void);
}
#[derive(Debug)]
pub struct DecodedClip{samples:Vec<i16>,channels:u32,rate:u32}
impl DecodedClip{
    pub fn new(samples:Vec<i16>,channels:u32,rate:u32)->Result<Self,String>{
        if !matches!(channels,1|2)||!(8000..=192000).contains(&rate)||samples.is_empty()||
            samples.len()>MAX_SAMPLES||samples.len()%channels as usize!=0{return Err("Invalid mono/stereo PCM clip or sample budget".into());}
        Ok(Self{samples,channels,rate})
    }
    pub fn channels(&self)->u32{self.channels}
    pub fn sample_rate(&self)->u32{self.rate}
    pub fn frames(&self)->usize{self.samples.len()/self.channels as usize}
    pub fn duration_ms(&self)->f64{self.frames()as f64*1000.0/f64::from(self.rate)}
    pub fn samples(&self)->&[i16]{&self.samples}
    pub fn into_samples(self)->Vec<i16>{self.samples}
}
struct Decoder(NonNull<c_void>);
impl Drop for Decoder{fn drop(&mut self){unsafe{r2m_vorbis_close(self.0.as_ptr());}}}
pub fn decode_vorbis(data:&[u8])->Result<DecodedClip,String>{
    if !data.starts_with(b"OggS")||data.len()>MAX_INPUT{return Err("Invalid or oversized Ogg input".into());}
    let(mut channels,mut rate,mut error)=(0,0,0);
    // Decoder owns a borrowed memory view only until this function returns.
    let handle=unsafe{r2m_vorbis_open(data.as_ptr(),data.len()as c_int,&mut channels,&mut rate,&mut error)};
    let decoder=Decoder(NonNull::new(handle).ok_or_else(||format!("Ogg Vorbis open failed ({error})"))?);
    if !matches!(channels,1|2)||!(8000..=192000).contains(&rate){return Err("Unsupported Vorbis channel count or rate".into());}
    let mut output=Vec::new();let mut buffer=[0i16;8192];
    loop{
        let frames=unsafe{r2m_vorbis_read(decoder.0.as_ptr(),channels as c_int,buffer.as_mut_ptr(),buffer.len()as c_int)};
        if frames<0{return Err(format!("Ogg Vorbis decode failed ({frames})"));}
        if frames==0{break;}
        let count=(frames as usize).checked_mul(channels as usize).filter(|n|*n<=buffer.len()).ok_or("Invalid Vorbis frame count")?;
        if output.len().checked_add(count).is_none_or(|n|n>MAX_SAMPLES){return Err("Decoded Ogg exceeds PCM budget".into());}
        output.extend_from_slice(&buffer[..count]);
    }
    DecodedClip::new(output,channels,rate)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn invalid_stream_and_pcm_are_rejected(){
        assert!(decode_vorbis(b"OggS\xff\x80").is_err());
        assert!(decode_vorbis(b"RIFF").is_err());
        assert!(DecodedClip::new(vec![0,1,2],2,44100).is_err());
        let clip=DecodedClip::new(vec![0,1,2,3],2,8000).unwrap();
        assert_eq!(clip.frames(),2);assert_eq!(clip.duration_ms(),0.25);
    }
}
