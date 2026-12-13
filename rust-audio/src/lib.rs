//! Native playback device and restricted memory-only Ogg Vorbis decoder.
mod failure;
pub mod vorbis;
pub use failure::FailureSound;
pub use vorbis::{decode_vorbis,DecodedClip};
use respect2mania::{audio_mix::{AudioClock,BlockPosition,PracticeMixer},practice::PracticeChart};
use std::{ffi::{c_int,c_void},ptr::NonNull,sync::{Arc,atomic::{AtomicBool,AtomicU64,Ordering}},time::Instant};

const MAX_HITS:u64=128;
const MAX_CALLBACK_FRAMES:usize=1_048_576;

unsafe extern "C"{
    fn r2m_audio_open(out:*mut *mut c_void,callback:unsafe extern "C" fn(*mut c_void,*mut i16,usize),user:*mut c_void,null_probe:c_int,channels:u32,sample_rate:u32)->c_int;
    fn r2m_audio_start(audio:*mut c_void)->c_int;
    fn r2m_audio_close(audio:*mut c_void);
    fn r2m_audio_is_started(audio:*mut c_void)->c_int;
}
struct Shared{
    start:Instant,
    queued_hits:AtomicU64,
    sequence:AtomicU64,
    offset:AtomicU64,
    frames:AtomicU64,
    callback_us:AtomicU64,
    callbacks:AtomicU64,
    fault:AtomicBool,
}
impl Shared{
    fn new()->Self{
        Self{start:Instant::now(),queued_hits:0.into(),sequence:0.into(),offset:0.into(),frames:0.into(),
            callback_us:0.into(),callbacks:0.into(),fault:false.into()}
    }
    fn elapsed_us(&self)->u64{self.start.elapsed().as_micros().min(u64::MAX as u128) as u64}
    fn publish(&self,block:BlockPosition,us:u64){
        // One device callback producer; SeqCst keeps snapshots coherent.
        self.sequence.fetch_add(1,Ordering::SeqCst);
        self.offset.store(block.offset as u64,Ordering::SeqCst);
        self.frames.store(block.frames as u64,Ordering::SeqCst);
        self.callback_us.store(us,Ordering::SeqCst);
        self.sequence.fetch_add(1,Ordering::SeqCst);
        self.callbacks.fetch_add(1,Ordering::Relaxed);
    }
    fn snapshot(&self)->Option<(BlockPosition,f64)>{
        for _ in 0..16{
            let first=self.sequence.load(Ordering::SeqCst);
            if first==0{return None;}
            if first&1!=0{continue;}
            let offset=self.offset.load(Ordering::SeqCst);
            let frames=self.frames.load(Ordering::SeqCst);
            let us=self.callback_us.load(Ordering::SeqCst);
            if first==self.sequence.load(Ordering::SeqCst){
                return Some((BlockPosition{offset:offset as usize,frames:frames as usize},us as f64/1000.0));
            }
        }
        None
    }
}
enum Source{
    Practice(PracticeMixer),
    Clip{samples:Vec<i16>,channels:usize,offset:usize},
    Failure { sound: Arc<FailureSound>, offset: usize, end: usize },
}
impl Source{
    fn render(&mut self,output:&mut[i16],hits:u64)->BlockPosition{
        match self{
            Self::Practice(mixer)=>{
                for _ in 0..hits{mixer.queue_hit();}
                mixer.render(output)
            },
            Self::Clip{samples,channels,offset}=>{
                let frames=output.len()/ *channels;let start=*offset;
                output.fill(0);
                if let Some(data)=start.checked_mul(*channels).and_then(|i|samples.get(i..)){
                    let n=data.len().min(output.len());output[..n].copy_from_slice(&data[..n]);
                }
                *offset=offset.saturating_add(frames);
                BlockPosition{offset:start,frames}
            },
            Self::Failure { sound, offset, end } => {
                let start = *offset;
                let frames = output.len() / 2;
                let count = frames.min(end.saturating_sub(start));
                let (active, tail) = output.split_at_mut(count * 2);
                sound.mix_at(start, active);
                tail.fill(0);
                *offset = offset.saturating_add(frames);
                BlockPosition { offset: start, frames }
            }
        }
    }
}
struct CallbackState{source:Source,channels:usize,shared:Arc<Shared>}

// SAFETY: the C device owns access to this state until close returns; no other thread
// dereferences it. Its audio buffer is signed-16 interleaved PCM for the configured channels.
unsafe extern "C" fn callback(user:*mut c_void,output:*mut i16,frames:usize){
    if user.is_null()||output.is_null(){return;}
    let state=unsafe{&mut *user.cast::<CallbackState>()};
    if frames>MAX_CALLBACK_FRAMES{
        state.shared.fault.store(true,Ordering::Release);
        return;
    }
    let buffer=unsafe{std::slice::from_raw_parts_mut(output,frames*state.channels)};
    if state.shared.fault.load(Ordering::Acquire){buffer.fill(0);return;}
    let timestamp=state.shared.elapsed_us();
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        let hits=state.shared.queued_hits.swap(0,Ordering::AcqRel).min(MAX_HITS);
        state.source.render(buffer,hits)
    }));
    match result{
        Ok(block)=>state.shared.publish(block,timestamp),
        Err(_)=>{buffer.fill(0);state.shared.fault.store(true,Ordering::Release);}
    }
}

pub struct Playback{
    device:NonNull<c_void>,
    state:NonNull<CallbackState>,
    shared:Arc<Shared>,
    clock:AudioClock,
    rate:u32,
    duration_ms:Option<f64>,
    start_ms: f64,
}
impl Playback{
    pub fn practice(chart:&PracticeChart)->Result<Self,String>{Self::open(Source::Practice(PracticeMixer::new(chart)),false,1,44100,None)}
    pub fn from_pcm(samples:Vec<i16>)->Result<Self,String>{Self::clip(DecodedClip::new(samples,1,44100)?)}
    pub fn clip(clip:DecodedClip)->Result<Self,String>{Self::open_clip(clip,false)}
    pub fn failure(sound: Arc<FailureSound>, start_ms: f64, duration_ms: f64) -> Result<Self, String> {
        if !start_ms.is_finite() || !duration_ms.is_finite() || start_ms < 0.0 || start_ms >= duration_ms {
            return Err("Invalid failure audio start or duration".into());
        }
        let rate = failure::FAILURE_RATE;
        let frame = |milliseconds| (milliseconds * f64::from(rate) / 1000.0) as usize;
        let offset = frame(start_ms);
        let source = Source::Failure { sound, offset, end: frame(duration_ms) };
        let mut playback = Self::open(source, false, 2, rate, Some(duration_ms))?;
        playback.start_ms = offset as f64 * 1000.0 / f64::from(rate);
        Ok(playback)
    }
    pub fn loop_failure(sound: Arc<FailureSound>) -> Result<Self, String> {
        let source = Source::Failure { sound, offset: 0, end: usize::MAX };
        Self::open(source, false, 2, failure::FAILURE_RATE, None)
    }
    #[cfg(feature="null-probe")]
    pub fn test_null_clip(clip:DecodedClip)->Result<Self,String>{Self::open_clip(clip,true)}
    fn open_clip(clip:DecodedClip,null_probe:bool)->Result<Self,String>{
        let duration=clip.duration_ms();let channels=clip.channels();let rate=clip.sample_rate();
        Self::open(Source::Clip{samples:clip.into_samples(),channels:channels as usize,offset:0},null_probe,channels,rate,Some(duration))
    }
    pub fn duration_ms(&self)->Option<f64>{self.duration_ms}
    #[cfg(feature="null-probe")]
    pub fn test_null(chart:&PracticeChart)->Result<Self,String>{Self::open(Source::Practice(PracticeMixer::new(chart)),true,1,44100,None)}
    fn open(source:Source,null_probe:bool,channels:u32,rate:u32,duration_ms:Option<f64>)->Result<Self,String>{
        let shared=Arc::new(Shared::new());
        let state=NonNull::new(Box::into_raw(Box::new(CallbackState{source,channels:channels as usize,shared:shared.clone()}))).expect("Box pointer");
        let mut device=std::ptr::null_mut();
        let result=unsafe{r2m_audio_open(&mut device,callback,state.as_ptr().cast(),null_probe as c_int,channels,rate)};
        let Some(device)=NonNull::new(device) else{
            unsafe{drop(Box::from_raw(state.as_ptr()));}
            return Err(format!("Audio device initialization failed ({result})"));
        };
        if result!=0{
            unsafe{r2m_audio_close(device.as_ptr());drop(Box::from_raw(state.as_ptr()));}
            return Err(format!("Audio device initialization failed ({result})"));
        }
        let result=unsafe{r2m_audio_start(device.as_ptr())};
        if result!=0{
            unsafe{r2m_audio_close(device.as_ptr());drop(Box::from_raw(state.as_ptr()));}
            return Err(format!("Audio device start failed ({result})"));
        }
        Ok(Self{device,state,shared,clock:AudioClock::default(),rate,duration_ms,start_ms:0.0})
    }
    pub fn queue_hit(&self)->bool{
        if self.duration_ms.is_some(){return false;}
        self.shared.queued_hits.fetch_update(Ordering::AcqRel,Ordering::Acquire,|n|(n<MAX_HITS).then_some(n+1)).is_ok()
    }
    pub fn callbacks(&self)->u64{self.shared.callbacks.load(Ordering::Acquire)}
    pub fn time_ms(&mut self)->Result<f64,String>{
        if self.shared.fault.load(Ordering::Acquire)||unsafe{r2m_audio_is_started(self.device.as_ptr())}==0{
            return Err("Audio device stopped or callback failed".into());
        }
        if let Some((block,callback_ms))=self.shared.snapshot(){self.clock.observe(block,callback_ms);}
        Ok(self.clock.time_at_rate(self.shared.elapsed_us() as f64/1000.0,self.rate).max(self.start_ms))
    }
}
impl Drop for Playback{
    fn drop(&mut self){
        // Stop and join all C-side callback activity before freeing user data.
        unsafe{r2m_audio_close(self.device.as_ptr());drop(Box::from_raw(self.state.as_ptr()));}
    }
}
