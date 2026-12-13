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
pub struct GameNode{pub id:ObjectId,pub parent:Option<ObjectId>,pub path:Vec<String>,pub components:Vec<ObjectId>}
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
        let mut result=Vec::new();let mut seen=HashSet::new();let mut pending=vec![(root,Vec::<String>::new(),None)];
        while let Some((id,mut path,parent))=pending.pop(){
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
            for child in children.into_iter().rev(){pending.push((child,path.clone(),Some(id)));}
            result.push(GameNode{id,parent,path,components});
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
        let [x,y,width,height]=rect(field(rd,"textureRect")?)?;
        // Match UnityPy's rounding of rectangle edges, not separate size rounding.
        let (x0,y0,x1,y1)=(rounded_u32(x)?,rounded_u32(y)?,rounded_u32(x+width)?,rounded_u32(y+height)?);
        let rectangle=BottomRect{x:x0,y:y0,width:x1.checked_sub(x0).ok_or("Negative rect width")?,height:y1.checked_sub(y0).ok_or("Negative rect height")?};
        let (mut pixels, atlas_size) = self.decode_texture_pixels(texture, Some(rectangle))?;
        if let Some(alpha)=rd.as_object().and_then(|v|v.get("alphaTexture")){
            if let Some(alpha)=self.resolve_value(cab,alpha)?{
                let (alpha, alpha_size) = self.decode_texture_pixels(alpha, Some(rectangle))?;
                if alpha_size != atlas_size {return Err("Sprite split-alpha dimensions differ".into());}
                for (out,a) in pixels.pixels_mut().zip(alpha.pixels()){out[3]=a[0];}
            }
        }
        let raw=u32::try_from(get_int(rd,"settingsRaw")?).map_err(|_|"Invalid Sprite settings")?;
        // Tight sprites are reconstructed below from the authored SpriteRenderData.
        let unpack=if raw&1==0{UnpackTransform::Identity}else{
            match (raw>>2)&15{
                0=>UnpackTransform::Identity,1=>UnpackTransform::FlipX,2=>UnpackTransform::FlipY,
                3=>UnpackTransform::Rotate180,
                // Bottom-up rotate-270 then final vertical flip equals top-down CCW rotation.
                4=>UnpackTransform::RotateCounterclockwise90,
                _=>return Err("Unsupported Sprite packing rotation".into()),
            }
        };
        let image = if (raw >> 1) & 1 == 0 {
            let file=self.load(id.cab)?;
            let major=file.unity_version.split('.').next().and_then(|v|v.parse::<u32>().ok()).ok_or("Unknown Unity vertex format version")?;
            if major<2019{return Err("Tight Sprite vertex format before Unity 2019 is not supported".into());}
            let little=file.header.endian==0;
            let mesh=read_sprite_mesh(property(&object,"m_RD")?,little)?;
            let origin = [x0, atlas_size[1] - y1];
            let unpacked = sprite::unpack_image(pixels.clone(), unpack);
            mesh.render_atlas_rect(&pixels, atlas_size, origin, &unpacked, pixels_per_unit)
                .map_err(|e|format!("Tight Sprite: {e}"))?
        } else {
            sprite::unpack_image(pixels, unpack)
        };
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


// Export adapters for the non-Gear components. Keep authored references and timing;
// static judgment art is intentionally not presented as animated judgment baking.
impl AssetStore{
    pub fn extract_judgements(&mut self,root:ObjectId)->Result<std::collections::BTreeMap<String,Arc<RgbaImage>>,String>{
        let mut available=std::collections::BTreeMap::new();
        for node in self.walk_gameobjects(root)?{
            if node.path.len()<2{continue;}
            let name=node.path[1].to_ascii_uppercase();
            if !respect2mania::skin_effects::JUDGEMENT_MAP.iter().any(|(_,source)|*source==name)
                ||!node.path.last().is_some_and(|s|s.eq_ignore_ascii_case(&name))||available.contains_key(&name){continue;}
            if let Some(id)=self.first_sprite(&node.components)?{
                let art=self.decode_sprite_art(id)?;
                available.insert(name,Arc::new(original_notes::resized(&art.image,512).map_err(|e|e.to_string())?));
            }
        }
        if available.is_empty(){return Err("No judgment sprite found".into());}
        Ok(available)
    }
    pub fn load_coolbomb_prefab(
        &mut self, aa: &Path, catalogue: &respect2mania::catalog::Catalog, name: &str,
    ) -> Result<ObjectId, String> {
        let assets = respect2mania::catalog::read_skin_sources(aa).map_err(|error| error.to_string())?;
        let asset = assets.iter().find(|asset| asset.category == "coolbomb" && asset.name == name)
            .or_else(|| catalogue.get("coolbomb")?.iter().find(|asset| asset.name == name))
            .ok_or("Selected Coolbomb not found")?;
        self.load_prefab(aa, asset)
    }
    fn decode_effect(&mut self,animation:ObjectId)->Result<Option<respect2mania::skin_effects::Effect>,String>{
        let object=self.read(animation)?;
        let frames=array(property(&object,"m_sprites")?)?;
        if frames.len()>MAX_FRAMES{return Err("Coolbomb frame limit exceeded".into());}
        let mut images=Vec::with_capacity(frames.len());
        let mut cache=HashMap::<ObjectId,Arc<RgbaImage>>::new();
        for frame in frames{
            let Some(id)=self.resolve_value(animation.cab,frame)? else{images.push(None);continue;};
            let image=if let Some(image)=cache.get(&id){image.clone()}else{
                let art=self.decode_sprite_art(id)?;
                let img=Arc::new(original_notes::resized(&art.image,384).map_err(|e|e.to_string())?);
                cache.insert(id,img.clone());img
            };
            images.push(Some(image));
        }
        if images.iter().all(Option::is_none){return Ok(None);}
        let fps=number(property(&object,"m_fps")?)?;
        respect2mania::skin_effects::pad_effect(images,fps).map(Some).map_err(|e|e.to_string())
    }
    pub fn extract_coolbomb(&mut self,root:ObjectId)->Result<respect2mania::skin_effects::Effect,String>{
        let nodes=self.walk_gameobjects(root)?;
        let root_node=nodes.first().ok_or("Empty Coolbomb prefab")?;
        for &component in &root_node.components{
            if self.script_name(component)?.as_deref()!=Some("SteamCoolbombController"){continue;}
            let controller=self.read(component)?;
            let rows=array(property(&controller,"m_key4Coolbombs")?)?;
            for track in [3,4,5,6]{
                for row in rows{
                    if get_int(row,"TrackIndex")?!=track{continue;}
                    if let Some(id)=self.resolve_value(component.cab,field(row,"NormalSpriteAnim")?)?{
                        if let Some(effect)=self.decode_effect(id)?{return Ok(effect);}
                    }
                }
            }
            return Err("SteamCoolbombController has no normal hit animation".into());
        }
        for node in nodes{
            if !node.path[1..].iter().any(|name|name.eq_ignore_ascii_case("normal")){continue;}
            for &component in &node.components{
                if self.script_name(component)?.as_deref()==Some("SpriteAnimator"){
                    if let Some(effect)=self.decode_effect(component)?{return Ok(effect);}
                }
            }
            if let Some(id)=self.first_sprite(&node.components)?{
                let art=self.decode_sprite_art(id)?;
                let image=Arc::new(original_notes::resized(&art.image,384).map_err(|e|e.to_string())?);
                return Ok(respect2mania::skin_effects::Effect{frames:vec![image],fps:60.0});
            }
        }
        Err("Normal Coolbomb animation not found".into())
    }
    pub fn extract_combo_digits(&mut self,root:ObjectId)->Result<std::collections::BTreeMap<char,respect2mania::skin_effects::Glyph>,String>{
        let nodes=self.walk_gameobjects(root)?;
        let first=nodes.first().ok_or("Empty combo prefab")?;
        let mut bound=HashSet::new();
        for &component in &first.components{
            if self.script_name(component)?.as_deref()!=Some("GroupTweener"){continue;}
            let group=self.read(component)?;
            for ptr in array(property(&group,"m_subTweener")?)?{
                if let Some(id)=self.resolve_value(component.cab,ptr)?{
                    let tween=self.read(id)?;
                    if let Some(go)=self.resolve_value(id.cab,property(&tween,"m_GameObject")?)?{bound.insert(go);}
                }
            }
        }
        if bound.is_empty(){return Err("Combo GroupTweener bindings missing".into());}
        for node in nodes{
            if !bound.contains(&node.id){continue;}
            let(mut mesh,mut renderer)=(None,None);
            for component in node.components{
                match self.class_id(component)?{102=>mesh=Some(component),23=>renderer=Some(component),_=>{}}
            }
            if let (Some(mesh),Some(renderer))=(mesh,renderer){
                let glyphs = self.bitmap_glyphs(mesh, renderer, "0123456789")?;
                if glyphs.len() != 10 { return Err("Combo font atlas missing decimal digits".into()); }
                return Ok(glyphs);
            }
        }
        Err("Bound combo TextMesh/MeshRenderer not found".into())
    }
    fn bitmap_glyphs(&mut self,mesh:ObjectId,renderer:ObjectId,characters:&str)->Result<std::collections::BTreeMap<char,respect2mania::skin_effects::Glyph>,String>{
        let mesh_object=self.read(mesh)?;
        let font=required(self.resolve_value(mesh.cab,property(&mesh_object,"m_Font")?)?,"TextMesh font")?;
        let font_object=self.read(font)?;
        let renderer_object=self.read(renderer)?;
        let materials=array(property(&renderer_object,"m_Materials")?)?;
        let first=materials.first().ok_or("Combo renderer has no material")?;
        let material=required(self.resolve_value(renderer.cab,first)?,"Combo material")?;
        let texture=self.material_main_texture(material)?;
        let atlas=self.decode_texture(texture)?;
        let scale=number(property(&mesh_object,"m_CharacterSize")?)?*number(property(&font_object,"m_PixelScale")?)?;
        if !scale.is_finite()||scale<=0.0{return Err("Invalid combo font scale".into());}
        let middle=matches!(property(&mesh_object,"m_Anchor")?.as_i64(),Some(3|4|5));
        let ascent=number(property(&font_object,"m_Ascent")?)?;
        let descent=number(property(&font_object,"m_Descent")?)?;
        let anchor_y=-(ascent+if middle{descent}else{ascent})/2.0;
        let tracking=number(property(&font_object,"m_Tracking")?)?;
        let mut result=std::collections::BTreeMap::new();
        for character in array(property(&font_object,"m_CharacterRects")?)?{
            let index=get_int(character,"index")?;
            let Some(character_value) = u32::try_from(index).ok().and_then(char::from_u32).filter(|value| characters.contains(*value)) else { continue };
            let [x,y,w,h]=rect(field(character,"uv")?)?;
            let x0=rounded_u32(x*f64::from(atlas.width()))?;
            let y0=rounded_u32(y*f64::from(atlas.height()))?;
            let x1=rounded_u32((x+w)*f64::from(atlas.width()))?;
            let y1=rounded_u32((y+h)*f64::from(atlas.height()))?;
            let bitmap=sprite::crop_bottom_rect(&atlas,BottomRect{x:x0,y:y0,width:x1.checked_sub(x0).ok_or("Invalid glyph width")?,height:y1.checked_sub(y0).ok_or("Invalid glyph height")?}).map_err(|e|e.to_string())?;
            let flipped=field(character,"flipped")?;
            let flipped=flipped.as_bool().or_else(||flipped.as_i64().map(|n|n!=0)).ok_or("Invalid glyph flip")?;
            // PIL TRANSVERSE is reflection across the anti-diagonal.
            let bitmap=if flipped{image::imageops::flip_vertical(&image::imageops::rotate90(&bitmap))}else{bitmap};
            let [x,y,w,h]=rect(field(character,"vert")?)?;
            let advance=number(field(character,"advance")?)?*tracking*scale;
            let glyph=respect2mania::skin_effects::Glyph{image:Arc::new(bitmap),x:x*scale,top:(y+anchor_y)*scale,width:w*scale,height:h.abs()*scale,advance};
            if result.insert(character_value,glyph).is_some(){return Err("Duplicate bitmap font character".into());}
        }
        Ok(result)
    }

    fn material_main_texture(&mut self, material:ObjectId)->Result<ObjectId,String>{
        let material_object=self.read(material)?;
        let envs=field(property(&material_object,"m_SavedProperties")?,"m_TexEnvs")?;
        let slot=if let Some(map)=envs.as_object(){map.get("_MainTex")}
            else{pairs(envs)?.into_iter().find_map(|(k,v)|(k.as_str()==Some("_MainTex")).then_some(v))}.ok_or("Material missing _MainTex")?;
        required(self.resolve_value(material.cab,field(slot,"m_Texture")?)?,"Material main texture")
    }
}


// Gear extraction. The original renderer's world pose is needed for keycap projection.
// Native dynamic decoration layers and health HUD positioning are handled separately.
use respect2mania::gear::{self,Affine,Gear,HealthPlacement,KeyArt,KeyBeam,KeyPair,KeyPose};
fn boolean(v:&UnityValue)->Result<bool,String>{
    v.as_bool().or_else(||v.as_i64().map(|n|n!=0)).ok_or_else(||"Invalid bool field".into())
}
fn rgba(v:&UnityValue)->Result<[u8;4],String>{
    if let Some(packed) = v.as_object().and_then(|fields| fields.get("rgba")) {
        let value = packed.as_i64().and_then(|value| u32::try_from(value).ok()).ok_or("Invalid packed RGBA colour")?;
        return Ok(value.to_le_bytes());
    }
    Ok(vector(v,["r","g","b","a"])?.map(|n|(n.clamp(0.0,1.0)*255.0).round_ties_even()as u8))
}
fn tint(img:&mut RgbaImage,colour:[u8;4]){
    if colour==[255;4]{return;}
    for pixel in img.pixels_mut(){for (channel,multiplier) in pixel.0.iter_mut().zip(colour){*channel=(u16::from(*channel)*u16::from(multiplier)/255)as u8;}}
}
impl AssetStore{
    fn components_of(&mut self,id:ObjectId)->Result<Vec<ObjectId>,String>{
        if self.class_id(id)?!=1{return Err("Expected GameObject".into());}
        let object=self.read(id)?;
        array(property(&object,"m_Component")?)?.iter().map(|row|self.resolve_value(id.cab,component_pointer(row)?))
            .filter_map(|r|match r{Ok(Some(id))=>Some(Ok(id)),Ok(None)=>None,Err(e)=>Some(Err(e))}).collect()
    }
    fn owner(&mut self,component:ObjectId)->Result<ObjectId,String>{
        let obj=self.read(component)?;
        required(self.resolve_value(component.cab,property(&obj,"m_GameObject")?)?,"component owner")
    }
    fn transform_of(&mut self,component:ObjectId)->Result<ObjectId,String>{
        let owner=self.owner(component)?;
        for id in self.components_of(owner)?{if matches!(self.class_id(id)?,4|224){return Ok(id);}}
        Err("Renderer has no Transform".into())
    }
    fn world_matrix(&mut self,mut id:ObjectId)->Result<Affine,String>{
        let mut result=Affine::IDENTITY;let mut seen=HashSet::new();
        loop{
            if !seen.insert(id)||seen.len()>256{return Err("Cyclic or excessive Transform ancestry".into());}
            if !matches!(self.class_id(id)?,4|224){return Err("Invalid Transform class".into());}
            let object=self.read(id)?;
            let position=vector(property(&object,"m_LocalPosition")?,["x","y"])?;
            let scale=vector(property(&object,"m_LocalScale")?,["x","y"])?;
            let rotation=vector(property(&object,"m_LocalRotation")?,["x","y","z","w"])?;
            let local=Affine::from_pose(position,scale,rotation).map_err(|e|e.to_string())?;
            result=local.compose(result);
            let Some(parent)=self.resolve_value(id.cab,property(&object,"m_Father")?)? else{break;};
            id=parent;
        }
        Ok(result)
    }
    fn renderer_sprite(&mut self,renderer:ObjectId)->Result<Option<(SpriteImage,[f64;2],[u8;4])>,String>{
        let obj=self.read(renderer)?;
        if obj.class_id()!=212{return Err("Expected SpriteRenderer".into());}
        let Some(id)=self.resolve_value(renderer.cab,property(&obj,"m_Sprite")?)? else{return Ok(None)};
        let flip_x=boolean(property(&obj,"m_FlipX")?)?;
        let flip_y=boolean(property(&obj,"m_FlipY")?)?;
        let sprite=self.decode_sprite(id,flip_x,flip_y)?;
        let draw_mode=property(&obj,"m_DrawMode")?.as_i64().ok_or("Invalid SpriteRenderer draw mode")?;
        let size=if draw_mode!=0{vector(property(&obj,"m_Size")?,["x","y"])?}
        else{[f64::from(sprite.image.width())/sprite.pixels_per_unit,f64::from(sprite.image.height())/sprite.pixels_per_unit]};
        let colour=rgba(property(&obj,"m_Color")?)?;
        Ok(Some((sprite,size,colour)))
    }
    fn gear_art(&mut self,root:ObjectId,names:&[&str])->Result<Option<KeyArt>,String>{
        let mut best=None;let mut rank=usize::MAX;
        for node in self.walk_gameobjects(root)?{
            let leaf=node.path.last().map(String::as_str).unwrap_or("");
            let r=names.iter().position(|name|name.eq_ignore_ascii_case(leaf)).unwrap_or(names.len());
            if r>=rank{continue;}
            for component in node.components{
                if self.class_id(component)?!=212{continue;}
                let object=self.read(component)?;
                if self.resolve_value(component.cab,property(&object,"m_Sprite")?)?.is_some(){
                    best=Some(component);rank=r;break;
                }
            }
        }
        let Some(renderer)=best else{return Ok(None)};
        let Some((sprite,size,_))=self.renderer_sprite(renderer)? else{return Ok(None)};
        let transform=self.transform_of(renderer)?;
        let matrix=self.world_matrix(transform)?;
        let pose=KeyPose::from_sprite(matrix,size,sprite.pivot).map_err(|e|e.to_string())?;
        Ok(Some(KeyArt{image:Arc::new(sprite.image),pose:Some(pose)}))
    }
    fn read_gear_beam(&mut self,component:ObjectId)->Result<Option<KeyBeam>,String>{
        let owner=self.owner(component)?;
        let mut renderer=None;let mut transform=None;
        for id in self.components_of(owner)?{
            match self.class_id(id)?{212 if renderer.is_none()=>renderer=Some(id),4|224 if transform.is_none()=>transform=Some(id),_=>{}}
        }
        let Some(renderer)=renderer else{return Ok(None)};
        let Some((sprite,size,colour))=self.renderer_sprite(renderer)? else{return Ok(None)};
        let transform=self.read(transform.ok_or("Gear beam has no Transform")?)?;
        let position=vector(property(&transform,"m_LocalPosition")?,["x","y"])?;
        let scale=vector(property(&transform,"m_LocalScale")?,["x","y"])?;
        let height=size[1]*scale[1].abs();
        let pixels=(height*gear::SOURCE_SCALE*gear::LEGACY_SCALE).round_ties_even().max(1.0);
        if !pixels.is_finite()||pixels>8192.0||u64::from(sprite.image.width())*pixels as u64>16_777_216{return Err("Gear beam image size outside budget".into());}
        let image=imageops::resize(&sprite.image,sprite.image.width(),pixels as u32,imageops::FilterType::Lanczos3);
        let bottom=position[1]-height*sprite.pivot[1];
        let offset=((gear::HIT_Y-bottom)*gear::SOURCE_SCALE).round_ties_even();
        if !offset.is_finite()||offset.abs()>1_000_000.0{return Err("Invalid Gear beam offset".into());}
        Ok(Some(KeyBeam{image:Arc::new(image),offset:offset as i32,colour}))
    }
    fn gear_health_renderer(&mut self,hp:ObjectId,data:&UnityObject)->Result<Option<ObjectId>,String>{
        let Some(progress)=self.resolve_value(hp.cab,property(data,"m_spriteProgressBar")?)? else{return Ok(None)};
        let data=self.read(progress)?;
        self.resolve_value(progress.cab,property(&data,"m_spriteBar")?)
    }
    fn extract_gear_health(&mut self,controller:ObjectId)->Result<Option<(Arc<RgbaImage>,Option<HealthPlacement>)>,String>{
        let object=self.read(controller)?;
        let Some(value)=object.get("m_hp")else{return Ok(None)};
        let Some(hp)=self.resolve_value(controller.cab,value)? else{return Ok(None)};
        let data=self.read(hp)?;
        if !boolean(property(&data,"m_Enabled")?)?{return Ok(None);}
        let Some(renderer)=self.gear_health_renderer(hp,&data)? else{return Ok(None)};
        let Some((mut sprite,size,colour))=self.renderer_sprite(renderer)? else{return Ok(None)};
        tint(&mut sprite.image,colour);
        let transform=self.transform_of(renderer)?;
        let matrix=self.world_matrix(transform)?;
        let placement=HealthPlacement::from_sprite(&sprite.image,sprite.pivot,size[1],matrix).map_err(|e|e.to_string())?;
        Ok(Some((Arc::new(sprite.image),placement)))
    }
    pub fn extract_gear(&mut self,root:ObjectId,modes:&[usize],lr:bool)->Result<Gear,String>{
        if modes.is_empty(){return Err("No Gear target modes".into());}
        let mut required_modes=BTreeSet::new();
        for &mode in modes{for (source,_) in source_lanes(mode,lr).ok_or("Invalid Gear target mode")?{required_modes.insert(source);}}
        let mut gear=Gear::default();let mut controller=None;
        let nodes=self.walk_gameobjects(root)?;
        for node in nodes{
            let leaf=node.path.last().map(String::as_str).unwrap_or("");
            if leaf.eq_ignore_ascii_case("judgmentline")&&gear.line.is_none(){
                if let Some(id)=self.first_sprite(&node.components)?{
                    let art=self.decode_sprite_art(id)?;
                    gear.line=Some(Arc::new(original_notes::resized(&art.image,768).map_err(|e|e.to_string())?));
                }
            }
            if node.path.len()>=2&&node.path[node.path.len()-2]=="BgPanel"&&leaf=="BG"{
                if let Some(id)=self.first_sprite(&node.components)?{
                    let art=self.decode_sprite_art(id)?;
                    gear.colour=gear::background_colour(&art.image).map_err(|e|e.to_string())?;
                }
            }
            if controller.is_none()||node.path.len()==1{
                for &component in &node.components{
                    match self.script_name(component)?.as_deref(){
                        Some("SteamGearButtonsController")=>controller=Some(component),
                        Some("SteamGearControllerV2")=>{if let Some((image,placement))=self.extract_gear_health(component)?{gear.health=Some(image);gear.health_placement=placement;}},
                        _=>{}
                    }
                }
            }
        }
        let controller=controller.ok_or("SteamGearButtonsController not found")?;
        let object=self.read(controller)?;
        let rows=array(property(&object,"m_trackButtons")?)?;
        let mut by_track=HashMap::new();
        for row in rows{
            let key=(get_int(row,"m_keyMode")?,get_int(row,"m_trackId")?);
            if by_track.insert(key,row).is_some(){return Err("Duplicate Gear track binding".into());}
        }
        let mut cap_cache=HashMap::<(ObjectId,bool),Option<KeyArt>>::new();
        let mut beam_cache=HashMap::<ObjectId,Option<KeyBeam>>::new();
        for mode in required_modes{
            let tracks:&[i64]=match mode{
                4=>&[3,4,5,6],5=>&[3,4,5,6,7],6=>&[3,4,5,6,7,8],8=>&[10,3,4,5,6,7,8,11],
                _=>return Err("Unsupported Gear source mode".into()),
            };
            let mut keys=vec![];
            for &track in tracks{
                let Some(row)=by_track.get(&(mode as i64,track))else{keys.push(KeyPair::default());continue;};
                let mut pointer=|name:&str|->Result<Option<ObjectId>,String>{
                    if let Some(value)=row.as_object().and_then(|v|v.get(name)){self.resolve_value(controller.cab,value)}
                    else{Ok(None)}
                };
                let idle=pointer("m_btnDefault")?;
                let active=pointer("m_btnPressAnim")?;
                let beam=pointer("m_keyPressBarAnim")?;
                let active=active.map(|id|self.owner(id)).transpose()?;
                let mut pair=KeyPair::default();
                for (root,down) in [(idle,false),(active,true)]{
                    let Some(root)=root else{continue;};
                    let key=(root,down);
                    let art=if let Some(art)=cap_cache.get(&key){art.clone()}else{
                        let art=self.gear_art(root,if down{&["btn","hit","btnhit"]}else{&["btn","btndeco"]})?;
                        cap_cache.insert(key,art.clone());art
                    };
                    if down{pair.down=art;}else{pair.idle=art;}
                }
                if pair.idle.is_none()&&pair.down.is_none(){
                    let blank=KeyArt{image:Arc::new(RgbaImage::new(16,16)),pose:None};pair.idle=Some(blank.clone());pair.down=Some(blank);
                }
                if let Some(beam)=beam{
                    pair.beam=if let Some(art)=beam_cache.get(&beam){art.clone()}else{
                        let art=self.read_gear_beam(beam)?;beam_cache.insert(beam,art.clone());art
                    };
                }
                keys.push(pair);
            }
            gear.keys.insert(mode,keys);
        }
        Ok(gear)
    }
}


// Sprite geometry only; do not invoke a generic Mesh or scene importer.
fn read_sprite_mesh(rd:&UnityValue,little:bool)->Result<respect2mania::sprite_mesh::Mesh,String>{
    use respect2mania::sprite_mesh::{Channel,Mesh,SubMesh,decode_vertices,decode_triangles};
    let integer=|v:&UnityValue,k:&str|usize::try_from(get_int(v,k)?).map_err(|_|format!("Negative or excessive mesh field {k}"));
    let byte=|v:&UnityValue,k:&str|u8::try_from(get_int(v,k)?).map_err(|_|format!("Invalid mesh byte {k}"));
    let vertex=field(rd,"m_VertexData")?;
    let count=integer(vertex,"m_VertexCount")?;
    let channels=array(field(vertex,"m_Channels")?)?.iter().map(|v|Ok(Channel{
        stream:integer(v,"stream")?,offset:integer(v,"offset")?,format:byte(v,"format")?,dimension:byte(v,"dimension")?,
    })).collect::<Result<Vec<_>,String>>()?;
    let data=crate::bytes(field(vertex,"m_DataSize")?)?;
    let (positions,uv)=decode_vertices(&channels,count,&data,little).map_err(|e|e.to_string())?;
    let submeshes=array(field(rd,"m_SubMeshes")?)?.iter().map(|v|Ok(SubMesh{
        first_byte:integer(v,"firstByte")?,index_count:integer(v,"indexCount")?,topology:byte(v,"topology")?,
        base_vertex:if field(v,"baseVertex").is_ok(){integer(v,"baseVertex")?}else{0},
    })).collect::<Result<Vec<_>,String>>()?;
    let indices=crate::bytes(field(rd,"m_IndexBuffer")?)?;
    let triangles=decode_triangles(&indices,&submeshes,count,little).map_err(|e|e.to_string())?;
    Ok(Mesh{positions,uv,triangles})
}

#[path="idle_decorations.rs"]
mod idle_decorations;
pub(crate) use idle_decorations::DecorationSource;
pub use idle_decorations::{GearKeys, GearScene, KeyLight, SideAlarm, SideSettings};
#[path = "legacy_clips.rs"]
mod legacy_clips;
#[path="original_health.rs"]
mod original_health;
#[path = "original_score.rs"]
mod original_score;
#[path = "sprite_scene.rs"]
mod sprite_scene;
#[path = "original_note_scene.rs"]
mod original_note_scene;
pub use original_note_scene::{NoteColours, OriginalNoteScene, OriginalStage, StageFrame, StageOverlays, TriggerColour};
#[path = "original_effects.rs"]
mod original_effects;
pub use original_effects::{HudDisplay, PreviewEffects, SourceCoolbombs, SourceJudgements};
#[path = "original_fever.rs"]
mod original_fever;
pub use original_fever::SourceFever;
#[path = "result_accents.rs"]
mod result_accents;
#[path = "sprite_overlay.rs"]
mod sprite_overlay;
pub use sprite_overlay::SpriteOverlay;
#[path = "result_particles.rs"]
mod result_particles;
#[path = "gear_fog.rs"]
mod gear_fog;
pub use result_particles::ResultEmitter;
#[path = "result_interlude.rs"]
mod result_interlude;
pub use result_interlude::{RankFrames, ResultBadge, ResultPose, ResultRing, ResultScene, ResultWidget};
#[path = "stage_interlude.rs"]
mod stage_interlude;
pub use stage_interlude::{ClearPose, CountdownArt, CountdownPose, ResumeCountdown, StageClear, StageInterludes};
#[path = "stage_opening.rs"]
mod stage_opening;
pub use stage_opening::{Eyecatch, StageOpening};
#[path = "stage_awards.rs"]
mod stage_awards;
pub use stage_awards::StageAwards;
#[path = "original_timing.rs"]
mod original_timing;
pub use original_timing::{SourceTimingHud, TimingPreset, TimingSettings, TimingStyle};

#[path = "thumbnails.rs"]
mod thumbnails;
pub use thumbnails::{NoteShape, Thumbnail};

#[path = "gear_variants.rs"]
mod gear_variants;
pub use gear_variants::GearVariant;
#[path = "preview_random.rs"]
mod preview_random;

#[path = "muse_dash.rs"]
mod muse_dash;
