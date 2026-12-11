//! Object metadata and raw bytes over bounded native UnityFS reads.
//! This is still an isolated experiment, not a complete asset graph resolver.
use respect2mania::bundle::Archive;
use std::{fs,io::Read,path::Path,process::ExitCode};
use unity_asset_binary::asset::{SerializedFile,SerializedFileParser};

const MAX_ASSET: u64 = 256 * 1024 * 1024;
const FIXTURE_BYTES: &[u8] = b"\x04\x00\x00\x00Test\x04\x00\x00\x00data";

fn parse(data:Vec<u8>)->Result<SerializedFile,String>{
    SerializedFileParser::from_bytes(data).map_err(|e|format!("Asset parse failed: {e:?}"))
}
fn inspect(asset:&SerializedFile,expect:bool)->Result<(),String>{
    let mut matched=false;
    for object in &asset.objects{
        println!("path_id={} class_id={} size={}",object.path_id,object.type_id,object.byte_size);
        let bytes=asset.object_bytes(object).map_err(|e|format!("Object read failed: {e:?}"))?;
        if bytes.len()!=object.byte_size as usize{return Err("Object data length mismatch".into());}
        if expect&&object.path_id==42{
            if object.type_id!=49||bytes!=FIXTURE_BYTES{return Err("Synthetic object data mismatch".into());}
            matched=true;
        }
    }
    if expect&&(!matched||asset.objects.len()!=1||asset.find_object(42).is_none()){
        return Err("Synthetic object ID/metadata did not match".into());
    }
    println!("objects={}",asset.objects.len());Ok(())
}
fn bounded_file(path:&Path)->Result<Vec<u8>,String>{
    let file=fs::File::open(path).map_err(|e|e.to_string())?;
    if file.metadata().map_err(|e|e.to_string())?.len()>MAX_ASSET{return Err("SerializedFile exceeds probe budget".into());}
    let mut data=vec![];file.take(MAX_ASSET+1).read_to_end(&mut data).map_err(|e|e.to_string())?;
    if data.len() as u64>MAX_ASSET{return Err("SerializedFile exceeds probe budget".into());}Ok(data)
}
fn inspect_bundle(path:&Path,name:Option<&str>,expect:bool)->Result<(),String>{
    let mut archive=Archive::open(path).map_err(|e|e.to_string())?;
    let entries=archive.entries().to_vec();
    let mut found=0;
    for (index,entry) in entries.iter().enumerate(){
        if entry.flags&4==0||name.is_some_and(|n|n!=entry.name){continue;}
        if entry.size>MAX_ASSET{return Err(format!("Serialized entry {} exceeds probe budget",entry.name));}
        let mut data=Vec::with_capacity(entry.size as usize);
        archive.entry_reader(index).map_err(|e|e.to_string())?.read_to_end(&mut data).map_err(|e|e.to_string())?;
        if data.len() as u64!=entry.size{return Err("Truncated serialized entry".into());}
        println!("entry={}",entry.name);
        inspect(&parse(data)?,expect)?;
        found+=1;
        archive.clear_cache();
    }
    if found==0||(expect&&found!=1){return Err("No matching serialized entry".into());}
    Ok(())
}
fn run()->Result<(),String>{
    let args=std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len()==1&&args[0]=="--version"{
        println!("Respect2Mania parser bridge probe: unity-asset-binary 0.2.0 + native UnityFS");
        return Ok(());
    }
    if args.first().is_some_and(|a|a=="--bundle-entry"){
        if args.len()!=3{return Err("Usage: --bundle-entry <bundle> <entry>".into());}
        return inspect_bundle(Path::new(&args[1]),Some(args[2].to_str().ok_or("Entry must be UTF-8")?),false);
    }
    let expect=args.first().is_some_and(|a|a=="--expect-fixture");
    let paths=if expect{&args[1..]}else{&args[..]};
    if paths.is_empty(){return Err("Usage: respect2mania-unity-probe [--expect-fixture] <asset or bundle> ...".into());}
    for path in paths{
        let path=Path::new(path);
        let mut magic=[0;8];
        let mut file=fs::File::open(path).map_err(|e|e.to_string())?;
        file.read_exact(&mut magic).map_err(|e|e.to_string())?;
        if &magic==b"UnityFS\0"{inspect_bundle(path,None,expect)?;}else{inspect(&parse(bounded_file(path)?)?,expect)?;}
    }
    Ok(())
}
fn main()->ExitCode{match run(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}}}
