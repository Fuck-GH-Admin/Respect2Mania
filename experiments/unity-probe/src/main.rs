//! Isolated parser-only candidate, not production code.
use std::{fs,path::Path,process::ExitCode};
use unity_asset_binary::{asset::{SerializedFile,SerializedFileParser},bundle::parser::BundleParser};

fn inspect(asset:&SerializedFile)->(usize,bool){
    let mut matched=false;
    for object in &asset.objects{
        println!("path_id={} class_id={} size={}",object.path_id,object.type_id,object.byte_size);
        matched|=object.path_id==42&&object.type_id==49&&object.byte_size==16;
    }
    (asset.objects.len(),matched)
}
fn run()->Result<(),String>{
    let args=std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len()==1&&args[0]=="--version"{
        println!("Respect2Mania unity-asset-binary 0.2.0 parser-only probe");
        return Ok(());
    }
    let expect=args.first().is_some_and(|a|a=="--expect-fixture");
    let paths=if expect{&args[1..]}else{&args[..]};
    if paths.is_empty(){return Err("Usage: respect2mania-unity-probe [--expect-fixture] <asset or bundle> ...".into());}
    for path in paths{
        let path=Path::new(path);
        let data=fs::read(path).map_err(|e|format!("Read failed: {e}"))?;
        let (count,matched)=if data.starts_with(b"UnityFS\0"){
            let bundle=BundleParser::from_bytes(data).map_err(|e|format!("Bundle parse failed: {e:?}"))?;
            let mut count=0usize;let mut matched=false;
            for asset in &bundle.assets{let (n,m)=inspect(asset);count+=n;matched|=m;}
            (count,matched)
        }else{
            let asset=SerializedFileParser::from_bytes(data).map_err(|e|format!("Asset parse failed: {e:?}"))?;
            inspect(&asset)
        };
        println!("objects={count}");
        if expect&&(!matched||count!=1){return Err("Synthetic TextAsset object metadata did not match".into());}
    }
    Ok(())
}
fn main()->ExitCode{match run(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}}}
