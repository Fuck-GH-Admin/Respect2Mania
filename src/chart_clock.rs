//! DJMAX song clock and sustain hit ticks.
use std::io;
fn invalid(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,message)}
#[derive(Clone,Copy,Debug)]
pub struct TempoSegment{pub time:f64,pub tick:f64,pub rate:f64}
impl TempoSegment{
    fn project(self,time:f64)->f64{self.tick+(time-self.time)*self.rate}
    fn hold_step(self)->i64{(self.rate/9.0) as i64}
}
#[derive(Clone,Debug)]
pub struct ChartClock{segments:Vec<TempoSegment>,pub ticks_per_measure:u32}
impl ChartClock{
    pub fn new(tempos:&[(f64,f64)],ticks_per_measure:u32)->io::Result<Self>{
        if ticks_per_measure==0||tempos.is_empty(){return Err(invalid("A chart needs ticks and an initial tempo"));}
        let mut segments:Vec<TempoSegment>=Vec::new();
        for &(time,bpm) in tempos{
            if !time.is_finite()||!bpm.is_finite()||bpm<=0.0||
                segments.last().map_or(time!=0.0,|s|time<=s.time){
                return Err(invalid("Tempo changes must start at zero and increase, with positive BPMs"));
            }
            let tick=segments.last().map_or(0.0,|s|s.project(time));
            let rate=f64::from(ticks_per_measure)*bpm/240.0;
            if !tick.is_finite()||!rate.is_finite()||rate<=0.0{return Err(invalid("Invalid chart clock range"));}
            segments.push(TempoSegment{time,tick,rate});
        }
        Ok(Self{segments,ticks_per_measure})
    }
    pub fn segments(&self)->&[TempoSegment]{&self.segments}
    pub fn initial_rate(&self)->f64{self.segments[0].rate}
    pub fn segment_index(&self,time:f64)->usize{self.segments.partition_point(|s|s.time<=time).saturating_sub(1)}
    pub fn tick_at(&self,time:f64)->f64{self.segments[self.segment_index(time)].project(time)}
    pub fn time_at(&self,tick:f64)->f64{
        let i=self.segments.partition_point(|s|s.tick<=tick).saturating_sub(1);
        let s=self.segments[i];s.time+(tick-s.tick)/s.rate
    }
    pub fn sustain_times(&self,head:f64,tail:f64,cutoff:f64,finish:Option<f64>)->io::Result<Vec<f64>>{
        if [head,tail,cutoff].iter().any(|v|!v.is_finite())||finish.is_some_and(|v|!v.is_finite()){
            return Err(invalid("Nonfinite hold time"));
        }
        let start=self.tick_at(head)+0.5;let end=self.tick_at(tail)+0.5;
        if [start,end].iter().any(|v|!v.is_finite()||v.abs()>1e12){return Err(invalid("Hold tick range exceeded"));}
        let mut cursor=start as i64;
        let span=(end as i64-cursor).max(0);
        if span<=6{return Ok(vec![]);}
        let start_index=self.segment_index(head);
        let stop_index=self.segments.partition_point(|s|s.time<cutoff);
        let initial_step=self.segments[start_index].hold_step();
        let mut budget=if initial_step>0{span/initial_step}else{0};
        let mut sent=0;
        let mut result=Vec::new();
        for index in start_index..stop_index{
            let segment=self.segments[index];let step=segment.hold_step().max(1);
            budget=if segment.hold_step()>0{span/segment.hold_step()}else{0};
            if budget>100_000{return Err(invalid("Hold sample budget exceeded"));}
            let stop=if index+1==stop_index{cutoff}else{self.segments[index+1].time};
            let stop_tick=segment.project(stop);
            while sent<budget&&cursor.checked_add(step).is_some_and(|n|(n as f64)<stop_tick){
                cursor+=step;sent+=1;
                result.push(head.max(segment.time).max(segment.time+(cursor as f64-segment.tick)/segment.rate));
            }
        }
        if let Some(finish)=finish{
            if budget>100_000{return Err(invalid("Hold sample budget exceeded"));}
            let next_tick=(self.tick_at(tail.max(finish))+0.5) as i64;
            let time=self.time_at(next_tick.saturating_add(1) as f64);
            let remaining = (budget - sent).max(0) as usize;
            result.extend(std::iter::repeat(time).take(remaining));
        }
        Ok(result)
    }
}
