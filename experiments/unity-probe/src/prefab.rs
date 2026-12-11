//! Read-only DJMAX prefab and original note adapter. No game assets are written or redistributed.
use crate::{AssetStore,ObjectId,get_int};
use respect2mania::{catalog::Asset,layout::source_lanes,note_design::Lane,original_notes::{self,SourceLanes},sprite::{self,BottomRect,SpriteImage,UnpackTransform}};
use image::{RgbaImage,imageops};
use std::{collections::{BTreeSet,HashMap,HashSet},path::Path,sync::Arc};
use unity_asset_binary::object::UnityObject;
use unity_asset_core::UnityValue;

const MAX_NODES:usize=10000;
const MAX_FRAMES:usize=1000;
const SPRITE_ATLAS:i32=687078895;

fn field<'a>(v:&'a UnityValue,key:&str)->Result<&'a UnityValue,String>{
    v.as_object().and_then(|o|o.get(key)).ok_or_else(||format!("Missing field {key}"))
}
fn property<'a>(o:&'a UnityObject,key:&str)->Result<&'a UnityValue,String>{
    o.get(key).ok_or_else(||format!("{} missing {key}",o.class_id()))
}
fn array(v:&UnityValue)->Result<&[UnityValue],String>{
    v.as_array().or_else(||v.as_object().and_then(|o|o.get("Array")).and_then(UnityValue::as_array))
        .map(|v|v.as_slice()).ok_or_else(||"Expected Unity array".into())
}
fn string<'a>(v:&'a UnityValue,name:&str)->Result<&'a str,String>{
    v.as_str().ok_or_else(||format!("{name} is not a string"))
}
fn number(v:&UnityValue)->Result<f64,String>{
    v.as_f64().or_else(||v.as_i64().map(|n|n as f64)).filter(|n|n.is_finite()).ok_or_else(||"Expected finite number".into())
}
fn vector<const N:usize>(v:&UnityValue,keys:[&str;N])->Result<[f64;N],String>{
    let mut result=[0.0;N];for (index,key) in keys.into_iter().enumerate(){result[index]=number(field(v,key)?)?;}Ok(result)
}
fn rect(v:&UnityValue)->Result<[f64;4],String>{vector(v,["x","y","width","height"])}
fn rounded_u32(n:f64)->Result<u32,String>{
    let n=n.round_ties_even();if !n.is_finite()||n<0.0||n>u32::MAX as f64{return Err("Invalid sprite rectangle".into());}Ok(n as u32)
}
fn rounded_i64(n:f64)->Result<i64,String>{
    let n=n.round_ties_even();if !n.is_finite()||n.abs()>1_000_000_000.0{return Err("Invalid sprite offset".into());}Ok(n as i64)
}
fn pair(v:&UnityValue)->Result<(&UnityValue,&UnityValue),String>{
    if let Some(a)=v.as_array(){if a.len()==2{return Ok((&a[0],&a[1]));}}
    Ok((field(v,"first")?,field(v,"second")?))
}
fn pairs(v:&UnityValue)->Result<Vec<(&UnityValue,&UnityValue)>,String>{
    array(v)?.iter().map(pair).collect()
}
fn required(id:Option<ObjectId>,field:&str)->Result<ObjectId,String>{id.ok_or_else(||format!("Null {field} pointer"))}
fn component_pointer(v:&UnityValue)->Result<&UnityValue,String>{
    if let Ok(value)=field(v,"component"){return Ok(value);}
    if field(v,"m_PathID").is_ok(){return Ok(v);}
    pair(v).map(|(_,p)|p)
}
fn valid_bundle_name(name:&str)->bool{
    name.strip_suffix(".bundle").is_some_and(|stem|!stem.is_empty()&&stem.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b'.')))
}
#[derive(Debug,Clone)]
pub struct GameNode{pub path:Vec<String>,pub components:Vec<ObjectId>}
#[derive(Clone)]
struct SpriteArt{image:Arc<RgbaImage>,rect:[f64;2],border:[f64;4],pivot:[f64;2],pixels_per_unit:f64,offset:[i64;2]}
impl SpriteArt{
    fn restored(&self)->Result<SpriteImage,String>{
        let canvas=[rounded_u32(self.rect[0])?,rounded_u32(self.rect[1])?];
        let pixels=if self.image.dimensions()==(canvas[0],canvas[1]){self.image.as_ref().clone()}
        else{sprite::restore_canvas(&self.image,canvas,self.offset).map_err(|e|e.to_string())?};
        SpriteImage::new(pixels,self.pivot,self.pixels_per_unit,self.border).map_err(|e|e.to_string())
    }
}
impl AssetStore{
    pub fn load_prefab(&mut self,aa:&Path,asset:&Asset)->Result<ObjectId,String>{
        let directory=aa.join("StandaloneWindows64");
        let mut cabs=Vec::new();
        for bundle in &asset.bundles{
            if !valid_bundle_name(bundle){return Err("Invalid catalog bundle filename".into());}
            let path=directory.join(bundle);self.add_bundle(&path)?;cabs.extend(self.bundle_cabs(&path)?);
        }
        cabs.sort_unstable();cabs.dedup();
        self.find_container(&cabs,&asset.internal_id)
    }
    pub fn find_container(&mut self,cabs:&[usize],name:&str)->Result<ObjectId,String>{
        let mut found=None;
        for &cab in cabs{
            for id in self.objects_of_class(cab,142)?{
                let object=self.read(id)?;
                let container=property(&object,"m_Container")?;
                let value=if let Some(map)=container.as_object(){map.get(name)}
                else{
                    pairs(container)?.into_iter().find_map(|(k,v)|(k.as_str()==Some(name)).then_some(v))
                };
                if let Some(info)=value{
                    let target=required(self.resolve_value(id.cab,field(info,"asset")?)?,"container asset")?;
                    if found.is_some_and(|old|old!=target){return Err(format!("Ambiguous container address {name}"));}
                    found=Some(target);
                }
            }
        }
        found.ok_or_else(||format!("Prefab container address not found: {name}"))
    }
    pub fn walk_gameobjects(&mut self,root:ObjectId)->Result<Vec<GameNode>,String>{
        let mut result=Vec::new();let mut seen=HashSet::new();let mut pending=vec![(root,Vec::<String>::new())];
        while let Some((id,mut path))=pending.pop(){
            if !seen.insert(id){return Err("Prefab contains a repeated/cyclic GameObject".into());}
            if seen.len()>MAX_NODES||path.len()>256{return Err("Prefab traversal budget exceeded".into());}
            if self.class_id(id)?!=1{return Err("Expected GameObject in prefab hierarchy".into());}
            let object=self.read(id)?;
            path.push(string(property(&object,"m_Name")?,"m_Name")?.to_owned());
            let mut components=Vec::new();
            let rows=array(property(&object,"m_Component")?)?;
            if rows.len()>MAX_NODES{return Err("Component count exceeds budget".into());}
            for row in rows{
                if let Some(component)=self.resolve_value(id.cab,component_pointer(row)?)?{components.push(component);}
            }
            let mut children=Vec::new();
            for &component in &components{
                if !matches!(self.class_id(component)?,4|224){continue;}
                let transform=self.read(component)?;
                for child in array(property(&transform,"m_Children")?)?{
                    if let Some(child)=self.resolve_value(component.cab,child)?{
                        if !matches!(self.class_id(child)?,4|224){return Err("Transform child has wrong class".into());}
                        let tr=self.read(child)?;
                        let go=required(self.resolve_value(child.cab,property(&tr,"m_GameObject")?)?,"m_GameObject")?;
                        children.push(go);
                    }
                    if children.len()>MAX_NODES{return Err("Child count exceeds budget".into());}
                }
            }
            for child in children.into_iter().rev(){pending.push((child,path.clone()));}
            result.push(GameNode{path,components});
        }
        Ok(result)
    }
    pub fn script_name(&mut self,component:ObjectId)->Result<Option<String>,String>{
        if self.class_id(component)?!=114{return Ok(None);}
        let object=self.read(component)?;
        let Some(script)=self.resolve_value(component.cab,property(&object,"m_Script")?)? else{return Ok(None)};
        if self.class_id(script)?!=115{return Err("m_Script is not MonoScript".into());}
        let script=self.read(script)?;
        Ok(Some(string(property(&script,"m_ClassName")?,"m_ClassName")?.to_owned()))
    }
    pub fn first_sprite(&mut self,components:&[ObjectId])->Result<Option<ObjectId>,String>{
        for &id in components{
            if self.class_id(id)?!=212{continue;}
            let renderer=self.read(id)?;
            if let Some(sprite)=self.resolve_value(id.cab,property(&renderer,"m_Sprite")?)?{return Ok(Some(sprite));}
        }
        Ok(None)
    }
    fn preferred_sprite(&mut self,controller:ObjectId,preferred:&[&str])->Result<Option<ObjectId>,String>{
        let object=self.read(controller)?;
        let root=required(self.resolve_value(controller.cab,property(&object,"m_GameObject")?)?,"controller owner")?;
        let nodes=self.walk_gameobjects(root)?;
        let mut best=None;let mut rank=usize::MAX;
        for node in nodes{
            let Some(sprite)=self.first_sprite(&node.components)? else{continue};
            let leaf=node.path.last().map(String::as_str).unwrap_or("");
            let r=preferred.iter().position(|name|name.eq_ignore_ascii_case(leaf)).unwrap_or(preferred.len());
            if r<rank{rank=r;best=Some(sprite);}
        }
        Ok(best)
    }
    fn atlas_for_sprite(&mut self,id:ObjectId,obj:&UnityObject)->Result<Option<ObjectId>,String>{
        if let Some(ptr)=obj.get("m_SpriteAtlas"){if let Some(atlas)=self.resolve_value(id.cab,ptr)?{return Ok(Some(atlas));}}
        if let Some(tags)=obj.get("m_AtlasTags"){
            if let Some(tag)=array(tags)?.first().and_then(UnityValue::as_str){
                for atlas in self.objects_of_class(id.cab,SPRITE_ATLAS)?{
                    let candidate=self.read(atlas)?;
                    if candidate.get("m_Name").and_then(UnityValue::as_str)==Some(tag){return Ok(Some(atlas));}
                }
                return Err(format!("SpriteAtlas tag {tag} could not be resolved"));
            }
        }
        Ok(None)
    }
    fn decode_sprite_art(&mut self,id:ObjectId)->Result<SpriteArt,String>{
        let object=self.read(id)?;if object.class_id()!=213{return Err("Expected Sprite object".into());}
        let original=rect(property(&object,"m_Rect")?)?;
        let border=vector(property(&object,"m_Border")?,["x","y","z","w"])?;
        let pivot=vector(property(&object,"m_Pivot")?,["x","y"])?;
        let pixels_per_unit=number(property(&object,"m_PixelsToUnits")?)?;
        if original[2]<=0.0||original[3]<=0.0||pixels_per_unit<=0.0{return Err("Invalid Sprite geometry".into());}
        let atlas=self.atlas_for_sprite(id,&object)?;
        let atlas_obj=atlas.map(|a|self.read(a)).transpose()?;
        let (cab,rd)=if let (Some(atlas),Some(atlas_obj))=(atlas,atlas_obj.as_ref()){
            if atlas_obj.class_id()!=SPRITE_ATLAS{return Err("SpriteAtlas pointer has wrong class".into());}
            let key=property(&object,"m_RenderDataKey")?;
            let data=pairs(property(atlas_obj,"m_RenderDataMap")?)?.into_iter().find_map(|(k,v)|(k==key).then_some(v))
                .ok_or("SpriteAtlas render key is absent or unsupported")?;
            (atlas.cab,data)
        }else{(id.cab,property(&object,"m_RD")?)};
        let texture=required(self.resolve_value(cab,field(rd,"texture")?)?,"Sprite texture")?;
        let mut pixels=self.decode_texture(texture)?;
        if let Some(alpha)=rd.as_object().and_then(|v|v.get("alphaTexture")){
            if let Some(alpha)=self.resolve_value(cab,alpha)?{
                let alpha=self.decode_texture(alpha)?;
                if alpha.dimensions()!=pixels.dimensions(){return Err("Sprite split-alpha dimensions differ".into());}
                for (out,a) in pixels.pixels_mut().zip(alpha.pixels()){out[3]=a[0];}
            }
        }
        let [x,y,width,height]=rect(field(rd,"textureRect")?)?;
        // Match UnityPy's rounding of rectangle edges, not separate size rounding.
        let (x0,y0,x1,y1)=(rounded_u32(x)?,rounded_u32(y)?,rounded_u32(x+width)?,rounded_u32(y+height)?);
        let rectangle=BottomRect{x:x0,y:y0,width:x1.checked_sub(x0).ok_or("Negative rect width")?,height:y1.checked_sub(y0).ok_or("Negative rect height")?};
        let raw=u32::try_from(get_int(rd,"settingsRaw")?).map_err(|_|"Invalid Sprite settings")?;
        // UnityPy performs a mesh mask or UV triangle reconstruction in tight mode,
        // including unpacked sprites. Do not substitute a potentially contaminated rectangle.
        if (raw>>1)&1==0{return Err("Unsupported tight Sprite mesh/UV: needs geometry adapter".into());}
        let unpack=if raw&1==0{UnpackTransform::Identity}else{
            match (raw>>2)&15{
                0=>UnpackTransform::Identity,1=>UnpackTransform::FlipX,2=>UnpackTransform::FlipY,
                3=>UnpackTransform::Rotate180,
                // Bottom-up rotate-270 then final vertical flip equals top-down CCW rotation.
                4=>UnpackTransform::RotateCounterclockwise90,
                _=>return Err("Unsupported Sprite packing rotation".into()),
            }
        };
        let crop=sprite::crop_bottom_rect(&pixels,rectangle).map_err(|e|e.to_string())?;
        let image=sprite::unpack_image(crop,unpack);
        let [ox,oy]=vector(field(rd,"textureRectOffset")?,["x","y"])?;
        Ok(SpriteArt{image:Arc::new(image),rect:[original[2],original[3]],border,pivot,pixels_per_unit,offset:[rounded_i64(ox)?,rounded_i64(oy)?]})
    }
    pub fn decode_sprite(&mut self,id:ObjectId,flip_x:bool,flip_y:bool)->Result<SpriteImage,String>{
        let mut image=self.decode_sprite_art(id)?.restored()?;image.flip(flip_x,flip_y);Ok(image)
    }
    fn cached_sprite(&mut self,id:ObjectId,cache:&mut HashMap<ObjectId,SpriteArt>)->Result<SpriteArt,String>{
        if let Some(art)=cache.get(&id){return Ok(art.clone());}
        let art=self.decode_sprite_art(id)?;
        cache.insert(id,art.clone());Ok(art)
    }
    fn animator_frames(&mut self,controller:Option<ObjectId>,field_name:&str,fallback:ObjectId)->Result<Vec<ObjectId>,String>{
        let Some(controller)=controller else{return Ok(vec![])};
        let object=self.read(controller)?;
        let Some(pointer)=object.get(field_name) else{return Ok(vec![])};
        let Some(animator)=self.resolve_value(controller.cab,pointer)? else{return Ok(vec![])};
        let object=self.read(animator)?;let frames=array(property(&object,"m_sprites")?)?;
        if frames.len()>MAX_FRAMES{return Err("Note animation frame limit exceeded".into());}
        frames.iter().map(|p|self.resolve_value(animator.cab,p).map(|id|id.unwrap_or(fallback))).collect()
    }
    pub fn extract_notes(&mut self,root:ObjectId,modes:&[usize],lr:bool)->Result<SourceLanes,String>{
        if modes.is_empty(){return Err("No target modes selected".into());}
        let mut required_modes=BTreeSet::new();
        for &mode in modes{for (source,_) in source_lanes(mode,lr).ok_or("Invalid target key mode")?{required_modes.insert(source);}}
        let mut source_id=None;
        'find:for node in self.walk_gameobjects(root)?{
            for component in node.components{
                if self.script_name(component)?.as_deref()==Some("SteamNoteSource"){source_id=Some(component);break 'find;}
            }
        }
        let source_id=source_id.ok_or("SteamNoteSource not found")?;
        let source=self.read(source_id)?;
        let mut sprite_cache=HashMap::new();
        let mut lanes_cache:HashMap<(ObjectId,ObjectId,Vec<ObjectId>,Vec<ObjectId>),Arc<Lane>>=HashMap::new();
        let mut result=SourceLanes::new();
        for mode in required_modes{
            let (field_name,track_ids):(&str,&[i64])=match mode{
                4=>("m_key4NoteSources",&[3,4,5,6]),5=>("m_key5NoteSource",&[3,4,5,6,7]),
                6=>("m_key6NoteSource",&[3,4,5,6,7,8]),8=>("m_key6NoteSource",&[10,3,4,5,6,7,8,11]),
                _=>return Err("Unsupported source mode".into()),
            };
            let mut tracks=HashMap::new();
            for row in array(property(&source,field_name)?)?{tracks.insert(get_int(row,"TrackIndex")?,row);}
            if mode==8{for row in array(property(&source,"m_lrSource")?)?{tracks.insert(get_int(row,"TrackIndex")?,row);}}
            let mut lanes=Vec::new();
            for &track in track_ids{
                let row=tracks.get(&track).ok_or_else(||format!("Missing {mode}B TrackIndex {track}"))?;
                let single=self.resolve_value(source_id.cab,field(row,"TrackSingleNoteSource")?)?;
                let long=self.resolve_value(source_id.cab,field(row,"TrackLongNoteSource")?)?;
                let tap_id=self.preferred_sprite(required(single,"short-note controller")?,&["SingleNoteSprite","LRNoteSprite"])?
                    .ok_or_else(||format!("{mode}B Track {track} has no short-note sprite"))?;
                let hold_id=match long{Some(id)=>self.preferred_sprite(id,&["NoteTailSprite","LRNoteSprite"])?.unwrap_or(tap_id),None=>tap_id};
                let tap_frames=self.animator_frames(single,"m_spriteAnimator",tap_id)?;
                let hold_frames=self.animator_frames(long,"m_tailSpriteAnimator",hold_id)?;
                let key=(tap_id,hold_id,tap_frames,hold_frames);
                if let Some(lane)=lanes_cache.get(&key){lanes.push(lane.clone());continue;}
                let tap=self.cached_sprite(tap_id,&mut sprite_cache)?;
                let tap=Arc::new(original_notes::resized(&tap.image,384).map_err(|e|e.to_string())?);
                let hold=self.cached_sprite(hold_id,&mut sprite_cache)?;
                let [head,body,tail]=original_notes::hold_parts(&hold.image,&tap,hold.rect,hold.border).map_err(|e|e.to_string())?;
                let parts=[tap.clone(),Arc::new(head),Arc::new(body),Arc::new(tail)];
                let mut animations:[Vec<Arc<RgbaImage>>;4]=std::array::from_fn(|_|Vec::new());
                if key.2.len()>1{
                    let mut frames=Vec::new();
                    for &id in &key.2{let art=self.cached_sprite(id,&mut sprite_cache)?;frames.push(Arc::new(original_notes::resized(&art.image,384).map_err(|e|e.to_string())?));}
                    animations[0]=original_notes::note_sequence(&frames,&parts[0],false).map_err(|e|e.to_string())?;
                }
                if key.3.len()>1{
                    let mut frames:[Vec<Arc<RgbaImage>>;3]=std::array::from_fn(|_|Vec::new());
                    for &id in &key.3{
                        let art=self.cached_sprite(id,&mut sprite_cache)?;
                        for (i,image) in original_notes::hold_parts(&art.image,&tap,art.rect,art.border).map_err(|e|e.to_string())?.into_iter().enumerate(){frames[i].push(Arc::new(image));}
                    }
                    for i in 0..3{animations[i+1]=original_notes::note_sequence(&frames[i],&parts[i+1],i==1).map_err(|e|e.to_string())?;}
                }
                let lane=Arc::new(Lane{parts,animations});lanes_cache.insert(key,lane.clone());lanes.push(lane);
            }
            result.insert(mode,lanes);
        }
        Ok(result)
    }
}
