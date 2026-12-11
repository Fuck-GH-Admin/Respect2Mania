use respect2mania_unity_probe::{AssetStore, ObjectId};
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
    if args.first().is_some_and(|a|a=="--expect-graph"){
        if args.len()!=2{return Err("Usage: --expect-graph <fixture directory>".into());}
        let directory=Path::new(&args[1]);
        let mut store=AssetStore::new();
        store.add_bundle(&directory.join("graph-source.bundle"))?;
        store.add_bundle(&directory.join("graph-texture.bundle"))?;
        let source=store.cab("CAB-graph-source")?;
        let object=store.read(ObjectId{cab:source,path_id:101})?;
        let pointer=object.get("m_Texture").ok_or("Synthetic pointer missing")?;
        let target=store.resolve_value(source,pointer)?.ok_or("Unexpected null reference")?;
        let img=store.decode_texture(target)?;
        if img.dimensions()!=(1,2)||img.get_pixel(0,0).0!=[0,255,0,255]||img.get_pixel(0,1).0!=[255,0,0,128]{
            return Err("Cross-CAB Texture2D RGBA mismatch".into());
        }
        let data=store.read_resource(source,"archive:/CAB-graph-texture/CAB-graph-texture.resS",1,3)?;
        if data!=b"XYZ"{return Err("Stream resource range mismatch".into());}
        println!("PASS strict embedded TypeTree, external PPtr, RGBA32 Texture2D, resource range");
        return Ok(());
    }
    if args.first().is_some_and(|a|a=="--texture-png"){
        if args.len()<5{return Err("Usage: --texture-png <CAB> <path id> <output.png> <bundle> [bundle ...] [--tpk path]".into());}
        let cab=args[1].to_str().ok_or("CAB must be UTF-8")?;
        let id=args[2].to_str().and_then(|s|s.parse::<i64>().ok()).ok_or("Invalid path id")?;
        let output=Path::new(&args[3]);
        if !output.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("png")){return Err("Output must be PNG".into());}
        let mut store=AssetStore::new();
        let mut index=4;
        while index<args.len(){
            if args[index]=="--tpk"{
                index+=1;let path=args.get(index).ok_or("Missing TPK path")?;
                store.load_tpk(Path::new(path))?;
            }else{store.add_bundle(Path::new(&args[index]))?;}
            index+=1;
        }
        let cab=store.cab(cab)?;
        let image=store.decode_texture(ObjectId{cab,path_id:id})?;
        let mut file=fs::OpenOptions::new().write(true).create_new(true).open(output).map_err(|e|e.to_string())?;
        use image::ImageEncoder;
        let result=image::codecs::png::PngEncoder::new(&mut file).write_image(image.as_raw(),image.width(),image.height(),image::ExtendedColorType::Rgba8)
            .map_err(|e|e.to_string()).and_then(|_|file.sync_all().map_err(|e|e.to_string()));
        drop(file);
        if let Err(e)=result{let _=fs::remove_file(output);return Err(e);}
        println!("{} {}x{}",output.display(),image.width(),image.height());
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
