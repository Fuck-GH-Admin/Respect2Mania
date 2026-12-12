//! Shared, explicit skin export component selection for CLI and native GUI.
use crate::AssetStore;
use respect2mania::{catalog::{self,Catalog},osk::Skin,skin_effects};
use std::{path::Path,collections::{BTreeMap,BTreeSet}};
use respect2mania::decoration::{Decorations,Slot};

#[derive(Clone,Debug,PartialEq,Eq,Default)]
pub enum DecorationChoice{#[default] Follow,Off,Gear(String)}
impl DecorationChoice{
    pub fn parse(name:&str)->Self{match name{"follow"=>Self::Follow,"none"=>Self::Off,_=>Self::Gear(name.to_owned())}}
    pub fn label(&self)->&str{match self{Self::Follow=>"Follow Gear",Self::Off=>"None",Self::Gear(name)=>name}}
    pub fn source<'a>(&'a self,gear:Option<&'a str>)->Option<&'a str>{match self{Self::Follow=>gear,Self::Off=>None,Self::Gear(name)=>Some(name)}}
}
pub const DECORATION_SLOTS:[Slot;3]=[Slot::Left,Slot::Right,Slot::Bottom];
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Components{
    pub gear:Option<String>,
    pub djmax_8k_lr:bool,
    pub stage_lights:bool,
    pub decorations:bool,
    pub animate_sides:bool,
    pub decoration_choices:[DecorationChoice;3],
    pub native_health:bool,
    pub judgement:Option<String>,
    pub coolbomb:Option<String>,
    pub combo:Option<String>,
    pub hit_explosions:bool,
}
impl Default for Components{
    fn default()->Self{Self{gear:None,djmax_8k_lr:false,stage_lights:true,decorations:true,animate_sides:false,decoration_choices:std::array::from_fn(|_|DecorationChoice::Follow),native_health:true,judgement:None,coolbomb:None,combo:None,hit_explosions:true}}
}
impl Components{
    pub fn needs_assets(&self)->bool{
        let has_decoration = self.decorations && self.decoration_choices.iter().any(|choice| choice.source(self.gear.as_deref()).is_some());
        has_decoration || self.gear.is_some() || self.judgement.is_some() || self.combo.is_some() || (self.hit_explosions && self.coolbomb.is_some())
    }
    pub fn apply(&self,store:&mut AssetStore,aa:&Path,catalog:&Catalog,skin:&mut Skin)->Result<Vec<String>,String>{
        self.apply_with_decoration_sampling(store, aa, catalog, skin, false)
    }

    pub fn apply_for_preview(&self, store: &mut AssetStore, aa: &Path, catalog: &Catalog, skin: &mut Skin) -> Result<Vec<String>, String> {
        self.apply_with_decoration_sampling(store, aa, catalog, skin, true)
    }

    fn apply_with_decoration_sampling(&self, store: &mut AssetStore, aa: &Path, catalog: &Catalog, skin: &mut Skin, still: bool) -> Result<Vec<String>, String> {
        let mut warnings=Vec::new();
        let mut gear=if let Some(name)=self.gear.as_deref(){
            let asset=catalog.get("gear").and_then(|v|v.iter().find(|a|a.name==name)).ok_or("Selected Gear not found")?;
            let root=store.load_prefab(aa,asset)?;
            let modes=skin.rows.iter().map(|(mode,_)|*mode).collect::<Vec<_>>();
            Some(store.extract_gear(root,&modes,self.djmax_8k_lr)?)
        }else{None};
        let mut decos=Decorations::new();
        let mut matching=BTreeSet::new();
        if self.decorations{
            let mut baked=BTreeMap::<String,Decorations>::new();
            for (slot,choice) in DECORATION_SLOTS.into_iter().zip(&self.decoration_choices){
                let Some(name)=choice.source(self.gear.as_deref())else{continue};
                if !baked.contains_key(name){
                    let asset=catalog.get("gear").and_then(|v|v.iter().find(|a|a.name==name)).ok_or_else(||format!("Selected decoration Gear {name} not found"))?;
                    let root=store.load_prefab(aa,asset)?;
                    let (layers,issues)=store.extract_decorations(root, still)?;
                    warnings.extend(issues.into_iter().map(|warning|format!("{name}: {warning}")));
                    baked.insert(name.to_owned(),layers);
                }
                if let Some(art)=baked[name].get(&slot){
                    decos.insert(slot,art.clone());
                    if Some(name)==self.gear.as_deref(){matching.insert(slot);}
                }else{warnings.push(format!("{name}: no {} decoration artwork",slot.name()));}
            }
        }
        if let Some(gear) = &mut gear {
            if gear.health_placement.as_ref().is_some_and(|placement| {
                placement.slots.iter().any(|slot| !matching.contains(slot))
            }) {
                gear.health_placement = None;
            }
        }
        let upscroll=skin.rows.iter().any(|(_,row)|row.iter().any(|(k,v)|k=="UpsideDown"&&v=="1"));
        warnings.extend(respect2mania::stage_layout::apply_optional_gear(skin,gear.as_ref(),&decos,self.djmax_8k_lr,self.stage_lights,self.animate_sides,upscroll,self.native_health).map_err(|e|e.to_string())?);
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
