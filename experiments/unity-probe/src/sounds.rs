//! Find original local Fever/Clear TextAssets without bundling an audio decoder.
//! Binary script payloads must not be converted through lossy UTF-8.
use crate::{AssetStore,ObjectId};
use respect2mania::osk::Skin;
use std::{collections::BTreeMap,fs,path::{Path,PathBuf},sync::Arc};
use unity_asset_binary::typetree::TypeTreeRegistry;
use unity_asset_core::UnityValue;
const ROOT:&str="assets/bundledatas/soundpack/";
const MAX_FILES:usize=10_000;
const MAX_SAMPLES:usize=10_000;
const MAX_CLIP:usize=64*1024*1024;
const MAX_SELECTED:usize=128*1024*1024;

#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum Category{Fever,Clear}
#[derive(Clone,Debug)]
struct Location{pack:PathBuf,source:String}
#[derive(Default,Debug)]
pub struct SoundIndex{
    presets:BTreeMap<(Category,String),BTreeMap<String,Location>>,
    pub skipped_packs:usize,
    registry:Option<Arc<dyn TypeTreeRegistry>>,
}
fn sample_name(source:&str)->Option<(Category,&str,&'static str)>{
    let (category,file)=source.strip_prefix(ROOT)?.split_once('/')?;
    let (category,suffixes):(Category,&[(&str,&str)])=match category{
        "fever"=>(Category::Fever,&[("_fever_start.bytes","fever_start")]),
        "clear"=>(Category::Clear,&[("_maxcombo.bytes","maxcombo"),("_perfectplay.bytes","perfect"),("_perfect.bytes","perfect")]),
        _=>return None,
    };
    for &(suffix,event) in suffixes{
        if let Some(name)=file.strip_suffix(suffix){
            if !name.is_empty()&&name.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-')){
                return Some((category,name,event));
            }
        }
    }
    None
}
fn entries(value:&UnityValue)->Result<Vec<(&str,&UnityValue)>,String>{
    if let Some(map)=value.as_object(){return Ok(map.iter().map(|(k,v)|(k.as_str(),v)).collect());}
    let rows=value.as_array().or_else(||value.as_object().and_then(|o|o.get("Array")).and_then(UnityValue::as_array)).ok_or("Invalid soundpack container")?;
    rows.iter().map(|row|{
        let (key,value)=if let Some(row)=row.as_array(){
            if row.len()!=2{return Err("Invalid container pair".into());}(&row[0],&row[1])
        }else{
            let obj=row.as_object().ok_or("Invalid container pair")?;
            (obj.get("first").ok_or("Missing container key")?,obj.get("second").ok_or("Missing container value")?)
        };
        Ok((key.as_str().ok_or("Non-string container address")?,value))
    }).collect()
}
fn raw_text_script(data:&[u8],little:bool)->Result<&[u8],String>{
    let length=|at:usize|->Result<usize,String>{
        let end=at.checked_add(4).ok_or("TextAsset offset overflow")?;
        let b:[u8;4]=data.get(at..end).ok_or("Truncated TextAsset length")?.try_into().unwrap();
        let n=if little{i32::from_le_bytes(b)}else{i32::from_be_bytes(b)};
        usize::try_from(n).map_err(|_|"Negative TextAsset length".into())
    };
    let name=length(0)?;
    if name>1024*1024{return Err("TextAsset name budget exceeded".into());}
    let at=4usize.checked_add(name).and_then(|n|n.checked_add(3)).ok_or("TextAsset name overflow")?&!3;
    let n=length(at)?;
    if n>MAX_CLIP{return Err("TextAsset script budget exceeded".into());}
    let start=at.checked_add(4).ok_or("TextAsset script offset overflow")?;
    let end=start.checked_add(n).ok_or("TextAsset script size overflow")?;
    data.get(start..end).ok_or("Truncated TextAsset script".into())
}
impl AssetStore{
    fn sound_payload(&mut self,id:ObjectId)->Result<Vec<u8>,String>{
        let file=self.load(id.cab)?;
        let object=file.find_object(id.path_id).ok_or("Missing sound TextAsset")?;
        if object.type_id!=49{return Err("Sound container entry is not TextAsset".into());}
        let data=file.object_bytes(object).map_err(|e|format!("Read TextAsset: {e:?}"))?;
        let script=raw_text_script(data,file.header.endian==0)?;
        if !script.starts_with(b"OggS"){return Err("TextAsset has no Ogg signature".into());}
        Ok(script.to_vec())
    }
}
impl SoundIndex{
    pub fn scan(packs:&Path)->Result<Self,String>{
        Self::scan_with_tpk(packs,None)
    }
    pub fn scan_with_tpk(packs:&Path,tpk:Option<&Path>)->Result<Self,String>{
        let mut out=Self::default();
        if let Some(tpk)=tpk{let mut schema=AssetStore::new();schema.load_tpk(tpk)?;out.registry=schema.registry.clone();}
        if !packs.is_dir(){return Ok(out);}
        let mut paths=Vec::new();
        for entry in fs::read_dir(packs).map_err(|e|e.to_string())?{
            let entry=entry.map_err(|e|e.to_string())?;
            if entry.file_type().map_err(|e|e.to_string())?.is_file(){
                paths.push(entry.path());
                if paths.len()>MAX_FILES{return Err("Soundpack file budget exceeded".into());}
            }
        }
        paths.sort();
        let mut count=0usize;
        for path in paths{
            let found=(||->Result<Vec<(Category,String,String,String)>,String>{
                let mut store=AssetStore::new();store.registry=out.registry.clone();store.add_bundle(&path)?;
                let cabs=store.bundle_cabs(&path)?;
                let mut found=Vec::new();
                for cab in cabs{
                    for id in store.objects_of_class(cab,142)?{
                        let object=store.read(id)?;
                        let container=object.get("m_Container").ok_or("Missing soundpack container")?;
                        for (source,info) in entries(container)?{
                            let Some((category,name,event))=sample_name(source)else{continue};
                            let Some(ptr)=info.as_object().and_then(|o|o.get("asset"))else{continue};
                            let Some(target)=store.resolve_value(id.cab,ptr)?else{continue};
                            // Reject non-Ogg candidates now, without retaining the decoded payload.
                            if store.class_id(target)?==49&&store.sound_payload(target).is_ok(){
                                found.push((category,name.to_owned(),event.to_owned(),source.to_owned()));
                                if found.len()>MAX_SAMPLES{return Err("Soundpack sample budget exceeded".into());}
                            }
                        }
                    }
                }
                Ok(found)
            })();
            match found{
                Ok(samples)=>for (category,name,event,source) in samples{
                    let preset=out.presets.entry((category,name)).or_default();
                    if !preset.contains_key(&event){
                        count+=1;if count>MAX_SAMPLES{return Err("Total sound sample budget exceeded".into());}
                        preset.insert(event,Location{pack:path.clone(),source});
                    }
                },
                Err(_)=>out.skipped_packs+=1,
            }
        }
        Ok(out)
    }
    pub fn names(&self,category:Category)->Vec<&str>{
        let mut names=self.presets.keys().filter_map(|(c,name)|(*c==category).then_some(name.as_str())).collect::<Vec<_>>();
        names.sort_by_key(|name|(*name!="default",*name));names
    }
    pub fn events(&self,category:Category,name:&str)->Result<Vec<&str>,String>{
        let samples=self.presets.get(&(category,name.to_owned())).ok_or("Unknown local sound preset")?;
        Ok(samples.keys().map(String::as_str).collect())
    }
    pub fn read(&self,category:Category,name:&str,event:&str)->Result<Vec<u8>,String>{
        let loc=self.presets.get(&(category,name.to_owned())).and_then(|p|p.get(event)).ok_or("Unknown local sound sample")?;
        let mut store=AssetStore::new();store.registry=self.registry.clone();store.add_bundle(&loc.pack)?;
        let cabs=store.bundle_cabs(&loc.pack)?;
        let id=store.find_container(&cabs,&loc.source)?;
        store.sound_payload(id)
    }
    pub fn add_to_skin(&self,skin:&mut Skin,fever:Option<&str>,clear:Option<&str>)->Result<(),String>{
        let mut pending=BTreeMap::new();let mut total=0usize;
        for (category,name) in [(Category::Fever,fever),(Category::Clear,clear)]{
            let Some(name)=name else{continue};
            for event in self.events(category,name)?{
                let ogg=self.read(category,name,event)?;
                total=total.checked_add(ogg.len()).filter(|&n|n<=MAX_SELECTED).ok_or("Selected sound bytes exceed budget")?;
                let path=format!("respect2mania/sounds/{event}.ogg");
                if skin.extra.contains_key(&path)||pending.insert(path,ogg).is_some(){return Err("Duplicate sound export event".into());}
            }
        }
        skin.extra.extend(pending);Ok(())
    }
}
pub fn packs_for(aa:&Path)->Result<PathBuf,String>{
    let data=aa.parent().and_then(Path::parent).ok_or("Cannot locate data/Packs from aa directory")?;
    Ok(data.join("Packs"))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn addresses_and_binary_scripts(){
        assert_eq!(sample_name("assets/bundledatas/soundpack/clear/hello-world_perfectplay.bytes"),Some((Category::Clear,"hello-world","perfect")));
        assert!(sample_name("assets/bundledatas/soundpack/clear/../../foo_perfect.bytes").is_none());
        let body=[1,0,0,0,b'x',0,0,0,6,0,0,0,b'O',b'g',b'g',b'S',255,128];
        assert_eq!(raw_text_script(&body,true).unwrap(),b"OggS\xff\x80");
        assert!(raw_text_script(&body[..17],true).is_err());
        let big=[0,0,0,1,b'x',0,0,0,0,0,0,6,b'O',b'g',b'g',b'S',255,128];
        assert_eq!(raw_text_script(&big,false).unwrap(),b"OggS\xff\x80");
    }
}
