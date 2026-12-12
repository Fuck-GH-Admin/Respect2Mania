use respect2mania::practice::practice_chart;
use respect2mania_audio::Playback;
use std::{process::ExitCode,time::{Duration,Instant}};

fn run()->Result<(),String>{
    let args=std::env::args().skip(1).collect::<Vec<_>>();
    if args.as_slice()==["--version"]{
        println!("Respect2Mania miniaudio playback-only probe");
        return Ok(());
    }
    if args.first().is_some_and(|s|matches!(s.as_str(),"--decode-probe"|"--null-clip-probe")){
        if args.len()!=2{return Err("Specify synthetic Ogg fixture path".into());}
        let data=std::fs::read(&args[1]).map_err(|e|e.to_string())?;
        let clip=respect2mania_audio::decode_vorbis(&data)?;
        if clip.channels()!=2||clip.sample_rate()!=8000||!(1900..=2100).contains(&clip.frames()){
            return Err(format!("Unexpected synthetic clip: {} channels, {} Hz, {} frames",clip.channels(),clip.sample_rate(),clip.frames()));
        }
        if !clip.samples().chunks_exact(2).any(|s|(i32::from(s[0])-i32::from(s[1])).abs()>1000){
            return Err("Distinct stereo channels were not decoded".into());
        }
        println!("PASS Ogg Vorbis stereo decode: {} Hz, {} frames",clip.sample_rate(),clip.frames());
        if args[0]=="--null-clip-probe"{
            #[cfg(feature="null-probe")]
            {
                let mut playback=Playback::test_null_clip(clip)?;
                let start=Instant::now();let mut time=0.0;
                while start.elapsed()<Duration::from_secs(2){
                    time=playback.time_ms()?;
                    if time>=playback.duration_ms().unwrap(){break;}
                    std::thread::sleep(Duration::from_millis(10));
                }
                if time<playback.duration_ms().unwrap()||playback.callbacks()<2||playback.queue_hit(){
                    return Err("Stereo clip callback/clock did not complete".into());
                }
                println!("PASS stereo null playback callback clock: {:.1} ms, {} callbacks",time,playback.callbacks());
            }
            #[cfg(not(feature="null-probe"))]
            return Err("Null clip probe requires the explicit test feature".into());
        }
        return Ok(());
    }
    let chart=practice_chart(4).map_err(|e|e.to_string())?;
    let mut audio=match args.as_slice(){
        [arg] if arg=="--probe"=>Playback::practice(&chart)?,
        #[cfg(feature="null-probe")]
        [arg] if arg=="--null-probe"=>Playback::test_null(&chart)?,
        _=>return Err("Usage: respect2mania-audio --version | --probe (audible synthetic audio) | --null-probe (test builds only)".into()),
    };
    let start=Instant::now();
    let mut last=0.0;
    let mut hit=false;
    while start.elapsed()<Duration::from_millis(1000){
        let time=audio.time_ms()?;
        if time<last{return Err("Audio clock regressed".into());}
        last=time;
        if time>300.0&&!hit{audio.queue_hit();hit=true;}
        std::thread::sleep(Duration::from_millis(10));
    }
    if last<100.0||audio.callbacks()<2||!hit{return Err("Device did not produce a progressing PCM callback".into());}
    println!("PASS callbacks={} clock_ms={last:.1} null_probe={}",audio.callbacks(),args[0]=="--null-probe");
    Ok(())
}
fn main()->ExitCode{match run(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}}}
