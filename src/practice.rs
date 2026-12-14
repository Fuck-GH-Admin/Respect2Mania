//! osu!mania practice chart, scroll clock, input state and synthetic audio.
use crate::osk::publish_new;
use std::collections::{BTreeMap,BTreeSet};
use std::io::{self,Seek,Write};
use std::path::{Path,PathBuf};
use std::f64::consts::PI;
use zip::{write::SimpleFileOptions,CompressionMethod,ZipWriter};
pub const SAMPLE_RATE:usize=44100;
pub const TITLE:&str="Respect2Mania Skin Check";
pub const DEFAULT_SPEED:f64=8.0;
pub const HIT_WINDOWS:[f64;6]=[19.5,49.5,82.5,112.5,136.5,173.5];
pub const RESULT_ASSETS:[&str;6]=["300g","300","200","100","50","0"];
pub const MISS:usize=5;
pub const RELEASE_LENIENCE:f64=1.5;
const KEY_LABELS:[&[&str];10]=[
    &["Space"],&["F","J"],&["F","Space","J"],&["D","F","J","K"],
    &["D","F","Space","J","K"],&["S","D","F","J","K","L"],
    &["S","D","F","Space","J","K","L"],&["A","S","D","F","J","K","L",";"],
    &["A","S","D","F","Space","J","K","L",";"],&["A","S","D","F","V","N","J","K","L",";"],
];
pub fn key_labels(keys:usize)->Option<&'static[&'static str]>{keys.checked_sub(1).and_then(|i|KEY_LABELS.get(i).copied())}
pub fn scroll_time(speed:f64)->f64{11485.0/speed}
pub fn hit_result(offset:f64)->Option<usize>{HIT_WINDOWS.iter().position(|limit|offset.abs()<=*limit)}

pub fn health_after_judgement(health: f64, result: usize, hold: bool) -> f64 {
    let miss_damage = if hold { -0.0225 } else { -0.045 };
    let change = [0.003, 0.0025, 0.002, 0.0, -0.0096, miss_damage];
    (health + change[result]).clamp(0.0, 1.0)
}

fn invalid(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,message)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ManiaNote{pub lane:usize,pub start:i32,pub end:Option<i32>}
#[derive(Clone,Debug)]
pub struct PracticeChart{
    pub keys:usize,pub notes:Vec<ManiaNote>,pub velocities:Vec<(i32,f64)>,pub duration:i32,
    distances:Vec<f64>,
}
impl PracticeChart{
    pub fn distance_at(&self,time:f64)->f64{
        let i=self.velocities.partition_point(|(t,_)|f64::from(*t)<=time).saturating_sub(1);
        let(start,velocity)=self.velocities[i];self.distances[i]+(time-f64::from(start))*velocity
    }
    pub fn y_at(&self,event_time:f64,time:f64,hit_position:f64,speed:f64)->f64{
        hit_position-(self.distance_at(event_time)-self.distance_at(time))*402.0/scroll_time(speed)
    }
    pub fn osu(&self)->String{
        let mut lines=vec!["osu file format v14".to_owned(),"".into(),"[General]".into(),"AudioFilename: check.wav".into(),"Mode: 3".into(),"".into(),
            "[Metadata]".into(),format!("Title:{TITLE}"),"Artist:Respect2Mania".into(),"Creator:Respect2Mania".into(),format!("Version:{}K",self.keys),
            "".into(),"[Difficulty]".into(),"HPDrainRate:5".into(),format!("CircleSize:{}",self.keys),"OverallDifficulty:5".into(),
            "ApproachRate:5".into(),"SliderMultiplier:1".into(),"SliderTickRate:1".into(),"".into(),"[TimingPoints]".into(),"0,500,4,1,1,55,1,0".into()];
        for &(time,velocity) in &self.velocities[1..]{lines.push(format!("{time},{:.9},4,1,1,55,0,0",-100.0/velocity));}
        lines.extend(["".into(),"[HitObjects]".into()]);
        for note in &self.notes{
            let x=(2*note.lane+1)*256/self.keys;
            lines.push(match note.end{None=>format!("{x},192,{},1,0,1:1:1:55:normal-hitnormal.wav",note.start),
                Some(end)=>format!("{x},192,{},128,0,{end}:1:1:1:55:normal-hitnormal.wav",note.start)});
        }
        lines.join("\n")+"\n"
    }
}
pub fn practice_chart(keys:usize)->io::Result<PracticeChart>{
    if key_labels(keys).is_none(){return Err(invalid("Practice keys must be 1–10"));}
    let centre=(keys-1)/2;let inner_left=if keys==4{2}else{1.min(keys-1)};
    let tap=|lane,start|ManiaNote{lane,start,end:None};
    let hold=|lane,start,end|ManiaNote{lane,start,end:Some(end)};
    let mut notes=vec![tap(0,2000),tap(keys-1,2500),hold(centre,3000,5750),
        tap(0,3500),tap(keys-1,3500),tap(inner_left,4000),tap(keys.saturating_sub(2),4500),tap(0,5000),tap(keys-1,5500)];
    notes.extend((0..keys).map(|lane|tap(lane,6250+250*lane as i32)));
    notes.extend([hold(centre,8500,10750),hold(keys-1,9000,10250),tap(0,9500),tap(0,10500),tap(keys-1,11250),tap(0,11250),tap(centre,12000)]);
    notes.sort_by_key(|n|(n.start,n.lane));
    let mut available=vec![0;keys];
    notes.retain(|n|{if n.start<=available[n.lane]{false}else{available[n.lane]=n.end.unwrap_or(n.start);true}});
    let velocities=vec![(0,1.0),(4000,0.5),(5000,1.5),(6500,1.0),(9000,0.75),(11000,1.0)];
    let mut distances=vec![0.0];
    for pair in velocities.windows(2){let total=distances.last().copied().unwrap()+f64::from(pair[1].0-pair[0].0)*pair[0].1;distances.push(total);}
    Ok(PracticeChart{keys,notes,velocities,duration:13250,distances})
}
fn pulse(frequency:f64,length:usize,gain:f64)->Vec<i16>{
    (0..length).map(|i|(gain*(-5.0*i as f64/length as f64).exp()*(2.0*PI*frequency*i as f64/SAMPLE_RATE as f64).sin()) as i16).collect()
}
pub fn practice_audio(chart:&PracticeChart)->(Vec<i16>,Vec<i16>){
    let frames=chart.duration as usize*SAMPLE_RATE/1000;
    let beat=pulse(92.0,SAMPLE_RATE/6,8250.0);
    let accent=pulse(155.0,SAMPLE_RATE/7,10500.0);
    let offbeat=pulse(1400.0,SAMPLE_RATE/24,1700.0);
    let mut track=vec![0;frames];
    for time in (0..chart.duration as usize).step_by(250){
        let sound=if time%2000==0{&accent}else if time%500==0{&beat}else{&offbeat};
        let position=time*SAMPLE_RATE/1000;let count=sound.len().min(frames-position);
        track[position..position+count].copy_from_slice(&sound[..count]);
    }
    (track,pulse(1000.0,SAMPLE_RATE/28,8300.0))
}
pub fn wave_bytes(samples:&[i16])->io::Result<Vec<u8>>{
    let bytes=samples.len().checked_mul(2).and_then(|n|u32::try_from(n).ok()).filter(|n|*n<=u32::MAX-36).ok_or_else(||invalid("WAV size exceeded"))?;
    let mut out=Vec::with_capacity(bytes as usize+44);
    out.extend(b"RIFF");out.extend((bytes+36).to_le_bytes());out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());out.extend(1u16.to_le_bytes());out.extend(1u16.to_le_bytes());
    out.extend((SAMPLE_RATE as u32).to_le_bytes());out.extend((SAMPLE_RATE as u32*2).to_le_bytes());
    out.extend(2u16.to_le_bytes());out.extend(16u16.to_le_bytes());out.extend(b"data");out.extend(bytes.to_le_bytes());
    for sample in samples{out.extend(sample.to_le_bytes());}Ok(out)
}
pub fn write_practice_archive<W:Write+Seek>(chart:&PracticeChart,stream:W)->io::Result<W>{
    let mut zip=ZipWriter::new(stream);let options=SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let(track,hit)=practice_audio(chart);
    for (name,bytes) in [(format!("{TITLE} [{}K].osu",chart.keys),chart.osu().into_bytes()),
        ("check.wav".into(),wave_bytes(&track)?),("normal-hitnormal.wav".into(),wave_bytes(&hit)?)]{
        zip.start_file(name,options).map_err(io::Error::other)?;zip.write_all(&bytes)?;
    }
    zip.finish().map_err(io::Error::other)
}
pub fn write_practice_chart(chart:&PracticeChart,path:&Path)->io::Result<PathBuf>{
    let path=path.with_extension("osz");publish_new(&path,|file|write_practice_archive(chart,file))?;Ok(path)
}
#[derive(Clone,Debug)]
pub struct PracticeNote{
    pub note:ManiaNote,pub head:Option<usize>,pub holding_since:Option<f64>,pub missed_at:Option<f64>,pub completion:Option<f64>,
}
impl PracticeNote{
    pub fn pinned(&self)->bool{self.head.is_some_and(|h|h!=MISS)&&self.missed_at.is_none()}
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct PracticeHit{pub lane:usize,pub time:f64,pub offset:Option<f64>,pub result:usize}
pub struct PracticeState{
    pub chart:PracticeChart,pub notes:Vec<PracticeNote>,pub time:f64,pub pressed:BTreeSet<usize>,
    pub released:BTreeMap<usize,f64>,pub explosions:BTreeMap<usize,f64>,pub hold_lights:BTreeMap<usize,(f64,Option<f64>)>,
    pub last_hit:Option<PracticeHit>,pub combo:usize,pub combo_at:f64,pub combo_before_break:usize,pub health:f64,
}
impl PracticeState{
    pub fn new(chart:PracticeChart)->Self{
        let notes=chart.notes.iter().map(|&note|PracticeNote{note,head:None,holding_since:None,missed_at:None,completion:None}).collect();
        Self{chart,notes,time:0.0,pressed:BTreeSet::new(),released:BTreeMap::new(),explosions:BTreeMap::new(),hold_lights:BTreeMap::new(),
            last_hit:None,combo:0,combo_at:0.0,combo_before_break:0,health:1.0}
    }
    fn judge(&mut self,lane:usize,result:usize,when:f64,offset:Option<f64>,hold:bool)->bool{
        self.last_hit=Some(PracticeHit{lane,time:when,offset,result});
        if result==MISS{self.break_combo(when);}
        else{self.combo+=1;self.combo_at=when;self.combo_before_break=0;self.explosions.insert(lane,when);}
        self.health=health_after_judgement(self.health,result,hold);result!=MISS
    }
    fn break_combo(&mut self, when: f64) {
        if self.combo > 0 {
            self.combo_before_break = self.combo;
            self.combo = 0;
            self.combo_at = when;
        }
    }
    pub fn advance(&mut self,time:f64){
        if !time.is_finite(){return;}self.time=self.time.max(time);
        let mut pending=vec![];let late=HIT_WINDOWS[MISS-1];
        for (index,state) in self.notes.iter().enumerate(){
            let note=state.note;
            if state.head.is_none()&&self.time>f64::from(note.start)+late{pending.push((f64::from(note.start)+late,note.lane,false,index));}
            if let Some(end)=note.end{
                let when=f64::from(end)+late*RELEASE_LENIENCE;
                if state.completion.is_none()&&self.time>when{pending.push((when,note.lane,true,index));}
            }
        }
        pending.sort_by(|a,b|a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        for (when,lane,tail,index) in pending{
            self.judge(lane,MISS,when,None,self.notes[index].note.end.is_some());
            let state=&mut self.notes[index];
            if tail{
                state.completion=Some(when);
                if let Some(since)=state.holding_since.take(){self.hold_lights.insert(lane,(since,Some(when)));}
            }else{
                state.head=Some(MISS);
                if state.note.end.is_none(){state.completion=Some(when);}
            }
            if state.missed_at.is_none(){state.missed_at=Some(when);}
        }
    }
    pub fn press(&mut self,lane:usize,time:f64)->bool{
        self.advance(time);
        if lane>=self.chart.keys||!self.pressed.insert(lane){return false;}
        self.released.remove(&lane);
        for state in &mut self.notes{
            let note=state.note;
            if note.lane!=lane||state.completion.is_some(){continue;}
            let offset=self.time-f64::from(note.start);
            if note.end.is_some_and(|end|offset>=-HIT_WINDOWS[MISS]&&self.time<=f64::from(end)+HIT_WINDOWS[MISS-1]){
                state.holding_since=Some(self.time);self.hold_lights.insert(lane,(self.time,None));
            }
            if state.head.is_some(){continue;}
            let Some(result)=hit_result(offset)else{return false};
            state.head=Some(result);
            if result==MISS{state.missed_at=Some(self.time);}
            if note.end.is_none(){state.completion=Some(self.time);}
            return self.judge(lane,result,self.time,Some(offset),note.end.is_some());
        }
        false
    }
    pub fn release(&mut self,lane:usize,time:f64)->bool{
        self.advance(time);
        if !self.pressed.remove(&lane){return false;}
        self.released.insert(lane,self.time);
        for state in &mut self.notes{
            if state.note.lane!=lane{continue;}
            let Some(since)=state.holding_since.take()else{continue};
            self.hold_lights.insert(lane,(since,Some(self.time)));
            let offset=self.time-f64::from(state.note.end.expect("holding note has tail"));
            let Some(mut result)=hit_result(offset/RELEASE_LENIENCE)else{
                if state.missed_at.is_none(){
                    state.missed_at=Some(self.time);
                    self.break_combo(self.time);
                }
                return false;
            };
            if state.missed_at.is_some(){result=result.max(MISS-1);}
            state.completion=Some(self.time);
            if result==MISS&&state.missed_at.is_none(){state.missed_at=Some(self.time);}
            return self.judge(lane,result,self.time,Some(offset),true);
        }
        false
    }
}
