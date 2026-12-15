//! Legacy osu!mania stage placement for baked Unity decoration slots.
use crate::{decoration::{self,BakedSlot,Decorations,PackedFrame,Slot},gear::{self,Gear,LEGACY_SCALE,STAGE_HEIGHT,FIXED_HIT_POSITION},layout::column_widths,osk::Skin};
use image::{Rgba,RgbaImage,imageops::{self,FilterType}};
use std::{collections::{BTreeMap,HashMap},io,sync::Arc};
const DENSITY:u32=2;
const MAX_BYTES:usize=256*1024*1024;
// Match the legacy exporter threshold before a large animation needs ZIP64.
const LEGACY_ARCHIVE_LIMIT: u64 = 0x7fff_ffff;
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,s)}
fn dim(v:f64)->io::Result<u32>{
    if !v.is_finite()||v<0.0||v>8192.0{return Err(invalid("Stage layout dimension outside limit"));}
    Ok(v.round_ties_even()as u32)
}
fn canvas(w:u32,h:u32)->io::Result<RgbaImage>{
    if w==0||h==0||w>8192||h>8192||u64::from(w)*u64::from(h)>16_777_216{return Err(invalid("Stage layout pixel budget exceeded"));}
    Ok(RgbaImage::new(w,h))
}
fn resize(image:&RgbaImage,w:u32,h:u32)->io::Result<RgbaImage>{
    if w==0||h==0||w>8192||h>8192||u64::from(w)*u64::from(h)>16_777_216{return Err(invalid("Stage resize outside budget"));}
    Ok(if image.dimensions()==(w,h){image.clone()}else{imageops::resize(image,w,h,FilterType::Lanczos3)})
}
fn row_set(row:&mut Vec<(String,String)>,key:&str,value:&str){
    if let Some((_,old))=row.iter_mut().find(|(k,_)|k==key){*old=value.to_owned();}
    else{row.push((key.to_owned(),value.to_owned()));}
}
const FRAMES_PER_SECOND: f64 = 60.0;
const SHORT_LOOP_FRAMES: usize = 8 * 60;

fn frame_index(i:usize,count:usize,period:f64,seq:&BakedSlot)->usize{
    let own=(seq.frames.len()as f64*FRAMES_PER_SECOND/seq.fps).max(1.0);
    let repeats=(period/own).round_ties_even().max(1.0);
    ((i as f64*repeats*seq.frames.len()as f64/count as f64)as usize)%seq.frames.len()
}
fn representative(seq:&BakedSlot)->Arc<PackedFrame>{
    seq.frames.iter().find(|f|f.alpha.is_some()).unwrap_or(&seq.frames[0]).clone()
}
fn still(seq:&BakedSlot)->BakedSlot{
    let mut copy=seq.clone();copy.frames=vec![representative(seq)];copy
}
fn legacy_frame_count(period: f64) -> io::Result<usize> {
    let count = period.round_ties_even().max(1.0);
    if !count.is_finite() || count > 216_000.0 {
        return Err(invalid("Stage export frame count exceeds budget"));
    }
    Ok(count as usize)
}

fn store(skin:&mut Skin,name:&str,frames:&[Arc<PackedFrame>],fps:f64,hd:bool)->io::Result<()>{
    if frames.is_empty()||!fps.is_finite()||fps<=0.0{return Err(invalid("Empty or invalid stage sequence"));}
    let count=if frames.len()==1{1}else{legacy_frame_count(frames.len() as f64 * FRAMES_PER_SECOND / fps)?};
    let mut sd=HashMap::<*const PackedFrame,Arc<Vec<u8>>>::new();
    let mut bytes=0usize;
    for i in 0..count{
        let frame=&frames[i*frames.len()/count];
        let prefix=if count==1{name.to_owned()}else{format!("{name}-{i}")};
        if hd{
            skin.encoded_images.insert(format!("{prefix}@2x.png"),frame.png.clone());
            let key=Arc::as_ptr(frame);
            if !sd.contains_key(&key){
                let image=frame.decode()?;
                let w=(image.width()as f64/2.0).round_ties_even().max(1.0)as u32;
                let h=(image.height()as f64/2.0).round_ties_even().max(1.0)as u32;
                let packed=PackedFrame::encode(&resize(&image,w,h)?)?;
                bytes=bytes.checked_add(packed.png.len()).filter(|n|*n<=MAX_BYTES).ok_or_else(||invalid("Stage SD image budget exceeded"))?;
                sd.insert(key,packed.png);
            }
            skin.encoded_images.insert(format!("{prefix}.png"),sd[&key].clone());
        }else{skin.encoded_images.insert(format!("{prefix}.png"),frame.png.clone());}
    }
    Ok(())
}
fn compact_large_foregrounds(skin: &mut Skin, limit: u64) -> bool {
    let mut archive_size: u64 = skin.encoded_images.values().map(|png| png.len() as u64).sum();
    if archive_size < limit { return false; }
    let names: std::collections::HashSet<&str> = skin.rows.iter().flat_map(|(_, row)| {
        row.iter().filter_map(|(key, value)| (key == "StageBottom").then_some(value.as_str()))
    }).collect();
    let mut sequences = BTreeMap::<&str, (u64, Vec<String>)>::new();
    for (name, png) in &skin.encoded_images {
        let Some(stem) = name.strip_suffix("@2x.png") else { continue; };
        let Some((prefix, frame)) = stem.rsplit_once('-') else { continue; };
        if !names.contains(prefix) || frame.parse::<u32>().is_err()
            || !skin.encoded_images.contains_key(&format!("{stem}.png")) {
            continue;
        }
        let sequence = sequences.entry(prefix).or_default();
        sequence.0 += png.len() as u64;
        sequence.1.push(name.clone());
    }
    let mut sequences: Vec<_> = sequences.into_values().collect();
    sequences.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    let mut reduced = false;
    for (size, names) in sequences {
        for name in names { skin.encoded_images.remove(&name); }
        reduced = true;
        archive_size -= size;
        if archive_size < limit { break; }
    }
    reduced
}

fn pad_side(seq: &BakedSlot, source_bottom: f64) -> io::Result<BakedSlot> {
    let mut result = seq.clone();
    result.pad_bottom(dim(seq.bounds.bottom - source_bottom)?)?;
    Ok(result)
}
fn wrap_down(image:&RgbaImage,shift:u32)->io::Result<RgbaImage>{
    let n=shift%image.height();
    if n==0{return Ok(image.clone());}
    let mut out=canvas(image.width(),image.height())?;
    for y in 0..image.height(){
        let dest=(y+n)%image.height();
        imageops::replace(&mut out,&imageops::crop_imm(image,0,y,image.width(),1).to_image(),0,i64::from(dest));
    }
    Ok(out)
}
fn clear_box(image:&mut RgbaImage,x:i64,y:i64,w:u32,h:u32){
    let left=x.max(0).min(i64::from(image.width()))as u32;
    let top=y.max(0).min(i64::from(image.height()))as u32;
    let right=(x+i64::from(w)).max(0).min(i64::from(image.width()))as u32;
    let bottom=(y+i64::from(h)).max(0).min(i64::from(image.height()))as u32;
    for y in top..bottom{for x in left..right{image.put_pixel(x,y,Rgba([0;4]));}}
}
fn crop_with_padding(image:&RgbaImage,x:i64,y:i64,w:u32,h:u32)->io::Result<RgbaImage>{
    let mut out=canvas(w,h)?;imageops::replace(&mut out,image,-x,-y);Ok(out)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
struct Layout{width:u32,gear_width:u32,footer:Option<(u32,u32,u32,u32)>,key:Option<(u32,u32)>,hint:bool,upscroll:bool}
struct Foreground {
    frames: Vec<Arc<PackedFrame>>,
    fps: f64,
    backdrop: Option<Arc<RgbaImage>>,
    source_width: u32,
    density: u32,
}

fn standard_resolution(image: &RgbaImage) -> io::Result<RgbaImage> {
    let half = |dimension: u32| (f64::from(dimension) / 2.0).round_ties_even().max(1.0) as u32;
    resize(image, half(image.width()), half(image.height()))
}
fn footer_projection(frame:&PackedFrame,layout:Layout)->io::Result<RgbaImage>{
    let (w,h,pad,overlap)=layout.footer.ok_or_else(||invalid("Footer layout missing"))?;
    let w=w*DENSITY;let h=h*DENSITY;let pad=pad*DENSITY;
    let mut image=canvas(w,h+pad)?;
    let art=resize(&frame.decode()?,w,h)?;
    imageops::replace(&mut image,&art,0,if layout.upscroll{i64::from(pad)}else{0});
    if overlap>0{
        let cut_width=layout.width*DENSITY;
        let thickness=(overlap+1).saturating_mul(DENSITY).min(image.height());
        let x=(i64::from(image.width())-i64::from(cut_width)).div_euclid(2);
        let y=if layout.upscroll{image.height()-thickness}else{0};
        clear_box(&mut image,x,i64::from(y),cut_width,thickness);
    }
    Ok(image)
}
fn band_box(image:&RgbaImage,layout:Layout,band:(u32,u32))->(i64,i64,u32,u32){
    let (top,bottom)=if layout.upscroll{(STAGE_HEIGHT-band.1,STAGE_HEIGHT-band.0)}else{band};
    let origin=if layout.upscroll{0}else{i64::from(STAGE_HEIGHT*DENSITY)-i64::from(image.height())};
    let width=layout.width*DENSITY;
    ((i64::from(image.width())-i64::from(width)).div_euclid(2),i64::from(top*DENSITY)-origin,width,(bottom-top)*DENSITY)
}
struct SideProjection {
    source: BakedSlot,
    width: u32,
    overlap: u32,
    projected: Option<(usize, RgbaImage)>,
}

impl SideProjection {
    fn left(&self, slot: Slot, field_width: u32, margin: u32) -> i64 {
        if slot == Slot::Left {
            i64::from(margin) - i64::from(self.width - self.overlap)
        } else {
            i64::from(margin) + i64::from(field_width) - i64::from(self.overlap)
        }
    }
}

/// Reuses the legacy stage layout and frame selection for export and live preview.
pub struct StageForeground {
    layout: Layout,
    footer: Option<BakedSlot>,
    sides: BTreeMap<Slot, SideProjection>,
    period: f64,
    count: usize,
    legacy_frames: usize,
    output_frames: usize,
    margin: u32,
    side_shift: u32,
    displayed: Option<usize>,
}

impl StageForeground {
    fn new(
        layout: Layout,
        footer: Option<&BakedSlot>,
        sides: &BTreeMap<Slot, BakedSlot>,
        short_loop: bool,
    ) -> io::Result<Self> {
        let periods: Vec<_> = footer
            .into_iter()
            .chain(sides.values())
            .filter(|seq| seq.frames.len() > 1)
            .map(|seq| (seq.frames.len() as f64 * FRAMES_PER_SECOND / seq.fps).max(1.0))
            .collect();
        let period = decoration::loop_period(&periods)?;
        let count = decoration::sample_count(period)?;
        let fps = count as f64 * FRAMES_PER_SECOND / period;
        let legacy_frames = legacy_frame_count(count as f64 * FRAMES_PER_SECOND / fps)?;
        let output_frames = if short_loop { legacy_frames.min(SHORT_LOOP_FRAMES) } else { legacy_frames };
        let mut projections = BTreeMap::new();
        let mut margin = layout.footer.map_or(0, |(width, _, _, _)| {
            (width * DENSITY)
                .saturating_sub(layout.gear_width * DENSITY)
                .div_ceil(2)
        });
        for (&slot, source) in sides {
            let width = dim(f64::from(source.frame_width()) / LEGACY_SCALE)?.max(1);
            let overlap = dim(f64::from(source.overlap) / LEGACY_SCALE)?.min(width);
            margin = margin.max(width - overlap);
            projections.insert(
                slot,
                SideProjection {
                    source: source.clone(),
                    width,
                    overlap,
                    projected: None,
                },
            );
        }
        let side_shift = if layout.upscroll {
            layout
                .footer
                .map_or(0, |(_, h, pad, _)| (h + pad) * DENSITY)
        } else {
            0
        };
        Ok(Self {
            layout,
            footer: footer.cloned(),
            sides: projections,
            period,
            count,
            legacy_frames,
            output_frames,
            margin,
            side_shift,
            displayed: None,
        })
    }

    fn fps(&self) -> f64 {
        self.count as f64 * FRAMES_PER_SECOND / self.period
    }

    fn shortened(&self) -> bool {
        self.output_frames < self.legacy_frames
    }

    fn source_index(&self, legacy_frame: usize) -> usize {
        legacy_frame * self.count / self.legacy_frames
    }

    fn frame_key(&self, index: usize) -> [Option<*const PackedFrame>; 3] {
        [
            self.footer.as_ref(),
            self.sides.get(&Slot::Left).map(|side| &side.source),
            self.sides.get(&Slot::Right).map(|side| &side.source),
        ]
        .map(|source| {
            source.map(|seq| {
                Arc::as_ptr(&seq.frames[frame_index(index, self.count, self.period, seq)])
            })
        })
    }

    fn transparent_edge_trim(&self) -> u32 {
        if self.output_frames <= SHORT_LOOP_FRAMES {
            return 0;
        }
        let field_width = self.layout.gear_width * DENSITY;
        let footer_width = self.layout.footer.map_or(0, |(width, _, _, _)| width * DENSITY);
        let canvas_width = if self.sides.is_empty() {
            footer_width
        } else {
            field_width + 2 * self.margin
        };
        let mut left = i64::from(canvas_width);
        let mut right = 0;
        let mut include = |start, end| {
            left = left.min(start);
            right = right.max(end);
        };
        if let Some(footer) = &self.footer {
            let offset = (i64::from(canvas_width) - i64::from(footer_width)).div_euclid(2);
            for frame in &footer.frames {
                let Some([start, _, end, _]) = frame.alpha else { continue };
                let scale = f64::from(footer_width) / f64::from(frame.dimensions[0]);
                // Lanczos3 support in destination pixels plus a pixel for rounding.
                let support = 3.0 * scale.max(1.0) + 1.0;
                let first = (f64::from(start) * scale - support).floor() as i64;
                let last = (f64::from(end) * scale + support).ceil() as i64;
                include(offset + first.max(0), offset + last.min(i64::from(footer_width)));
            }
        }
        for (&slot, side) in &self.sides {
            let x = side.left(slot, field_width, self.margin);
            include(x, x + i64::from(side.width));
        }
        if left >= right {
            return 0;
        }
        // Retain a transparent border through the @2x-to-SD filter and trim by
        // whole legacy pixels so neither texture's centre moves in the client.
        let padding = 8;
        let margin = left.min(i64::from(canvas_width) - right);
        let usable = (margin - padding).max(0) as u32;
        usable / DENSITY * DENSITY
    }

    fn render(
        &mut self,
        index: usize,
        capture_backdrop: bool,
    ) -> io::Result<(RgbaImage, Option<Arc<RgbaImage>>)> {
        let layout = self.layout;
        let count = self.count;
        let period = self.period;
        let sample = |seq: &BakedSlot| frame_index(index, count, period, seq);
        let footer = self
            .footer
            .as_ref()
            .map(|seq| footer_projection(&seq.frames[sample(seq)], layout))
            .transpose()?;
        let mut image = if self.sides.is_empty() {
            footer.ok_or_else(|| invalid("Empty foreground"))?
        } else {
            let width = layout.gear_width * DENSITY;
            let margin = i64::from(self.margin);
            let mut target = canvas(width + 2 * self.margin, STAGE_HEIGHT * DENSITY)?;
            if let Some(art) = footer {
                let x = margin + (i64::from(width) - i64::from(art.width())).div_euclid(2);
                let y = if layout.upscroll {
                    0
                } else {
                    i64::from(target.height()) - i64::from(art.height())
                };
                imageops::replace(&mut target, &art, x, y);
            }
            for (&slot, side) in &mut self.sides {
                let selected = sample(&side.source);
                let frame = &side.source.frames[selected];
                if side
                    .projected
                    .as_ref()
                    .is_none_or(|(old, _)| !Arc::ptr_eq(&side.source.frames[*old], frame))
                {
                    let art = resize(&side.source.decode_frame(selected)?, side.width, STAGE_HEIGHT * DENSITY)?;
                    let art = if self.side_shift == 0 {
                        art
                    } else {
                        wrap_down(&art, self.side_shift)?
                    };
                    side.projected = Some((selected, art));
                }
                let (_, art) = side.projected.as_ref().expect("projected side");
                let x = side.left(slot, width, self.margin);
                if side.overlap > 0 {
                    imageops::overlay(&mut target, art, x, 0);
                } else {
                    imageops::replace(&mut target, art, x, 0);
                }
            }
            target
        };
        let mut backdrop = None;
        if let Some(band) = layout.key {
            let (x, y, w, h) = band_box(&image, layout, band);
            if capture_backdrop {
                let art = crop_with_padding(&image, x, y, w, h)?;
                backdrop = Some(Arc::new(if layout.upscroll {
                    imageops::flip_vertical(&art)
                } else {
                    art
                }));
            }
            clear_box(&mut image, x, y, w, h);
        }
        if layout.hint {
            let (x, y, w, h) = band_box(
                &image,
                layout,
                (FIXED_HIT_POSITION - 2, FIXED_HIT_POSITION + 2),
            );
            clear_box(&mut image, x, y, w, h);
        }
        Ok((image, backdrop))
    }

    /// Return pixels only when the selected legacy frame has changed.
    pub fn frame_at(&mut self, milliseconds: f64) -> io::Result<Option<RgbaImage>> {
        if !milliseconds.is_finite() {
            return Err(invalid("Invalid stage preview time"));
        }
        let frame = (milliseconds * (FRAMES_PER_SECOND / 1000.0))
            .floor()
            .rem_euclid(self.output_frames as f64) as usize;
        let index = self.source_index(frame);
        if self
            .displayed
            .is_some_and(|old| self.frame_key(old) == self.frame_key(index))
        {
            return Ok(None);
        }
        let (image, _) = self.render(index, false)?;
        let image = if self.shortened() { standard_resolution(&image)? } else { image };
        self.displayed = Some(index);
        Ok(Some(image))
    }

    fn bake(&mut self, byte_budget: usize) -> io::Result<Foreground> {
        let shortened = self.shortened();
        let frames = if shortened { self.output_frames } else { self.count };
        let mut timeline = Vec::with_capacity(frames);
        let mut backdrop = None;
        let mut stored = 0usize;
        let mut density = if shortened { 1 } else { DENSITY };
        let mut source_width = 0;
        let mut cache = HashMap::<_, Arc<PackedFrame>>::new();
        let trim = self.transparent_edge_trim();
        for frame in 0..frames {
            // Keep the source's existing cadence throughout the shortened loop.
            let index = if shortened { self.source_index(frame) } else { frame };
            let key = self.frame_key(index);
            timeline.push(key);
            if cache.contains_key(&key) {
                continue;
            }
            let (image, band) = self.render(index, index == 0)?;
            if index == 0 {
                backdrop = band;
                source_width = image.width();
            }
            let image = if trim > 0 {
                imageops::crop_imm(&image, trim, 0, image.width() - 2 * trim, image.height()).to_image()
            } else {
                image
            };
            let mut packed = if density == DENSITY {
                PackedFrame::encode(&image)?
            } else {
                PackedFrame::encode(&standard_resolution(&image)?)?
            };
            if density == DENSITY && stored.saturating_add(packed.png.len()) > byte_budget {
                density = 1;
                stored = 0;
                for frame in cache.values_mut() {
                    let standard = PackedFrame::encode(&standard_resolution(&frame.decode()?)?)?;
                    stored = stored.saturating_add(standard.png.len());
                    *frame = Arc::new(standard);
                }
                packed = PackedFrame::encode(&standard_resolution(&image)?)?;
            }
            stored = stored
                .checked_add(packed.png.len())
                .filter(|&n| n <= byte_budget)
                .ok_or_else(|| invalid("Stage foreground PNG budget exceeded"))?;
            cache.insert(key, Arc::new(packed));
        }
        let mut frames: Vec<_> = timeline.into_iter().map(|key| cache[&key].clone()).collect();
        if frames
            .iter()
            .skip(1)
            .all(|frame| frame.png == frames[0].png)
        {
            frames.truncate(1);
        }
        Ok(Foreground {
            frames,
            fps: if shortened { FRAMES_PER_SECOND } else { self.fps() },
            backdrop,
            source_width,
            density,
        })
    }
}

/// Apply authored decoration art and align the same Gear keycaps against its foreground.
/// Returns warnings from the Gear base conversion; native health uses authored slots.
pub fn apply(skin:&mut Skin,gear:&Gear,decos:&Decorations,lr:bool,stage_lights:bool,animate_sides:bool,upscroll:bool)->io::Result<Vec<String>>{
    apply_with_health(skin,gear,decos,lr,stage_lights,animate_sides,upscroll,true)
}
pub fn apply_with_health(skin:&mut Skin,gear:&Gear,decos:&Decorations,lr:bool,stage_lights:bool,animate_sides:bool,upscroll:bool,native_health:bool)->io::Result<Vec<String>>{
    apply_optional_gear(skin,Some(gear),decos,lr,stage_lights,animate_sides,upscroll,native_health)
}
/// Allow independently selected decorations without inventing a base Gear.
pub fn apply_optional_gear(skin:&mut Skin,gear:Option<&Gear>,decos:&Decorations,lr:bool,stage_lights:bool,animate_sides:bool,upscroll:bool,native_health:bool)->io::Result<Vec<String>>{
    apply_with_options(skin, gear, decos, StageOptions {
        lr, stage_lights, animate_sides, upscroll, native_health, short_loop: false,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct StageOptions {
    pub lr: bool,
    pub stage_lights: bool,
    pub animate_sides: bool,
    pub upscroll: bool,
    pub native_health: bool,
    pub short_loop: bool,
}

pub fn apply_with_options(
    skin: &mut Skin, gear: Option<&Gear>, decos: &Decorations, options: StageOptions,
) -> io::Result<Vec<String>> {
    install(skin, gear, decos, options, None)
}

/// Populate a single keymode and retain the foreground source for on-demand rendering.
pub fn apply_for_preview(
    skin: &mut Skin, gear: Option<&Gear>, decos: &Decorations, lr: bool,
    stage_lights: bool, animate_sides: bool, upscroll: bool, native_health: bool,
) -> io::Result<(Vec<String>, Option<StageForeground>)> {
    apply_preview_with_options(skin, gear, decos, StageOptions {
        lr, stage_lights, animate_sides, upscroll, native_health, short_loop: false,
    })
}

pub fn apply_preview_with_options(
    skin: &mut Skin, gear: Option<&Gear>, decos: &Decorations, options: StageOptions,
) -> io::Result<(Vec<String>, Option<StageForeground>)> {
    if skin.rows.len() != 1 { return Err(invalid("Stage preview requires one keymode")); }
    let mut foreground = None;
    let warnings = install(skin, gear, decos, options, Some(&mut foreground))?;
    Ok((warnings, foreground))
}

fn install(
    skin: &mut Skin, gear: Option<&Gear>, decos: &Decorations,
    options: StageOptions,
    mut preview: Option<&mut Option<StageForeground>>,
) -> io::Result<Vec<String>> {
    let StageOptions { lr, stage_lights, animate_sides, upscroll, native_health, short_loop } = options;
    if decos.is_empty(){
        return if let Some(gear)=gear{gear::apply_gear(skin,gear,lr,stage_lights)}else{
            if !stage_lights{gear::disable_stage_lights(skin);}Ok(vec![])
        };
    }
    for (&slot,seq) in decos{
        if seq.slot!=slot||seq.frames.is_empty()||!seq.fps.is_finite()||seq.fps<=0.0||seq.pixel_ratio!=2||!seq.bounds.valid(){
            return Err(invalid("Invalid baked decoration sequence"));
        }
    }
    let source_bottom=decos.values().map(|d|d.bounds.bottom).fold(-540.0,f64::min);
    let source_scale=f64::from(STAGE_HEIGHT)/(540.0-source_bottom);
    let footer=decos.get(&Slot::Bottom);
    let mut foreground_sides=BTreeMap::new();let mut static_sides=BTreeMap::new();
    for slot in [Slot::Left,Slot::Right]{
        let Some(seq)=decos.get(&slot)else{continue;};
        let padded=pad_side(seq,source_bottom)?;
        if seq.overlap>0||animate_sides&&seq.frames.len()>1||upscroll&&footer.is_some(){
            foreground_sides.insert(slot,if animate_sides{padded.clone()}else{still(&padded)});
        }else{static_sides.insert(slot,still(&padded));}
        if preview.is_none() && seq.frames.len()>1{
            // Original source side sequence, separate from the resampled legacy foreground.
            let mut stored = HashMap::<_, Arc<Vec<u8>>>::new();
            for (index, frame) in padded.frames.iter().enumerate() {
                let entry = stored.entry(Arc::as_ptr(frame));
                let png = match entry {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let art = padded.decode_frame(index)?;
                        let width = (f64::from(art.width()) / 2.0).round_ties_even().max(1.0) as u32;
                        let height = (f64::from(art.height()) / 2.0).round_ties_even().max(1.0) as u32;
                        entry.insert(PackedFrame::encode(&resize(&art, width, height)?)?.png)
                    }
                };
                skin.encoded_images.insert(format!("respect2mania/{}/{index:03}.png", slot.name()), png.clone());
            }
        }
    }
    let modes=skin.rows.iter().map(|(mode,_)|*mode).collect::<Vec<_>>();
    let hint=gear.and_then(|g|g.line.as_ref()).is_some_and(|img|decoration::alpha_bounds(img).is_some());
    let fill=gear.map_or([0,0,0,0],|g|{let c=g.colour.map(|n|(f64::from(n)*0.48).round_ties_even()as u8);[c[0],c[1],c[2],255]});
    let mut backdrops=BTreeMap::new();
    let mut layouts=HashMap::<Layout,(String,Option<Arc<RgbaImage>>)>::new();
    let mut side_names=std::collections::HashSet::new();
    let mut health_margin = 0.0_f64;
    let mut standard_only = false;
    let mut shortened = false;
    for mode in modes{
        let widths=column_widths(mode).ok_or_else(||invalid("Invalid decoration mode"))?;
        let width=widths.iter().sum::<u32>();let gear_width=width.max(216);
        let key=gear.map(|g|gear::key_band(g,mode,lr,hint,source_scale)).transpose()?.flatten();
        if gear.is_none()&&footer.is_some(){row_set(&mut skin.rows.iter_mut().find(|(m,_)|*m==mode).unwrap().1,"HitPosition",&FIXED_HIT_POSITION.to_string());}
        let footer_layout=footer.map(|d|->io::Result<_>{
            let w=dim(d.bounds.width()*source_scale)?.max(1);
            let h=dim(d.bounds.height()*source_scale)?.max(1);
            let pad=dim((d.bounds.bottom-source_bottom)*source_scale)?;
            let overlap=(FIXED_HIT_POSITION+h+pad).saturating_sub(STAGE_HEIGHT);
            Ok((w,h,pad,overlap))
        }).transpose()?;
        if footer.is_some()||!foreground_sides.is_empty(){
            let layout=Layout{width,gear_width,footer:footer_layout,key,hint,upscroll};
            if !layouts.contains_key(&layout){
                let prefix=if layouts.is_empty(){"mania-stage-bottom".to_owned()}else{format!("mania-stage-bottom-layout{}",layouts.len()+1)};
                let mut stage = StageForeground::new(layout, footer, &foreground_sides, short_loop)?;
                shortened |= stage.shortened();
                let (pixel_width, backdrop) = if let Some(preview) = preview.as_deref_mut() {
                    let (image, backdrop) = stage.render(0, true)?;
                    let pixel_width = image.width();
                    let (filename, image) = if stage.shortened() {
                        (format!("{prefix}.png"), standard_resolution(&image)?)
                    } else {
                        (format!("{prefix}@2x.png"), image)
                    };
                    skin.images.insert(filename, Arc::new(image));
                    if stage.count > 1 {
                        stage.displayed = Some(0);
                        *preview = Some(stage);
                    }
                    (pixel_width, backdrop)
                } else {
                    let foreground = stage.bake(MAX_BYTES)?;
                    let hd = foreground.density == DENSITY;
                    standard_only |= !hd && !stage.shortened();
                    store(skin, &prefix, &foreground.frames, foreground.fps, hd)?;
                    (foreground.source_width, foreground.backdrop)
                };
                let foreground_width = f64::from(pixel_width) / f64::from(DENSITY);
                health_margin = health_margin.max((foreground_width - f64::from(width)) / 2.0);
                layouts.insert(layout,(prefix,backdrop));
            }
            let(prefix,backdrop)=&layouts[&layout];
            if let Some(backdrop)=backdrop{backdrops.insert(mode,backdrop.clone());}
            row_set(&mut skin.rows.iter_mut().find(|(m,_)|*m==mode).unwrap().1,"StageBottom",prefix);
        }
        for (slot,key) in [(Slot::Left,"StageLeft"),(Slot::Right,"StageRight")]{
            if !decos.contains_key(&slot){continue;}
            let inset=f64::from(gear_width-width)/2.0;
            let prefix=if inset>0.0{format!("mania-stage-{}-{width}w",slot.name())}else{format!("mania-stage-{}",slot.name())};
            if side_names.insert(prefix.clone()){
                let amount=dim(inset*LEGACY_SCALE*2.0)?;
                let image=if let Some(seq)=static_sides.get(&slot){
                    let art=seq.decode_frame(0)?;
                    let mut image=canvas(art.width()+amount,art.height())?;
                    if amount>0{image=RgbaImage::from_pixel(image.width(),image.height(),Rgba(fill));}
                    imageops::replace(&mut image,&art,if slot==Slot::Left{0}else{i64::from(amount)},0);image
                }else if amount>0{RgbaImage::from_pixel(amount,2,Rgba(fill))}
                else{RgbaImage::new(1,1)};
                if slot == Slot::Right {
                    health_margin = health_margin.max(f64::from(image.width()) / (LEGACY_SCALE * f64::from(DENSITY)));
                }
                if preview.is_some() {
                    skin.images.insert(format!("{prefix}@2x.png"), Arc::new(image));
                } else {
                    store(skin,&prefix,&[Arc::new(PackedFrame::encode(&image)?)],60.0,true)?;
                }
            }
            row_set(&mut skin.rows.iter_mut().find(|(m,_)|*m==mode).unwrap().1,key,&prefix);
        }
    }
    let mut warnings = Vec::new();
    if shortened {
        warnings.push("Long decoration loops use their first 8 seconds at standard resolution".into());
    }
    if compact_large_foregrounds(skin, LEGACY_ARCHIVE_LIMIT) || standard_only {
        warnings.push("Large stage animation: some layouts use standard resolution to retain every frame".into());
    }
    if let Some(gear)=gear{
        warnings.extend(gear::apply_gear_with_layout(skin,gear,lr,stage_lights,source_scale,&backdrops)?);
        if native_health {
            gear::add_native_health(skin, gear, decos, source_scale, source_bottom, upscroll)?;
        } else if let Some(fill) = &gear.health {
            // The stable client rotates the bar at the stage edge. A crosswise
            // offset clears the decorations without changing the drain length.
            let padding = ((health_margin + 4.0) * LEGACY_SCALE / gear::STABLE_HEALTH_SCALE).ceil() as u32;
            gear::add_health_at_offset(skin, fill, padding.saturating_sub(16))?;
        }
    }else{
        if !stage_lights{gear::disable_stage_lights(skin);}
    }
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_memory_fallback_preserves_every_frame_and_its_period() {
        let frames = [[250, 0, 0, 255], [0, 250, 0, 255]].map(|colour| {
            Arc::new(PackedFrame::encode(&RgbaImage::from_pixel(160, 100, Rgba(colour))).unwrap())
        });
        let source = BakedSlot::new(Slot::Bottom, Slot::Bottom.viewport(), frames.into(), 20.0, 0);
        let layout = Layout { width: 216, gear_width: 216, footer: Some((200, 120, 0, 0)), key: None, hint: false, upscroll: false };
        let mut renderer = StageForeground::new(layout, Some(&source), &BTreeMap::new(), false).unwrap();
        let original = renderer.bake(usize::MAX).unwrap();
        let bytes: usize = original.frames.iter().map(|frame| frame.png.len()).sum();
        let reduced = renderer.bake(bytes - 1).unwrap();
        assert_eq!(reduced.density, 1);
        assert_eq!(reduced.source_width, original.source_width);
        assert_eq!(reduced.frames.len(), original.frames.len());
        assert_eq!(reduced.fps, original.fps);
        for (before, after) in original.frames.iter().zip(&reduced.frames) {
            assert_eq!(standard_resolution(&before.decode().unwrap()).unwrap(), after.decode().unwrap());
        }
    }

    #[test]
    fn short_animation_keeps_the_full_loops_frame_timing_until_it_restarts() {
        let frames = (0..200).map(|index| {
            Arc::new(PackedFrame::encode(&RgbaImage::from_pixel(8, 8, Rgba([index, 0, 0, 255]))).unwrap())
        }).collect();
        let source = BakedSlot::new(Slot::Bottom, Slot::Bottom.viewport(), frames, 20.0, 0);
        let layout = Layout { width: 216, gear_width: 216, footer: Some((4, 4, 0, 0)), key: None, hint: false, upscroll: false };
        let mut full = StageForeground::new(layout, Some(&source), &BTreeMap::new(), false).unwrap();
        let mut short = StageForeground::new(layout, Some(&source), &BTreeMap::new(), true).unwrap();
        let baked = short.bake(usize::MAX).unwrap();
        assert_eq!(baked.frames.len(), 480);
        assert_eq!(baked.fps, 60.0);
        assert_eq!(baked.density, 1);
        for frame in 0..480 {
            let source_index = full.source_index(frame);
            let original = full.render(source_index, false).unwrap().0;
            assert_eq!(baked.frames[frame].decode().unwrap(), standard_resolution(&original).unwrap());
        }
        let last = short.frame_at(7_999.0).unwrap().unwrap();
        assert_eq!(last, baked.frames[479].decode().unwrap());
        let first = short.frame_at(8_000.0).unwrap().unwrap();
        assert_eq!(first, baked.frames[0].decode().unwrap());
    }

    #[test]
    fn long_animation_trims_only_transparent_edges_with_either_anchor() {
        let art = |x, colour| {
            let mut image = RgbaImage::new(400, 100);
            let sprite = RgbaImage::from_pixel(50, 65, Rgba(colour));
            imageops::replace(&mut image, &sprite, x, 32);
            Arc::new(PackedFrame::encode(&image).unwrap())
        };
        let mut frames = vec![art(60, [255, 0, 0, 255]); 100];
        frames.extend(vec![art(240, [0, 255, 0, 255]); 100]);
        let footer = BakedSlot::new(Slot::Bottom, Slot::Bottom.viewport(), frames, 20.0, 0);
        let sides = BTreeMap::from([(
            Slot::Right,
            BakedSlot::new(Slot::Right, Slot::Right.viewport(), vec![art(0, [0, 0, 255, 255])], 60.0, 250),
        )]);
        for (upscroll, sides) in [(false, BTreeMap::new()), (true, sides)] {
            let layout = Layout {
                width: 216,
                gear_width: 216,
                footer: Some((500, 150, 0, 0)),
                key: Some((360, 400)),
                hint: true,
                upscroll,
            };
            let mut renderer = StageForeground::new(layout, Some(&footer), &sides, false).unwrap();
            let short = StageForeground::new(layout, Some(&footer), &sides, true).unwrap();
            assert_eq!(short.transparent_edge_trim(), 0);
            let trim = renderer.transparent_edge_trim();
            assert!(trim > 0 && trim % DENSITY == 0);
            let baked = renderer.bake(usize::MAX).unwrap();
            let count = baked.frames.len();
            assert_eq!(count, renderer.count);
            assert_eq!(legacy_frame_count(count as f64 * FRAMES_PER_SECOND / baked.fps).unwrap(), 600);
            assert_eq!(baked.source_width, 1000);
            for index in [0, count / 2 - 1, count / 2, count - 1] {
                let (original, _) = renderer.render(index, false).unwrap();
                let trimmed = baked.frames[index].decode().unwrap();
                for (before, crop, offset) in [
                    (original.clone(), trimmed.clone(), trim),
                    (standard_resolution(&original).unwrap(), standard_resolution(&trimmed).unwrap(), trim / DENSITY),
                ] {
                    assert_eq!(before.width() - crop.width(), 2 * offset);
                    let mut restored = RgbaImage::new(before.width(), before.height());
                    imageops::replace(&mut restored, &crop, i64::from(offset), 0);
                    for (a, b) in before.pixels().zip(restored.pixels()) {
                        assert_eq!(a[3], b[3]);
                        if a[3] != 0 {
                            assert_eq!(a, b);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn oversized_animation_keeps_its_timing_and_smaller_layouts_keep_hd() {
        let mut skin = Skin::default();
        for (mode, stage, bytes) in [(4, "stage", 9), (5, "stage-layout2", 5)] {
            skin.rows.push((mode, vec![("StageBottom".into(), stage.into())]));
            for index in 0..2 {
                skin.encoded_images.insert(format!("{stage}-{index}@2x.png"), Arc::new(vec![0; bytes]));
                skin.encoded_images.insert(format!("{stage}-{index}.png"), Arc::new(vec![0; 1]));
            }
        }
        skin.encoded_images.insert("another@2x.png".into(), Arc::new(vec![0; 1]));
        assert!(compact_large_foregrounds(&mut skin, 20));
        for index in 0..2 {
            assert!(skin.encoded_images.contains_key(&format!("stage-{index}.png")));
            assert!(!skin.encoded_images.contains_key(&format!("stage-{index}@2x.png")));
            assert!(skin.encoded_images.contains_key(&format!("stage-layout2-{index}@2x.png")));
        }
        assert!(skin.encoded_images.contains_key("another@2x.png"));
    }
}
