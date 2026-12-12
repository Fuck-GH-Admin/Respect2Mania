use respect2mania_unity_probe::{AssetStore, ObjectId};
// Object metadata and raw bytes over bounded native UnityFS reads.
// Isolated experiment; not a complete asset graph resolver.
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
    if args.first().is_some_and(|a|a=="--list-sounds"){
        if args.len()!=2&&!(args.len()==4&&args[2]=="--tpk"){return Err("Usage: --list-sounds <local Packs directory> [--tpk path]".into());}
        use respect2mania_unity_probe::sounds::{SoundIndex,Category};
        let index=SoundIndex::scan_with_tpk(Path::new(&args[1]),args.get(3).map(Path::new))?;
        for category in [Category::Fever,Category::Clear]{
            println!("{category:?}");
            for name in index.names(category){println!("  {name}: {}",index.events(category,name)?.join(", "));}
        }
        if index.skipped_packs>0{eprintln!("{} nonmatching or unreadable pack files skipped",index.skipped_packs);}
        return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-sounds"){
        if args.len()!=3{return Err("Usage: --expect-sounds <synthetic Packs directory> <output.osk>".into());}
        use respect2mania_unity_probe::sounds::{SoundIndex,Category};
        let index=SoundIndex::scan(Path::new(&args[1]))?;
        if index.names(Category::Fever)!=["default","alt"]||index.names(Category::Clear)!=["default"]||
           index.events(Category::Clear,"default")?!=["maxcombo","perfect"]||
           index.read(Category::Fever,"default","fever_start")?!=b"OggS\xff\x80"{
            return Err("Synthetic sound index or exact payload mismatch".into());
        }
        let mut skin=respect2mania::osk::custom_skin(&[4],&Default::default(),false).map_err(|e|e.to_string())?;
        index.add_to_skin(&mut skin,Some("default"),Some("default"))?;
        respect2mania::osk::write_skin(&skin,Path::new(&args[2]),"Synthetic Ogg payload fixture","Respect2Mania").map_err(|e|e.to_string())?;
        println!("PASS Fever/Clear pack index, exact binary TextAsset payload and OSK sound entries (not audio decoding)");return Ok(());
    }
    if args.first().is_some_and(|a|a=="--note-export"){
        // All source files are discovered from the supplied local installation and selected catalog entry.
        // Original/custom note plus explicitly selected base Gear and effects.
        if args.len()<4{return Err("Usage: --note-export <game or aa directory> <catalog note name> <output.osk> [--modes 1,2,...] [--tpk path] [--note-scale 50..100] [--upscroll] [--djmax-8k-lr] [--judgement <name>] [--coolbomb <name>] [--combo <name>] [--gear <name>] [--decorations] [--animate-sides] [--left|--right|--bottom <follow|none|GearName>] [--compact-health] [--fever-sound <preset>] [--clear-sound <preset>] [--no-stage-lights] [--no-hit-explosions]".into());}
        let install=respect2mania::steam::manual_installation(Path::new(&args[1])).map_err(|e|e.to_string())?;
        let name=args[2].to_str().ok_or("Note name must be UTF-8")?;
        let output=Path::new(&args[3]);
        let mut store=AssetStore::new();
        let mut modes=vec![4,5,6,8];let mut design=respect2mania::note_design::NoteDesign::default();
        let mut upscroll=false;let mut lr=false;let mut index=4;
        let mut gear=None;let mut decorations=false;let mut animate_sides=false;
        let mut decoration_choices=std::array::from_fn(|_|respect2mania_unity_probe::selection::DecorationChoice::Follow);
        let mut native_health=true;
        let mut fever_sound=None;let mut clear_sound=None;let mut tpk_path=None;let mut no_lights=false;let mut judgement=None;let mut coolbomb=None;let mut combo=None;let mut no_explosions=false;
        while index<args.len(){
            let arg=args[index].to_str().ok_or("Flag must be UTF-8")?;
            match arg {
                "--upscroll"=>upscroll=true,
                "--no-hit-explosions"=>no_explosions=true,
                "--no-stage-lights"=>no_lights=true,
                "--decorations"=>decorations=true,
                "--animate-sides"=>{decorations=true;animate_sides=true;},
                "--compact-health"=>native_health=false,
                "--fever-sound"|"--clear-sound"=>{
                    index+=1;let value=args.get(index).and_then(|s|s.to_str()).ok_or("Missing sound preset")?.to_owned();
                    if arg=="--fever-sound"{fever_sound=Some(value);}else{clear_sound=Some(value);}
                },
                "--left"|"--right"|"--bottom"=>{
                    index+=1;let value=args.get(index).and_then(|s|s.to_str()).ok_or("Missing decoration selection")?;
                    let slot=match arg{"--left"=>0,"--right"=>1,_=>2};
                    decoration_choices[slot]=respect2mania_unity_probe::selection::DecorationChoice::parse(value);decorations=true;
                },
                "--gear"|"--judgement"|"--coolbomb"|"--combo"=>{
                    index+=1;
                    let value=args.get(index).and_then(|s|s.to_str()).ok_or("Missing component name")?.to_owned();
                    match arg{"--gear"=>gear=Some(value),"--judgement"=>judgement=Some(value),"--coolbomb"=>coolbomb=Some(value),_=>combo=Some(value)}
                },
                "--djmax-8k-lr"=>lr=true,
                "--tpk"=>{index+=1;let path=Path::new(args.get(index).ok_or("Missing TPK path")?);store.load_tpk(path)?;tpk_path=Some(path.to_owned());},
                "--modes"=>{index+=1;let value=args.get(index).and_then(|s|s.to_str()).ok_or("Missing mode list")?;
                    modes=value.split(',').map(|v|v.parse::<usize>().map_err(|_|"Invalid key mode")).collect::<Result<Vec<_>,_>>()?;},
                "--note-scale"=>{index+=1;design.scale=args.get(index).and_then(|s|s.to_str()).and_then(|s|s.parse().ok()).ok_or("Invalid note scale")?;},
                _=>return Err(format!("Unknown flag {arg}")),
            }
            index+=1;
        }
        design.validate().map_err(|e|e.to_string())?;
        let catalog=respect2mania::catalog::load_catalog(&install.aa).map_err(|e|e.to_string())?;
        let mut skin=if name==respect2mania::catalog::CUSTOM_NOTE{
            respect2mania::osk::custom_skin(&modes,&design,upscroll)
        }else{
            let asset=catalog["note"].iter().find(|a|a.name==name).ok_or("Selected original note was not found")?;
            let root=store.load_prefab(&install.aa,asset)?;
            let sources=store.extract_notes(root,&modes,lr)?;
            respect2mania::osk::original_note_skin(&sources,&modes,&design,upscroll,lr)
        }.map_err(|e|e.to_string())?;
        let selection=respect2mania_unity_probe::selection::Components{
            gear:gear.clone(),djmax_8k_lr:lr,stage_lights:!no_lights,decorations,animate_sides,decoration_choices,native_health,
            judgement:judgement.clone(),coolbomb,combo:combo.clone(),hit_explosions:!no_explosions,
        };
        for warning in selection.apply(&mut store,&install.aa,&catalog,&mut skin)?{eprintln!("{warning}");}
        if fever_sound.is_some()||clear_sound.is_some(){
            use respect2mania_unity_probe::sounds::{SoundIndex,packs_for};
            let index=SoundIndex::scan_with_tpk(&packs_for(&install.aa)?,tpk_path.as_deref())?;
            index.add_to_skin(&mut skin,fever_sound.as_deref(),clear_sound.as_deref())?;
        }
        let title=respect2mania::layout::automatic_skin_name(gear.as_deref(),Some(name),judgement.as_deref(),combo.as_deref());
        let saved=respect2mania::osk::write_skin(&skin,output,&title,"DJMAX RESPECT V").map_err(|e|e.to_string())?;
        println!("{} (development export: notes, Gear, selected idle decorations and effects; advanced animations pending)",saved.display());return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-tight-sprite"){
        if args.len()!=3{return Err("Usage: --expect-tight-sprite <fixture.bundle> <output.png>".into());}
        let mut store=AssetStore::new();store.add_bundle(Path::new(&args[1]))?;
        let cab=store.cab("CAB-tight-sprite")?;
        let sprite=store.decode_sprite(ObjectId{cab,path_id:1},false,false)?;
        if sprite.image.dimensions()!=(4,4)||sprite.image.get_pixel(0,3).0!=[0,3,200,255]||sprite.image.get_pixel(3,0)[3]!=0{
            return Err("Tight Sprite UV reconstruction fixture mismatch".into());
        }
        use image::ImageEncoder;
        let file=fs::OpenOptions::new().write(true).create_new(true).open(Path::new(&args[2])).map_err(|e|e.to_string())?;
        image::codecs::png::PngEncoder::new(file).write_image(sprite.image.as_raw(),4,4,image::ExtendedColorType::Rgba8).map_err(|e|e.to_string())?;
        println!("PASS tight Sprite embedded vertex streams, submesh indices and UV reconstruction");return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-decorations"){
        if args.len()!=3{return Err("Usage: --expect-decorations <synthetic bundle> <output.osk>".into());}
        let bundle=Path::new(&args[1]);let mut store=AssetStore::new();store.add_bundle(bundle)?;
        let cabs=store.bundle_cabs(bundle)?;
        let root=store.find_container(&cabs,"Assets/Fixture/DecorationGear.prefab")?;
        let modes=vec![4];
        let gear=store.extract_gear(root,&modes,false)?;
        let (decos,warnings)=store.extract_idle_decorations(root)?;
        use respect2mania::decoration::Slot;
        if decos.len()!=2||decos[&Slot::Left].frames.len()<2||decos[&Slot::Left].overlap==0||!warnings.is_empty(){
            return Err(format!("Decoration fixture failed: slots={} warnings={warnings:?}",decos.len()));
        }
        let masked_width=decos[&Slot::Left].frames[0].dimensions[0];
        if !(45..=55).contains(&masked_width){return Err(format!("Expected masked side width near 50 pixels; got {masked_width}"));}
        let mut skin=respect2mania::osk::custom_skin(&modes,&Default::default(),false).map_err(|e|e.to_string())?;
        respect2mania::stage_layout::apply(&mut skin,&gear,&decos,false,true,true,false).map_err(|e|e.to_string())?;
        if !skin.extra.contains_key("MainHUDComponents.json"){return Err("Native health HUD fixture did not emit authored placement".into());}
        respect2mania::osk::write_skin(&skin,Path::new(&args[2]),"Synthetic decoration fixture","Respect2Mania").map_err(|e|e.to_string())?;
        println!("PASS authored Gear slots, SpriteAnimator loop, SpriteMask, native health HUD, stage layout and OSK");return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-gear"){
        if args.len()!=3{return Err("Usage: --expect-gear <synthetic bundle> <output.osk>".into());}
        let bundle=Path::new(&args[1]);let mut store=AssetStore::new();store.add_bundle(bundle)?;
        let cabs=store.bundle_cabs(bundle)?;
        let root=store.find_container(&cabs,"Assets/Fixture/Gear.prefab")?;
        let modes=(1..=10).collect::<Vec<_>>();
        let gear=store.extract_gear(root,&modes,true)?;
        let pair=&gear.keys[&4][0];
        let pose=pair.idle.as_ref().and_then(|a|a.pose).ok_or("Fixture keycap pose missing")?;
        if (pose.center_y+350.0).abs()>0.001||pair.down.is_none()||pair.beam.is_none()||gear.health.is_none()||gear.line.is_none(){
            return Err("Gear fixture binding or pose mismatch".into());
        }
        let mut skin=respect2mania::osk::custom_skin(&modes,&Default::default(),false).map_err(|e|e.to_string())?;
        respect2mania::gear::apply_gear(&mut skin,&gear,true,true).map_err(|e|e.to_string())?;
        respect2mania::osk::write_skin(&skin,Path::new(&args[2]),"Synthetic Gear fixture","Respect2Mania").map_err(|e|e.to_string())?;
        println!("PASS Gear controller, authored keycaps, beam, judgment line, health and OSK");return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-combo"){
        if args.len()!=3{return Err("Usage: --expect-combo <synthetic bundle> <output.osk>".into());}
        let bundle=Path::new(&args[1]);let mut store=AssetStore::new();store.add_bundle(bundle)?;
        let cabs=store.bundle_cabs(bundle)?;
        let root=store.find_container(&cabs,"Assets/Fixture/Combo.prefab")?;
        let glyphs=store.extract_combo_digits(root)?;
        if glyphs.len()!=10||glyphs[&'0'].image.get_pixel(0,0).0!=[0,10,1,255]||glyphs[&'1'].image.get_pixel(0,0).0!=[1,20,2,255]{
            return Err("Combo font fixture UV or flip mismatch".into());
        }
        let mut skin=respect2mania::osk::custom_skin(&[4],&Default::default(),false).map_err(|e|e.to_string())?;
        respect2mania::skin_effects::add_combo(&mut skin,&glyphs).map_err(|e|e.to_string())?;
        respect2mania::osk::write_skin(&skin,Path::new(&args[2]),"Synthetic combo fixture","Respect2Mania").map_err(|e|e.to_string())?;
        println!("PASS bound TextMesh, Font, Material, UV crop, flipped glyph and combo OSK");return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-effects"){
        if args.len()!=3{return Err("Usage: --expect-effects <synthetic bundle> <output.osk>".into());}
        let bundle=Path::new(&args[1]);let mut store=AssetStore::new();store.add_bundle(bundle)?;
        let cabs=store.bundle_cabs(bundle)?;
        let root=store.find_container(&cabs,"Assets/Fixture/Effects.prefab")?;
        let art=store.extract_judgements(root)?;
        let effect=store.extract_coolbomb(root)?;
        if !art.contains_key("MAX")||effect.frames.len()!=2||effect.frames[1].pixels().any(|p|p[3]!=0){return Err("Effect fixture mismatch".into());}
        let mut skin=respect2mania::osk::custom_skin(&[4,5,6,8],&Default::default(),false).map_err(|e|e.to_string())?;
        respect2mania::skin_effects::add_judgements(&mut skin,&art).map_err(|e|e.to_string())?;
        respect2mania::skin_effects::add_coolbomb(&mut skin,&effect).map_err(|e|e.to_string())?;
        respect2mania::osk::write_skin(&skin,Path::new(&args[2]),"Synthetic effect fixture","Respect2Mania").map_err(|e|e.to_string())?;
        println!("PASS Prefab judgment and Coolbomb animation extraction and OSK");return Ok(());
    }
    if args.first().is_some_and(|a|a=="--expect-note"){
        if args.len()!=3{return Err("Usage: --expect-note <synthetic bundle> <output.osk>".into());}
        let bundle=Path::new(&args[1]);let mut store=AssetStore::new();
        store.add_bundle(bundle)?;
        let cabs=store.bundle_cabs(bundle)?;
        let root=store.find_container(&cabs,"Assets/Fixture/Note.prefab")?;
        let modes=(1..=10).collect::<Vec<_>>();
        let notes=store.extract_notes(root,&modes,true)?;
        let first=&notes[&4][0];
        if first.parts[0].dimensions()!=(2,2)||first.parts[0].get_pixel(0,0).0!=[0,255,0,255]{return Err("Fixture note pixel mismatch".into());}
        let skin=respect2mania::osk::original_note_skin(&notes,&modes,&Default::default(),false,true).map_err(|e|e.to_string())?;
        respect2mania::osk::write_skin(&skin,Path::new(&args[2]),"Synthetic original-note fixture","Respect2Mania").map_err(|e|e.to_string())?;
        println!("PASS AssetBundle container, GameObject hierarchy, MonoScript, original lanes and OSK");return Ok(());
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
