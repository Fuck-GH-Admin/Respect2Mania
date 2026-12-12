//! Device-independent reference practice audio and callback clock.
use crate::practice::{practice_audio,PracticeChart,SAMPLE_RATE};

const MAX_ACTIVE_HITS:usize=128;
pub struct PracticeMixer{
    track:Vec<i16>,
    hit:Vec<i16>,
    offset:usize,
    active:Vec<usize>,
}
#[derive(Clone,Copy,Debug)]
pub struct BlockPosition{pub offset:usize,pub frames:usize}
impl PracticeMixer{
    pub fn new(chart:&PracticeChart)->Self{
        let(track,hit)=practice_audio(chart);Self{track,hit,offset:0,active:Vec::with_capacity(MAX_ACTIVE_HITS)}
    }
    pub fn from_pcm(track:Vec<i16>,hit:Vec<i16>)->Self{
        Self{track,hit,offset:0,active:Vec::with_capacity(MAX_ACTIVE_HITS)}
    }
    pub fn queue_hit(&mut self)->bool{
        if self.hit.is_empty()||self.active.len()>=MAX_ACTIVE_HITS{return false;}
        self.active.push(0);true
    }
    /// Fill a mono PCM callback buffer. No allocation on the normal callback path.
    pub fn render(&mut self,output:&mut[i16])->BlockPosition{
        let frames=output.len();let offset=self.offset;
        output.fill(0);
        if let Some(track)=self.track.get(offset..){
            let n=frames.min(track.len());output[..n].copy_from_slice(&track[..n]);
        }
        for cursor in &mut self.active{
            if let Some(hit)=self.hit.get(*cursor..){
                for (sample,value) in output.iter_mut().zip(hit){
                    let scaled=(f64::from(*value)*0.55)as i32;
                    *sample=(i32::from(*sample)+scaled).clamp(i16::MIN as i32,i16::MAX as i32)as i16;
                }
            }
            *cursor=cursor.saturating_add(frames);
        }
        self.active.retain(|cursor|*cursor<self.hit.len());
        self.offset=self.offset.saturating_add(frames);
        BlockPosition{offset,frames}
    }
    pub fn offset(&self)->usize{self.offset}
    pub fn active_hits(&self)->usize{self.active.len()}
}
#[derive(Default)]
pub struct AudioClock{last_ms:f64,latest:Option<(BlockPosition,f64)>}
impl AudioClock{
    pub fn observe(&mut self,block:BlockPosition,callback_ms:f64){
        if callback_ms.is_finite(){self.latest=Some((block,callback_ms));}
    }
    /// Estimate heard position from the most recent requested block, matching the Python baseline.
    /// A device-specific latency calibration is still required in real-machine tests.
    pub fn time(&mut self,now_ms:f64)->f64{self.time_at_rate(now_ms,SAMPLE_RATE as u32)}
    pub fn time_at_rate(&mut self,now_ms:f64,rate:u32)->f64{
        if rate==0{return self.last_ms;}
        let Some((block,callback))=self.latest else{return self.last_ms};
        if !now_ms.is_finite(){return self.last_ms;}
        let block_ms=block.frames as f64*1000.0/f64::from(rate);
        let offset_ms=block.offset as f64*1000.0/f64::from(rate);
        let estimate=offset_ms+(now_ms-callback).min(block_ms)-block_ms;
        self.last_ms=self.last_ms.max(estimate);
        self.last_ms
    }
}
