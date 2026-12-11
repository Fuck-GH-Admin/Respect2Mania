//! Native playback-only device. All media decoding stays outside this backend.
use respect2mania::{audio_mix::{AudioClock,BlockPosition,PracticeMixer},practice::PracticeChart};
use std::{ffi::{c_int,c_void},ptr::NonNull,sync::{Arc,atomic::{AtomicBool,AtomicU64,Ordering}},time::Instant};

const MAX_HITS:u64=128;
const MAX_CALLBACK_FRAMES:usize=1_048_576;

unsafe extern "C"{
    fn r2m_audio_open(out:*mut *mut c_void,callback:unsafe extern "C" fn(*mut c_void,*mut i16,usize),user:*mut c_void,null_probe:c_int)->c_int;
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
struct CallbackState{mixer:PracticeMixer,shared:Arc<Shared>}

// SAFETY: the C device owns access to this state until close returns; no other thread
// dereferences it. Its audio buffer is mono signed-16 PCM for the declared frame count.
unsafe extern "C" fn callback(user:*mut c_void,output:*mut i16,frames:usize){
    if user.is_null()||output.is_null(){return;}
    let state=unsafe{&mut *user.cast::<CallbackState>()};
    if frames>MAX_CALLBACK_FRAMES{
        state.shared.fault.store(true,Ordering::Release);
        return;
    }
    let buffer=unsafe{std::slice::from_raw_parts_mut(output,frames)};
    if state.shared.fault.load(Ordering::Acquire){buffer.fill(0);return;}
    let timestamp=state.shared.elapsed_us();
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        let hits=state.shared.queued_hits.swap(0,Ordering::AcqRel).min(MAX_HITS);
        for _ in 0..hits{state.mixer.queue_hit();}
        state.mixer.render(buffer)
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
}
impl Playback{
    pub fn practice(chart:&PracticeChart)->Result<Self,String>{Self::open(PracticeMixer::new(chart),false)}
    pub fn from_pcm(samples:Vec<i16>)->Result<Self,String>{Self::open(PracticeMixer::from_pcm(samples,vec![]),false)}
    #[cfg(feature="null-probe")]
    pub fn test_null(chart:&PracticeChart)->Result<Self,String>{Self::open(PracticeMixer::new(chart),true)}
    fn open(mixer:PracticeMixer,null_probe:bool)->Result<Self,String>{
        let shared=Arc::new(Shared::new());
        let state=NonNull::new(Box::into_raw(Box::new(CallbackState{mixer,shared:shared.clone()}))).expect("Box pointer");
        let mut device=std::ptr::null_mut();
        let result=unsafe{r2m_audio_open(&mut device,callback,state.as_ptr().cast(),null_probe as c_int)};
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
        Ok(Self{device,state,shared,clock:AudioClock::default()})
    }
    pub fn queue_hit(&self)->bool{
        self.shared.queued_hits.fetch_update(Ordering::AcqRel,Ordering::Acquire,|n|(n<MAX_HITS).then_some(n+1)).is_ok()
    }
    pub fn callbacks(&self)->u64{self.shared.callbacks.load(Ordering::Acquire)}
    pub fn time_ms(&mut self)->Result<f64,String>{
        if self.shared.fault.load(Ordering::Acquire)||unsafe{r2m_audio_is_started(self.device.as_ptr())}==0{
            return Err("Audio device stopped or callback failed".into());
        }
        if let Some((block,callback_ms))=self.shared.snapshot(){self.clock.observe(block,callback_ms);}
        Ok(self.clock.time(self.shared.elapsed_us() as f64/1000.0))
    }
}
impl Drop for Playback{
    fn drop(&mut self){
        // Stop and join all C-side callback activity before freeing user data.
        unsafe{r2m_audio_close(self.device.as_ptr());drop(Box::from_raw(self.state.as_ptr()));}
    }
}
