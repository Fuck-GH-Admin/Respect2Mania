//! Sample Unity's serialized scalar curves. Vector curves use one scalar per axis.
use std::collections::BTreeMap;
#[derive(Clone,Copy,Debug)]
pub struct Keyframe{
    pub time:f64,pub value:f64,pub in_slope:f64,pub out_slope:f64,
    pub in_weight:f64,pub out_weight:f64,pub weighted_mode:u8,
}
impl Keyframe{
    pub fn unweighted(time:f64,value:f64,in_slope:f64,out_slope:f64)->Self{
        Self{time,value,in_slope,out_slope,in_weight:1.0/3.0,out_weight:1.0/3.0,weighted_mode:0}
    }
}
pub fn bezier(t:f64,a:f64,b:f64,c:f64,d:f64)->f64{
    let i=1.0-t;i.powi(3)*a+3.0*i.powi(2)*t*b+3.0*i*t.powi(2)*c+t.powi(3)*d
}
fn interpolate(left:Keyframe,right:Keyframe,mut t:f64,interval:f64)->f64{
    if !left.out_slope.is_finite()||!right.in_slope.is_finite(){return left.value;}
    let wo=if left.weighted_mode&2!=0{left.out_weight}else{1.0/3.0};
    let wi=if right.weighted_mode&1!=0{right.in_weight}else{1.0/3.0};
    if wo!=1.0/3.0||wi!=1.0/3.0{
        let(mut low,mut high)=(0.0,1.0);
        for _ in 0..24{
            let middle=(low+high)/2.0;
            if bezier(middle,0.0,wo,1.0-wi,1.0)<t{low=middle;}else{high=middle;}
        }
        t=(low+high)/2.0;
    }
    bezier(t,left.value,left.value+left.out_slope*interval*wo,right.value-right.in_slope*interval*wi,right.value)
}
pub fn sample(keys:&[Keyframe],time:f64,step:bool)->Option<f64>{
    if keys.is_empty()||!time.is_finite()||keys.iter().any(|k|!k.time.is_finite()||!k.value.is_finite())||
        keys.windows(2).any(|pair|pair[0].time>pair[1].time){return None;}
    let index=keys.partition_point(|k|k.time<=time);
    if index==0{return Some(keys[0].value);}
    let left=keys[index-1];
    if step||index==keys.len()||time==left.time{return Some(left.value);}
    let right=keys[index];let interval=right.time-left.time;
    Some(interpolate(left,right,(time-left.time)/interval,interval))
}
#[derive(Clone,Debug)]
pub struct VisualTween{
    pub position:[f64;2],pub scale:[f64;2],pub alpha:f64,pub rgb:[f64;3],
    pub speed:f64,pub duration:f64,pub curves:BTreeMap<String,Vec<Keyframe>>,
}
impl VisualTween{
    fn elapsed(&self,time:f64)->f64{(time*self.speed).min(self.duration)}
    fn value(&self,field:&str,default:f64,time:f64)->f64{
        self.curves.get(field).and_then(|keys|sample(keys,self.elapsed(time),false)).unwrap_or(default)
    }
    pub fn opacity(&self,time:f64)->f64{self.value("m_colorA",self.alpha,time).clamp(0.0,1.0)}
    pub fn pose(&self,time:f64)->[f64;5]{
        [self.value("m_positionX",self.position[0],time),self.value("m_positionY",self.position[1],time),
         self.value("m_scaleX",self.scale[0],time),self.value("m_scaleY",self.scale[1],time),self.opacity(time)]
    }
    pub fn tint(&self,time:f64)->[u8;3]{
        std::array::from_fn(|i|(255.0*self.value(["m_colorR","m_colorG","m_colorB"][i],self.rgb[i],time).clamp(0.0,1.0)).round_ties_even() as u8)
    }
}
