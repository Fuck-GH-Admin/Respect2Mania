//! Legacy osu!mania stage placement for baked Unity decoration slots.
use crate::{decoration::{self,BakedSlot,Decorations,PackedFrame,Slot},gear::{self,Gear,LEGACY_SCALE,STAGE_HEIGHT,FIXED_HIT_POSITION},layout::column_widths,osk::Skin};
use image::{Rgba,RgbaImage,imageops::{self,FilterType}};
use std::{collections::{BTreeMap,HashMap,HashSet},io,sync::Arc};
const DENSITY:u32=2;
const MAX_BYTES:usize=256*1024*1024;
const MAX_FRAME_WORKERS: usize = 4;
const PARALLEL_PIXEL_BUDGET: u64 = 4_000_000;
// Match the legacy exporter threshold before a large animation needs ZIP64.
const LEGACY_ARCHIVE_LIMIT: u64 = 0x7fff_ffff;
// A flat 120-second standard-resolution layout is verified in osu!stable.
const FLAT_STAGE_FRAME_LIMIT: usize = 7_200;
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

fn group_long_stage_frames(skin: &mut Skin, flat_limit: usize) -> io::Result<()> {
    let prefixes: HashSet<_> = skin.rows.iter().flat_map(|(_, row)| {
        row.iter().filter_map(|(key, value)| (key == "StageBottom").then_some(value.as_str()))
    }).collect();
    if prefixes.len() < 2 || skin.encoded_images.len() <= flat_limit {
        return Ok(());
    }

    let mut directories = HashMap::new();
    let mut frames = Vec::new();
    for filename in skin.encoded_images.keys() {
        let Some(stem) = filename.strip_suffix(".png") else { continue };
        let stem = stem.strip_suffix("@2x").unwrap_or(stem);
        let Some((prefix, index)) = stem.rsplit_once('-') else { continue };
        if !prefixes.contains(prefix) || index.parse::<u32>().is_err() {
            continue;
        }
        let directory = directories.entry(prefix.to_owned())
            .or_insert_with(|| format!("stage/{prefix}"));
        frames.push((filename.clone(), format!("{directory}/{filename}")));
    }
    if directories.len() < 2 || frames.len() <= flat_limit {
        return Ok(());
    }
    if frames.iter().any(|(_, target)| skin.encoded_images.contains_key(target)) {
        return Err(invalid("Stage frame path already exists"));
    }

    for (source, target) in frames {
        let png = skin.encoded_images.remove(&source).expect("collected stage frame");
        skin.encoded_images.insert(target, png);
    }
    for (_, row) in &mut skin.rows {
        for (field, value) in row {
            if field == "StageBottom" {
                if let Some(directory) = directories.get(value) {
                    *value = format!("{directory}/{value}");
                }
            }
        }
    }
    Ok(())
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

struct StoredLayout {
    foreground: String,
    backdrop: Option<Arc<RgbaImage>>,
    legacy_frames: usize,
}

fn combine_side_layers(base: &RgbaImage, strip: &RgbaImage, slot: Slot) -> io::Result<RgbaImage> {
    let scale = LEGACY_SCALE * f64::from(DENSITY);
    let width = dim(f64::from(strip.width()) * scale)?;
    let height = dim(f64::from(strip.height()) * scale)?;
    let strip = resize(strip, width, height)?;
    let base = resize(base, base.width(), height)?;
    let mut image = canvas(base.width().max(width), height)?;
    let x = |width| if slot == Slot::Left { i64::from(image.width() - width) } else { 0 };
    let base_x = x(base.width());
    let strip_x = x(width);
    imageops::replace(&mut image, &base, base_x, 0);
    imageops::overlay(&mut image, &strip, strip_x, 0);
    Ok(image)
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
#[derive(Clone)]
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
#[derive(Clone)]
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

    fn source_frames(&self) -> impl Iterator<Item = &Arc<PackedFrame>> {
        self.footer.iter().chain(self.sides.values().map(|side| &side.source))
            .flat_map(|source| &source.frames)
    }

    /// Backing image bytes held while a prepared preview waits for frame requests.
    pub fn retained_image_bytes(&self) -> usize {
        let mut seen = HashSet::new();
        let source_bytes = self.source_frames()
            .filter(|frame| seen.insert(Arc::as_ptr(&frame.png)))
            .map(|frame| frame.png.capacity())
            .fold(0, usize::saturating_add);
        self.sides.values()
            .filter_map(|side| side.projected.as_ref())
            .map(|(_, image)| image.as_raw().capacity())
            .fold(source_bytes, usize::saturating_add)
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
        let available = std::thread::available_parallelism().map_or(1, usize::from);
        let canvas_pixels = if self.sides.is_empty() {
            self.layout.footer.map_or(0, |(width, height, padding, _)| {
                u64::from(width * DENSITY) * u64::from((height + padding) * DENSITY)
            })
        } else {
            u64::from(self.layout.gear_width * DENSITY + 2 * self.margin) * u64::from(STAGE_HEIGHT * DENSITY)
        };
        let largest_frame = self.source_frames()
            .map(|frame| u64::from(frame.dimensions[0]) * u64::from(frame.dimensions[1]))
            .max().unwrap_or(0);
        // Each worker holds one foreground in flight. Large images use the serial path.
        let memory_workers = (PARALLEL_PIXEL_BUDGET / largest_frame.max(canvas_pixels).max(1)).max(1) as usize;
        self.bake_with_workers(byte_budget, available.min(memory_workers).min(MAX_FRAME_WORKERS))
    }

    fn encode_frame(&mut self, index: usize, trim: u32, density: u32) -> io::Result<BakedFrame> {
        let (image, backdrop) = self.render(index, index == 0)?;
        let source_width = image.width();
        let image = if trim == 0 {
            image
        } else {
            imageops::crop_imm(&image, trim, 0, image.width() - 2 * trim, image.height()).to_image()
        };
        let packed = if density == DENSITY {
            PackedFrame::encode(&image)?
        } else {
            PackedFrame::encode(&standard_resolution(&image)?)?
        };
        Ok(BakedFrame { packed, backdrop, source_width })
    }

    fn encode_batch(
        &mut self, helpers: &mut [Self], indexes: &[usize], trim: u32, density: u32,
    ) -> io::Result<Vec<BakedFrame>> {
        if indexes.len() == 1 {
            return Ok(vec![self.encode_frame(indexes[0], trim, density)?]);
        }
        std::thread::scope(|scope| {
            let jobs: Vec<_> = helpers.iter_mut().zip(&indexes[1..]).map(|(worker, &index)| {
                std::thread::Builder::new().spawn_scoped(scope, move || {
                    worker.encode_frame(index, trim, density)
                }).ok()
            }).collect();
            let mut batch = vec![self.encode_frame(indexes[0], trim, density)];
            for (job, &index) in jobs.into_iter().zip(&indexes[1..]) {
                batch.push(match job {
                    Some(handle) => handle.join().map_err(|_| io::Error::other("Stage frame worker stopped"))
                        .and_then(|result| result),
                    None => self.encode_frame(index, trim, density),
                });
            }
            batch.into_iter().collect()
        })
    }

    fn bake_with_workers(&mut self, byte_budget: usize, workers: usize) -> io::Result<Foreground> {
        let shortened = self.shortened();
        let frame_count = if shortened { self.output_frames } else { self.count };
        let mut frame_ids = HashMap::new();
        let mut indexes = Vec::new();
        let timeline: Vec<_> = (0..frame_count).map(|frame| {
            // Keep the source's existing cadence throughout the shortened loop.
            let index = if shortened { self.source_index(frame) } else { frame };
            *frame_ids.entry(self.frame_key(index)).or_insert_with(|| {
                let id = indexes.len();
                indexes.push(index);
                id
            })
        }).collect();
        let workers = if indexes.len() >= 24 { workers } else { 1 };
        let mut helpers = vec![self.clone(); workers - 1];
        let mut backdrop = None;
        let mut stored = 0usize;
        let mut density = if shortened { 1 } else { DENSITY };
        let mut source_width = 0;
        let mut cache: Vec<Arc<PackedFrame>> = Vec::with_capacity(indexes.len());
        let trim = self.transparent_edge_trim();
        for batch in indexes.chunks(workers) {
            let batch_density = density;
            let rendered = self.encode_batch(&mut helpers, batch, trim, batch_density)?;
            // Apply the memory fallback in timeline order, including within a batch.
            for (&index, frame) in batch.iter().zip(rendered) {
                if index == 0 {
                    backdrop = frame.backdrop;
                    source_width = frame.source_width;
                }
                let mut packed = frame.packed;
                if density == DENSITY && stored.saturating_add(packed.png.len()) > byte_budget {
                    density = 1;
                    stored = 0;
                    for frame in &mut cache {
                        let standard = PackedFrame::encode(&standard_resolution(&frame.decode()?)?)?;
                        stored = stored.saturating_add(standard.png.len());
                        *frame = Arc::new(standard);
                    }
                }
                if batch_density != density {
                    packed = PackedFrame::encode(&standard_resolution(&packed.decode()?)?)?;
                }
                stored = stored
                    .checked_add(packed.png.len())
                    .filter(|&n| n <= byte_budget)
                    .ok_or_else(|| invalid("Stage foreground PNG budget exceeded"))?;
                cache.push(Arc::new(packed));
            }
        }
        let mut frames: Vec<_> = timeline.into_iter().map(|id| cache[id].clone()).collect();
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

struct BakedFrame {
    packed: PackedFrame,
    backdrop: Option<Arc<RgbaImage>>,
    source_width: u32,
}

fn decode_png(png: &[u8]) -> io::Result<RgbaImage> {
    image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map(|image| image.into_rgba8())
        .map_err(io::Error::other)
}

fn split_static_sides(
    layout: Layout,
    frames: &mut [Arc<Vec<u8>>],
) -> io::Result<Option<BTreeMap<Slot, RgbaImage>>> {
    let reference = decode_png(&frames[0])?;
    let (width, height) = reference.dimensions();
    let exterior = width.saturating_sub(layout.width);
    if height != STAGE_HEIGHT || exterior < 4 || exterior % 2 != 0 {
        return Ok(None);
    }
    let mut strips = BTreeMap::new();
    let left = exterior / 2;
    let right = width - left;
    let row_at = |offset| if layout.upscroll { height - 1 - offset } else { offset };
    let mut rows = (0..height)
        .take_while(|&offset| {
            (left - 2..right + 2).all(|x| reference.get_pixel(x, row_at(offset))[3] == 0)
        })
        .count() as u32;
    let minimum = height / 4 + 3;
    // Keep three rows on the foreground at the seam. Only compare packed
    // frames with different source identities, regardless of repetition.
    if rows < minimum {
        return Ok(None);
    }
    let mut seen = HashSet::from([Arc::as_ptr(&frames[0])]);
    let row_bytes = width as usize * 4;
    for frame in frames.iter().skip(1).filter(|frame| seen.insert(Arc::as_ptr(frame))) {
        let image = decode_png(frame)?;
        rows = (0..rows).take_while(|&offset| {
            let start = row_at(offset) as usize * row_bytes;
            let span = start..start + row_bytes;
            let before = &reference.as_raw()[span.clone()];
            let after = &image.as_raw()[span];
            before == after || before.chunks_exact(4).zip(after.chunks_exact(4))
                .all(|(a, b)| a == b || a[3] == 0 && b[3] == 0)
        }).count() as u32;
        if rows < minimum {
            return Ok(None);
        }
    }
    rows -= 3;
    let strip_top = if layout.upscroll { height - rows } else { 0 };
    for (slot, x) in [(Slot::Left, 0), (Slot::Right, right)] {
        let pixels = imageops::crop_imm(&reference, x, strip_top, left, rows).to_image();
        if decoration::alpha_bounds(&pixels).is_some() {
            let mut strip = canvas(left, height)?;
            imageops::replace(&mut strip, &pixels, 0, i64::from(strip_top));
            strips.insert(slot, strip);
        }
    }
    // A wholly transparent band needs no StageLeft/StageRight texture,
    // but can still be removed from the numbered frames.
    let body_top = if layout.upscroll { 0 } else { rows };
    let mut cropped = HashMap::new();
    for frame in frames {
        let body = match cropped.entry(Arc::as_ptr(frame)) {
            std::collections::hash_map::Entry::Occupied(entry) => Arc::clone(entry.get()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let image = decode_png(frame)?;
                let image = imageops::crop_imm(&image, 0, body_top, width, height - rows).to_image();
                Arc::clone(entry.insert(PackedFrame::encode(&image)?.png))
            }
        };
        *frame = body;
    }
    Ok(Some(strips))
}

fn split_standard_layouts(skin: &mut Skin, layouts: &HashMap<Layout, StoredLayout>) -> io::Result<()> {
    for (&layout, stored) in layouts {
        let prefix = &stored.foreground;
        if stored.legacy_frames <= SHORT_LOOP_FRAMES
            || !skin.encoded_images.contains_key(&format!("{prefix}-0.png"))
            || skin.encoded_images.contains_key(&format!("{prefix}-0@2x.png"))
        {
            continue;
        }
        let names: Vec<_> = (0..stored.legacy_frames).map(|i| format!("{prefix}-{i}.png")).collect();
        let mut frames = names.iter().map(|name| {
            skin.encoded_images.get(name).cloned().ok_or_else(|| invalid("Missing numbered stage frame"))
        }).collect::<io::Result<Vec<_>>>()?;
        let Some(strips) = split_static_sides(layout, &mut frames)? else {
            continue;
        };
        let uses_layout = |row: &[(String, String)]| {
            row.iter().any(|(key, value)| key == "StageBottom" && value == prefix)
        };
        for (slot, strip) in strips {
            let field = if slot == Slot::Left { "StageLeft" } else { "StageRight" };
            let original = skin.rows.iter().find(|(_, row)| uses_layout(row))
                .and_then(|(_, row)| row.iter().find(|(key, _)| key == field))
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| format!("mania-stage-{}", slot.name()));
            let base = match skin.preview_image(&original)? {
                Some((image, DENSITY)) => image.as_ref().clone(),
                Some((image, _)) => resize(&image, image.width() * DENSITY, image.height() * DENSITY)?,
                None => RgbaImage::new(1, 1),
            };
            let combined = combine_side_layers(&base, &strip, slot)?;
            let suffix = prefix.strip_prefix("mania-stage-bottom").unwrap_or_default();
            let name = format!("mania-stage-{}-split{suffix}", slot.name());
            store(skin, &name, &[Arc::new(PackedFrame::encode(&combined)?)], 60.0, true)?;
            for (_, row) in skin.rows.iter_mut().filter(|(_, row)| uses_layout(row)) {
                row_set(row, field, &name);
            }
        }
        skin.encoded_images.extend(names.into_iter().zip(frames));
    }
    Ok(())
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
    let mut layouts=HashMap::<Layout,StoredLayout>::new();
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
                let legacy_frames = stage.output_frames;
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
                layouts.insert(layout, StoredLayout { foreground: prefix, backdrop, legacy_frames });
            }
            let stored = &layouts[&layout];
            if let Some(backdrop)=&stored.backdrop{backdrops.insert(mode,backdrop.clone());}
            row_set(&mut skin.rows.iter_mut().find(|(m,_)|*m==mode).unwrap().1,"StageBottom",&stored.foreground);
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
    if preview.is_none() {
        split_standard_layouts(skin, &layouts)?;
        group_long_stage_frames(skin, FLAT_STAGE_FRAME_LIMIT)?;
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
    fn parallel_bake_matches_serial_across_a_resolution_fallback() {
        let frames = (0..24).map(|index| {
            let image = RgbaImage::from_pixel(16, 10, Rgba([index * 9, 100, 160, 255]));
            Arc::new(PackedFrame::encode(&image).unwrap())
        }).collect();
        let source = BakedSlot::new(Slot::Bottom, Slot::Bottom.viewport(), frames, 6.0, 0);
        let layout = Layout {
            width: 110, gear_width: 216, footer: Some((80, 60, 4, 6)),
            key: Some((428, 448)), hint: true, upscroll: false,
        };
        let renderer = StageForeground::new(layout, Some(&source), &BTreeMap::new(), false).unwrap();
        let hd = renderer.clone().bake_with_workers(usize::MAX, 1).unwrap();
        let mut seen = HashSet::new();
        let budget = hd.frames.iter().filter(|frame| seen.insert(Arc::as_ptr(frame)))
            .take(22).map(|frame| frame.png.len()).sum();
        let serial = renderer.clone().bake_with_workers(budget, 1).unwrap();
        let parallel = renderer.clone().bake_with_workers(budget, 4).unwrap();
        assert_eq!(serial.density, 1);
        assert_eq!(parallel.density, serial.density);
        assert_eq!(parallel.fps, serial.fps);
        assert_eq!(parallel.source_width, serial.source_width);
        assert_eq!(parallel.backdrop, serial.backdrop);
        assert_eq!(parallel.frames.len(), serial.frames.len());
        assert!(parallel.frames.iter().zip(&serial.frames).all(|(a, b)| a.png == b.png));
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
    fn long_standard_foreground_moves_only_static_rows_outside_the_lanes() {
        let frame = |width, height, colour| {
            Arc::new(PackedFrame::encode(&RgbaImage::from_pixel(width, height, Rgba(colour))).unwrap())
        };
        let mut frames = vec![frame(160, 72, [190, 15, 12, 255]); 100];
        frames.extend(vec![frame(160, 72, [14, 173, 25, 255]); 100]);
        let footer = BakedSlot::new(Slot::Bottom, Slot::Bottom.viewport(), frames, 20.0, 0);
        let side = |slot, x, colour| {
            let mut art = RgbaImage::new(160, 960);
            let ornament = RgbaImage::from_pixel(144, 960, Rgba(colour));
            imageops::replace(&mut art, &ornament, x, 0);
            BakedSlot::new(slot, slot.viewport(), vec![Arc::new(PackedFrame::encode(&art).unwrap())], 60.0, 0)
        };
        let left = side(Slot::Left, 0, [200, 80, 28, 255]);
        let right = side(Slot::Right, 16, [26, 89, 160, 255]);
        let sides = BTreeMap::from([(Slot::Left, left), (Slot::Right, right)]);
        for upscroll in [false, true] {
            let layout = Layout {
                width: 216,
                gear_width: 216,
                footer: Some((180, 150, 0, 0)),
                key: Some((370, 410)),
                hint: true,
                upscroll,
            };
            let mut renderer = StageForeground::new(layout, Some(&footer), &sides, false).unwrap();
            let baked = renderer.bake(usize::MAX).unwrap();
            let mut resized = HashMap::new();
            let original: Vec<_> = baked.frames.iter().map(|frame| {
                Arc::clone(resized.entry(Arc::as_ptr(frame)).or_insert_with(|| {
                    let standard = standard_resolution(&frame.decode().unwrap()).unwrap();
                    PackedFrame::encode(&standard).unwrap().png
                }))
            }).collect();
            let mut frames = original.clone();
            let strips = split_static_sides(layout, &mut frames).unwrap().unwrap();
            assert_eq!(strips.len(), 2);
            assert_eq!(frames.len(), original.len());
            for index in [0, original.len() - 1] {
                let before = decode_png(&original[index]).unwrap();
                let body = decode_png(&frames[index]).unwrap();
                assert!(body.height() < 180);
                let top = if upscroll { 0 } else { i64::from(before.height() - body.height()) };
                let mut restored = canvas(before.width(), before.height()).unwrap();
                imageops::replace(&mut restored, &body, 0, top);
                let left = &strips[&Slot::Left];
                let right = &strips[&Slot::Right];
                imageops::overlay(&mut restored, left, 0, 0);
                imageops::overlay(&mut restored, right, i64::from(before.width() - right.width()), 0);
                for (expected, actual) in before.pixels().zip(restored.pixels()) {
                    assert_eq!(expected[3], actual[3]);
                    if expected[3] > 0 {
                        assert_eq!(expected, actual);
                    }
                }
            }

            let mut moving_side = decode_png(original.last().unwrap()).unwrap();
            let y = if upscroll { moving_side.height() - 1 } else { 0 };
            moving_side.put_pixel(4, y, Rgba([12, 67, 89, 255]));
            frames = original;
            *frames.last_mut().unwrap() = PackedFrame::encode(&moving_side).unwrap().png;
            let before = frames.clone();
            assert!(split_static_sides(layout, &mut frames).unwrap().is_none());
            assert!(before.iter().zip(&frames).all(|(a, b)| Arc::ptr_eq(a, b)));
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

    #[test]
    fn large_multi_layout_export_groups_numbered_frames_and_keeps_references() {
        let mut skin = Skin::default();
        let png = PackedFrame::encode(&RgbaImage::from_pixel(2, 2, Rgba([48, 16, 96, 255])))
            .unwrap().png;
        for (keys, stage) in [(4, "stage"), (5, "stage-layout2"), (6, "stage-layout2"), (7, "still")] {
            skin.rows.push((keys, vec![("StageBottom".into(), stage.into())]));
        }
        for filename in ["stage-0.png", "stage-1.png", "stage-layout2-0.png", "stage-layout2-0@2x.png",
                         "stage-layout2-1.png", "still.png", "lightingN-0.png"] {
            skin.encoded_images.insert(filename.into(), png.clone());
        }
        group_long_stage_frames(&mut skin, 5).unwrap();
        assert!(skin.encoded_images.contains_key("stage-0.png"));
        group_long_stage_frames(&mut skin, 4).unwrap();
        assert_eq!(skin.encoded_images.len(), 7);
        assert!(skin.encoded_images.contains_key("lightingN-0.png"));
        assert!(!skin.encoded_images.contains_key("stage-0.png"));
        for ((_, row), path) in skin.rows.iter().zip([
            "stage/stage/stage", "stage/stage-layout2/stage-layout2", "stage/stage-layout2/stage-layout2", "still",
        ]) {
            assert_eq!(row[0].1, path);
            assert!(skin.preview_image(path).unwrap().is_some());
        }
        assert!(Arc::ptr_eq(&skin.encoded_images["stage/stage-layout2/stage-layout2-0@2x.png"], &png));
        assert!(Arc::ptr_eq(&skin.encoded_images["stage/stage/stage-1.png"], &png));
    }

    #[test]
    fn split_follows_archive_compaction_and_updates_shared_layouts() {
        let mut skin = Skin::default();
        let name = "mania-stage-bottom";
        let frames = [200, 55].map(|colour| {
            let mut art = RgbaImage::new(64, STAGE_HEIGHT * DENSITY);
            imageops::replace(&mut art, &RgbaImage::from_pixel(10, 900, Rgba([80, 90, 100, 255])), 1, 0);
            imageops::replace(&mut art, &RgbaImage::from_pixel(16, 120, Rgba([colour, 50, 20, 255])), 24, 820);
            Arc::new(PackedFrame::encode(&art).unwrap())
        });
        for key in [4, 6] {
            skin.rows.push((key, vec![("StageBottom".into(), name.into())]));
        }
        let layout = Layout { width: 8, gear_width: 8, footer: None, key: None, hint: false, upscroll: false };
        let layouts = HashMap::from([(layout, StoredLayout { foreground: name.into(), backdrop: None, legacy_frames: 600 })]);
        store(&mut skin, name, &frames, 0.2, true).unwrap();
        split_standard_layouts(&mut skin, &layouts).unwrap();
        assert_eq!(decode_png(&skin.encoded_images[&format!("{name}-0.png")]).unwrap().height(), 480);
        assert!(compact_large_foregrounds(&mut skin, 1));
        split_standard_layouts(&mut skin, &layouts).unwrap();
        assert!(!skin.encoded_images.contains_key(&format!("{name}-0@2x.png")));
        assert!(decode_png(&skin.encoded_images[&format!("{name}-599.png")]).unwrap().height() < 100);
        assert!(skin.encoded_images.contains_key("mania-stage-left-split@2x.png"));
        assert!(skin.rows.iter().all(|(_, row)| row.iter().any(|(field, value)| {
            field == "StageLeft" && value == "mania-stage-left-split"
        })));
    }
}
