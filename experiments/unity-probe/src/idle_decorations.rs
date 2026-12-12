//! Idle Gear decoration extraction; event clips and material variants remain explicit limitations.
use super::*;
use respect2mania::{decoration::{self,AnimatedLayer,BeatOpacity,Decorations,FrameArt,Slot,Timing,MaskMode,StaticMask},
    scene_render::{Blend,Bounds,Layer,Slice}};
use std::collections::{BTreeMap,BTreeSet};

fn optional_bool(obj:&UnityObject,key:&str,fallback:bool)->Result<bool,String>{
    obj.get(key).map(boolean).transpose().map(|v|v.unwrap_or(fallback))
}
fn optional_integer(obj:&UnityObject,key:&str,fallback:i64)->Result<i64,String>{
    obj.get(key).map(|v|v.as_i64().ok_or_else(||format!("Invalid integer {key}"))).transpose().map(|v|v.unwrap_or(fallback))
}
#[derive(Default)]
struct Bindings{
    hidden:HashSet<ObjectId>, omitted:HashSet<ObjectId>,
    beat_rates:HashMap<ObjectId,f64>, beat_alpha:HashMap<ObjectId,BeatOpacity>,
    triggered:HashSet<ObjectId>, clip_rates:HashSet<ObjectId>, warnings:BTreeSet<String>,
}
impl AssetStore{
    fn owner_or_object(&mut self,id:ObjectId)->Result<ObjectId,String>{
        if self.class_id(id)?==1{Ok(id)}else{self.owner(id)}
    }
    fn material_blend(&mut self,renderer:ObjectId,obj:&UnityObject)->Result<Blend,String>{
        let Some(mats)=obj.get("m_Materials")else{return Ok(Blend::Over)};
        let Some(ptr)=array(mats)?.first()else{return Ok(Blend::Over)};
        let Some(material)=self.resolve_value(renderer.cab,ptr)?else{return Ok(Blend::Over)};
        let data=self.read(material)?;
        let Some(ptr)=data.get("m_Shader")else{return Ok(Blend::Over)};
        let Some(shader)=self.resolve_value(material.cab,ptr)?else{return Ok(Blend::Over)};
        let data=self.read(shader)?;
        let name=data.get("m_ParsedForm").and_then(|v|v.as_object()).and_then(|v|v.get("m_Name")).and_then(UnityValue::as_str)
            .or_else(||data.get("m_Name").and_then(UnityValue::as_str)).unwrap_or("");
        Ok(if name.contains("Additive")||name=="Steam/SteamGearScreen"{Blend::Add}else{Blend::Over})
    }
    fn idle_bindings(&mut self,root:&GameNode)->Result<Bindings,String>{
        let mut b=Bindings::default();
        for &id in &root.components{
            let Some(name)=self.script_name(id)?else{continue;};
            let data=self.read(id)?;
            match name.as_str(){
                "SteamGearButtonsController"=>{
                    if let Some(rows)=data.get("m_buttonRoots"){
                        for row in array(rows)?{
                            if let Some(owner)=self.resolve_value(id.cab,field(row,"m_root")?)?{b.hidden.insert(self.owner_or_object(owner)?);}
                        }
                    }
                    for row in array(property(&data,"m_trackButtons")?)?{
                        for key in ["m_btnDefault","m_btnPressAnim","m_keyPressBarAnim"]{
                            if let Some(ptr)=row.as_object().and_then(|r|r.get(key)){
                                if let Some(owner)=self.resolve_value(id.cab,ptr)?{b.hidden.insert(self.owner_or_object(owner)?);}
                            }
                        }
                    }
                },
                "SteamGearControllerV2"=>{
                    for key in ["m_backgroundSprite","m_backgroundCover","m_faderIcon","m_chaosIcon","m_mixupIcon"]{
                        if let Some(ptr)=data.get(key){if let Some(renderer)=self.resolve_value(id.cab,ptr)?{b.omitted.insert(renderer);}}
                    }
                    if let Some(hp)=data.get("m_hp"){
                        if let Some(hp)=self.resolve_value(id.cab,hp)?{
                            let hp_data=self.read(hp)?;
                            if let Some(ptr)=hp_data.get("m_spriteProgressBar"){
                                if let Some(progress)=self.resolve_value(hp.cab,ptr)?{
                                    let data=self.read(progress)?;
                                    if let Some(ptr)=data.get("m_spriteBar"){
                                        if let Some(renderer)=self.resolve_value(progress.cab,ptr)?{b.omitted.insert(renderer);}
                                    }
                                }
                            }
                        }
                    }
                },
                "SteamGearBeatSensingContoller"=>{
                    if let Some(rows)=data.get("m_spriteAnims"){
                        for row in array(rows)?{
                            let rate=number(field(row,"BeatPerMeasure")?)?;
                            if rate>0.0{if let Some(anim)=self.resolve_value(id.cab,field(row,"SpriteAnim")?)?{b.beat_rates.insert(anim,rate);}}
                        }
                    }
                    if let Some(rows)=data.get("m_animatedAlpha"){
                        for row in array(rows)?{
                            let rate=number(field(row,"BeatPerMeasure")?)?;let mode=get_int(row,"PlayMode")?;
                            if rate<=0.0||!(0..=3).contains(&mode){continue;}
                            if let Some(alpha)=self.resolve_value(id.cab,field(row,"SpriteRendererAnimatedAlpha")?)?{
                                let obj=self.read(alpha)?;
                                if optional_bool(&obj,"m_Enabled",true)?{
                                    let go=required(self.resolve_value(alpha.cab,property(&obj,"m_GameObject")?)?,"beat alpha owner")?;
                                    b.beat_alpha.insert(go,BeatOpacity{cycles_per_measure:rate,mode:mode as u8});
                                }
                            }
                        }
                    }
                    if let Some(rows)=data.get("m_animations"){
                        for row in array(rows)?{
                            if number(field(row,"BeatPerMeasure")?)?>0.0{
                                if let Some(anim)=self.resolve_value(id.cab,field(row,"Anim")?)?{b.clip_rates.insert(anim);}
                            }
                        }
                    }
                },
                "SteamGearFeverSensingController"=>{
                    if let Some(rows)=data.get("m_spriteAnimators"){for row in array(rows)?{if let Some(anim)=self.resolve_value(id.cab,row)?{b.triggered.insert(anim);}}}
                },
                "SteamGearJudgSensingController"=>{
                    if let Some(rows)=data.get("m_typeSpriteAnims"){for row in array(rows)?{if let Some(anim)=self.resolve_value(id.cab,field(row,"SpriteAnim")?)?{b.triggered.insert(anim);}}}
                },
                "SteamGearFirsttKissExFunction"|"SteamGirlsFrontierFxFunction"|"SteamGearSongDetectSpriteRenderer"=>{
                    b.warnings.insert(format!("Original variant controller {name} is not yet reproduced; authored idle variant only"));
                },
                _=>{}
            }
        }
        Ok(b)
    }
    fn read_static_mask(&mut self,id:ObjectId)->Result<Option<StaticMask>,String>{
        let obj=self.read(id)?;
        if !optional_bool(&obj,"m_Enabled",true)?{return Ok(None);}
        let Some(sprite_id)=self.resolve_value(id.cab,property(&obj,"m_Sprite")?)?else{return Ok(None)};
        let sprite=self.decode_sprite(sprite_id,false,false)?;
        let cutoff=number(property(&obj,"m_MaskAlphaCutoff")?)?;
        let pixels=decoration::threshold_mask(&sprite.image,cutoff).map_err(|e|e.to_string())?;
        let w=f64::from(pixels.width())/sprite.pixels_per_unit;
        let h=f64::from(pixels.height())/sprite.pixels_per_unit;
        let transform=self.transform_of(id)?;let matrix=self.world_matrix(transform)?;
        let sorting_range=if optional_bool(&obj,"m_IsCustomRangeActive",false)?{
            let back=i32::try_from(optional_integer(&obj,"m_BackSortingOrder",0)?).map_err(|_|"Invalid mask back order")?;
            let front=i32::try_from(optional_integer(&obj,"m_FrontSortingOrder",0)?).map_err(|_|"Invalid mask front order")?;
            Some((back,front))
        }else{None};
        let rect=Bounds{left:-sprite.pivot[0]*w,bottom:-sprite.pivot[1]*h,right:(1.0-sprite.pivot[0])*w,top:(1.0-sprite.pivot[1])*h};
        Ok(Some(StaticMask{layer:Layer{image:Arc::new(pixels),matrix,rect,order:0,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None},sorting_range}))
    }
    pub fn extract_idle_decorations(&mut self,root:ObjectId)->Result<(Decorations,Vec<String>),String>{
        self.extract_decorations(root, false)
    }

    pub(crate) fn extract_decorations(&mut self, root: ObjectId, still: bool) -> Result<(Decorations, Vec<String>), String> {
        let nodes=self.walk_gameobjects(root)?;
        let mut b=self.idle_bindings(nodes.first().ok_or("Empty Gear decoration prefab")?)?;
        let mut layers=BTreeMap::<Slot,Vec<AnimatedLayer>>::new();
        let mut modes=BTreeMap::<Slot,Vec<MaskMode>>::new();let mut masks=Vec::<StaticMask>::new();
        let mut legacy_clip_owners=HashSet::new();
        let mut sprite_cache=HashMap::<(ObjectId,bool,bool),FrameArt>::new();
        for node in nodes{
            if b.hidden.contains(&node.id)||node.parent.is_some_and(|p|b.hidden.contains(&p)){b.hidden.insert(node.id);continue;}
            let go=self.read(node.id)?;
            if !optional_bool(&go,"m_IsActive",true)?{b.hidden.insert(node.id);continue;}
            if node.parent.is_some_and(|p|legacy_clip_owners.contains(&p)){legacy_clip_owners.insert(node.id);}
            for &id in &node.components{
                if self.class_id(id)?==111{
                    let clip=self.read(id)?;
                    if optional_bool(&clip,"m_Enabled",true)?&&(optional_bool(&clip,"m_PlayAutomatically",false)?||b.clip_rates.contains(&id)){legacy_clip_owners.insert(node.id);}
                }
            }
            for &id in &node.components{
                if self.class_id(id)?==331{
                    if let Some(mask)=self.read_static_mask(id)?{
                        if legacy_clip_owners.contains(&node.id){b.warnings.insert("Animated SpriteMask uses its authored idle pose; motion not yet baked".into());}
                        masks.push(mask);
                    }
                }
            }
            if node.path.len()<3||!matches!(node.path[1].as_str(),"GearPanel"|"FgPanel"){continue;}
            let mut animators=HashMap::new();
            for &animator in &node.components{
                if self.script_name(animator)?.as_deref()!=Some("SpriteAnimator"){continue;}
                if b.triggered.contains(&animator){continue;}
                let object=self.read(animator)?;
                let beat=b.beat_rates.get(&animator).copied();
                let automatic=optional_bool(&object,"m_playAutomatically",false)?;
                let fps=object.get("m_fps").map(number).transpose()?.unwrap_or(0.0);
                if beat.is_none()&&(!automatic||fps<=0.0){continue;}
                let Some(target)=self.resolve_value(animator.cab,property(&object,"m_targetSprite")?)?else{continue};
                let Some(frames)=object.get("m_sprites")else{continue};
                let frames=array(frames)?;
                if frames.is_empty(){continue;}
                if frames.len()>MAX_FRAMES{return Err("Decoration SpriteAnimator frame budget exceeded".into());}
                let pointers=frames.iter().map(|ptr|self.resolve_value(animator.cab,ptr)).collect::<Result<Vec<_>,_>>()?;
                let timing=if let Some(rate)=beat{Timing::Beat{cycles_per_measure:rate}}else{Timing::Automatic{fps,looping:optional_bool(&object,"m_looping",false)?}};
                animators.insert(target,(pointers,timing));
            }
            let mut alpha=b.beat_alpha.get(&node.id).copied();
            for &renderer in &node.components{
                if b.omitted.contains(&renderer)||self.class_id(renderer)?!=212{continue;}
                let object=self.read(renderer)?;
                if !optional_bool(&object,"m_Enabled",true)?||optional_integer(&object,"m_SortingLayerID",0)?!=0{continue;}
                let Some((sprite,size,colour))=self.renderer_sprite(renderer)?else{continue};
                if size.iter().any(|v|!v.is_finite()||*v<=0.0){continue;}
                let transform=self.transform_of(renderer)?;
                let matrix=self.world_matrix(transform)?;
                let rect=Bounds{left:-sprite.pivot[0]*size[0],bottom:-sprite.pivot[1]*size[1],right:(1.0-sprite.pivot[0])*size[0],top:(1.0-sprite.pivot[1])*size[1]};
                let Some(slot)=decoration::classify(&node.path,rect.transformed(matrix))else{continue};
                if legacy_clip_owners.contains(&node.id){b.warnings.insert("Automatic legacy AnimationClip motion not baked; authored idle pose used".into());}
                let mask_mode=match optional_integer(&object,"m_MaskInteraction",0)?{
                    0=>MaskMode::None,1=>MaskMode::Inside,2=>MaskMode::Outside,
                    _=>return Err(format!("Unknown SpriteMask interaction at {}",node.path.join("/"))),
                };
                let draw_mode=optional_integer(&object,"m_DrawMode",0)?;
                let slice=(draw_mode==1).then_some(Slice{border:sprite.border,units:sprite.pixels_per_unit});
                let order=i32::try_from(optional_integer(&object,"m_SortingOrder",0)?).map_err(|_|"Invalid decoration sorting order")?;
                let blend=self.material_blend(renderer,&object)?;
                let flip_x=boolean(property(&object,"m_FlipX")?)?;let flip_y=boolean(property(&object,"m_FlipY")?)?;
                let base_frame=FrameArt{image:Arc::new(sprite.image),pivot:sprite.pivot,slice};
                let mut frames=vec![];let mut timing=Timing::Static;
                if let Some((pointers,kind))=animators.remove(&renderer){
                    timing=kind;
                    for id in pointers{
                        let Some(id)=id else{frames.push(base_frame.clone());continue};
                        let key=(id,flip_x,flip_y);
                        let frame=if let Some(frame)=sprite_cache.get(&key){frame.clone()}else{
                            let decoded=self.decode_sprite(id,flip_x,flip_y)?;
                            let frame=FrameArt{image:Arc::new(decoded.image),pivot:decoded.pivot,slice:(draw_mode==1).then_some(Slice{border:decoded.border,units:decoded.pixels_per_unit})};
                            sprite_cache.insert(key,frame.clone());frame
                        };
                        frames.push(frame);
                    }
                }
                let layer=Layer{image:base_frame.image,matrix,rect,order,colour,blend,slice,clip_bottom:None};
                layers.entry(slot).or_default().push(AnimatedLayer{base:layer,frames,timing,opacity:alpha.take()});
                modes.entry(slot).or_default().push(mask_mode);
            }
        }
        let mut result=Decorations::new();
        for (slot,source) in layers{
            if let Some(baked)=decoration::bake_slot_masked(slot,&source,&modes[&slot],&masks,still).map_err(|e|format!("{} decoration: {e}",slot.name()))?{result.insert(slot,baked);}
        }
        Ok((result,b.warnings.into_iter().collect()))
    }
}
