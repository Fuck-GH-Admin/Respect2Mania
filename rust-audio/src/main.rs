use respect2mania::practice::practice_chart;
use respect2mania_audio::Playback;
use std::{process::ExitCode,time::{Duration,Instant}};

fn run()->Result<(),String>{
    let args=std::env::args().skip(1).collect::<Vec<_>>();
    if args.as_slice()==["--version"]{
        println!("Respect2Mania miniaudio playback-only probe");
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
