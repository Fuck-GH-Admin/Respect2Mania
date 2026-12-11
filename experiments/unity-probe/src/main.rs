//! Isolated candidate probe; not production code or a full texture-size measurement.
use std::path::Path;
use std::process::ExitCode;
use unityrs::env::{EnvOptions, Environment};

fn run()->Result<(),String>{
    let args=std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len()==1&&args[0]=="--version"{
        println!("Respect2Mania UnityRS 1.0.0 object-reader probe; texture decode not exercised");
        return Ok(());
    }
    let expect=args.first().is_some_and(|a|a=="--expect-fixture");
    let paths=if expect{&args[1..]}else{&args[..]};
    if paths.is_empty(){return Err("Usage: respect2mania-unity-probe [--expect-fixture] <asset or bundle> ...".into());}
    for path in paths{
        let env=Environment::new(EnvOptions::unitypy());
        env.load_path(Path::new(path)).map_err(|e|format!("Load failed: {e:?}"))?;
        let mut count=0usize;let mut matched=false;
        for item in env.objects(){
            let object=item.map_err(|e|format!("Object enumeration failed: {e:?}"))?;
            let id=object.path_id();let class=object.class_id();
            println!("path_id={id} class_id={class}");
            matched|=id.to_string()=="42"&&class.to_string()=="49";
            count+=1;
        }
        println!("objects={count}");
        if expect&&(!matched||count!=1){return Err("Synthetic TextAsset object metadata did not match".into());}
    }
    Ok(())
}
fn main()->ExitCode{
    match run(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}}
}
