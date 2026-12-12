//! Shared, explicit skin export component selection for CLI and native GUI.
use crate::AssetStore;
use respect2mania::{catalog::{self,Catalog},osk::Skin,skin_effects,gear};
use std::path::Path;

#[derive(Clone,Debug)]
pub struct Components{
    pub gear:Option<String>,
    pub djmax_8k_lr:bool,
    pub stage_lights:bool,
    pub decorations:bool,
    pub animate_sides:bool,
    pub judgement:Option<String>,
    pub coolbomb:Option<String>,
    pub combo:Option<String>,
    pub hit_explosions:bool,
}
impl Default for Components{
    fn default()->Self{Self{gear:None,djmax_8k_lr:false,stage_lights:true,decorations:false,animate_sides:false,judgement:None,coolbomb:None,combo:None,hit_explosions:true}}
}
impl Components{
    pub fn needs_assets(&self)->bool{
        self.decorations||self.gear.is_some()||self.judgement.is_some()||self.combo.is_some()||(self.hit_explosions&&self.coolbomb.is_some())
    }
    pub fn apply(&self,store:&mut AssetStore,aa:&Path,catalog:&Catalog,skin:&mut Skin)->Result<Vec<String>,String>{
        let mut warnings=Vec::new();
        if self.decorations&&self.gear.is_none(){return Err("Select a Gear before exporting its idle decorations".into());}
        if let Some(name)=self.gear.as_deref(){
            let asset=catalog.get("gear").and_then(|v|v.iter().find(|a|a.name==name)).ok_or("Selected Gear not found")?;
            let root=store.load_prefab(aa,asset)?;
            let modes=skin.rows.iter().map(|(mode,_)|*mode).collect::<Vec<_>>();
            let source=store.extract_gear(root,&modes,self.djmax_8k_lr)?;
            if self.decorations{
                let (decos,issues)=store.extract_idle_decorations(root)?;
                warnings.extend(issues);
                if decos.is_empty(){warnings.push("No idle decoration artwork matched this Gear".into());}
                let upscroll=skin.rows.iter().any(|(_,row)|row.iter().any(|(k,v)|k=="UpsideDown"&&v=="1"));
                warnings.extend(respect2mania::stage_layout::apply(skin,&source,&decos,self.djmax_8k_lr,self.stage_lights,self.animate_sides,upscroll).map_err(|e|e.to_string())?);
            }else{
                warnings.extend(gear::apply_gear(skin,&source,self.djmax_8k_lr,self.stage_lights).map_err(|e|e.to_string())?);
            }
        }else if !self.stage_lights{gear::disable_stage_lights(skin);}
        if let Some(name)=self.judgement.as_deref(){
            let asset=catalog.get("judgement").and_then(|v|v.iter().find(|a|a.name==name)).ok_or("Selected judgement not found")?;
            let root=store.load_prefab(aa,asset)?;
            let source=store.extract_judgements(root)?;
            for missing in skin_effects::add_judgements(skin,&source).map_err(|e|e.to_string())?{
                warnings.push(format!("Judgement {missing} missing; osu! uses its default image"));
            }
        }
        if !self.hit_explosions{skin_effects::disable_hit_explosions(skin);}
        else if let Some(name)=self.coolbomb.as_deref(){
            let all=catalog::read_skin_sources(aa).map_err(|e|e.to_string())?;
            let asset=all.iter().find(|a|a.category=="coolbomb"&&a.name==name)
                .or_else(||catalog.get("coolbomb").and_then(|v|v.iter().find(|a|a.name==name))).ok_or("Selected Coolbomb not found")?;
            let root=store.load_prefab(aa,asset)?;
            let effect=store.extract_coolbomb(root)?;
            skin_effects::add_coolbomb(skin,&effect).map_err(|e|e.to_string())?;
        }
        if let Some(name)=self.combo.as_deref(){
            let asset=catalog.get("combo").and_then(|v|v.iter().find(|a|a.name==name)).ok_or("Selected combo font not found")?;
            let root=store.load_prefab(aa,asset)?;
            let glyphs=store.extract_combo_digits(root)?;
            skin_effects::add_combo(skin,&glyphs).map_err(|e|e.to_string())?;
        }
        Ok(warnings)
    }
}
