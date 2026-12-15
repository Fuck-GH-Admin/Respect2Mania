//! Native archive writing and custom-note subset of populate().
use crate::layout::{column_widths,skin_filename,DEFAULT_NAME,REPOSITORY_URL};
use crate::note_design::{custom_note_parts,Lane,NoteDesign,Shape,Colour,TrackDesign};
use crate::original_notes::{SourceLanes,prepare_original_notes};
use image::{codecs::png::PngEncoder,ImageEncoder,RgbaImage};
use std::collections::{BTreeMap,HashMap,HashSet};
use std::fs::{self,OpenOptions};
use std::io::{self,Cursor,Seek,Write};
use std::path::{Path,PathBuf};
use std::sync::Arc;
use zip::{write::SimpleFileOptions,CompressionMethod,ZipWriter};

pub const STABLE_IMPORT_RESTART_WARNING: &str =
    "This skin has many images. If osu!stable closes after importing it, reopen osu! and select the installed skin.";

fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput,message) }
fn zip_error(error: zip::result::ZipError) -> io::Error { io::Error::other(error) }
fn one_line(s:&str)->String { s.lines().collect::<Vec<_>>().join(" ").trim().replace("//","/") }
fn pair(row:&mut Vec<(String,String)>,k:&str,v:impl ToString) {row.push((k.to_owned(),v.to_string()));}
#[derive(Clone, Default)]
pub struct Skin {
    pub rows: Vec<(usize,Vec<(String,String)>)>,
    pub images: BTreeMap<String,Arc<RgbaImage>>,
    pub extra: BTreeMap<String,Vec<u8>>,
    /// Pre-encoded PNGs from long stage bakes. Shared across animation aliases.
    pub encoded_images: BTreeMap<String,Arc<Vec<u8>>>,
    pub combo_overlap: Option<i32>,
    pub health_hud: Option<crate::gear::HealthHud>,
}
impl Skin {
    pub fn may_require_stable_restart(&self) -> bool {
        // A first-import failure was reproduced in stable with 28,800 PNG entries.
        let image_count = self.images.len() + self.encoded_images.len();
        image_count >= 28_800
    }

    /// Resolve a legacy sprite, preferring high-resolution art and frame zero
    /// of an animation when a static sprite isn't present.
    pub fn preview_image(&self, name: &str) -> io::Result<Option<(Arc<RgbaImage>, u32)>> {
        for (suffix, density) in [("@2x", 2), ("", 1)] {
            for frame in ["", "-0"] {
                let file = format!("{name}{frame}{suffix}.png");
                if let Some(image) = self.images.get(&file) {
                    return Ok(Some((image.clone(), density)));
                }
                if let Some(png) = self.encoded_images.get(&file) {
                    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                        .map_err(io::Error::other)?.into_rgba8();
                    return Ok(Some((Arc::new(image), density)));
                }
            }
        }
        Ok(None)
    }

    pub fn ini(&self,name:&str,author:&str)->String {
        let name=one_line(name); let author=one_line(author);
        let mut lines=vec!["[General]".to_owned(),
            format!("Name: {}",if name.is_empty(){DEFAULT_NAME}else{&name}),
            format!("Author: {}",if author.is_empty(){"DJMAX RESPECT V"}else{&author}),
            "Version: 2.7".into(),"AnimationFramerate: 60".into(),
            format!("// Exported with Respect2Mania: {REPOSITORY_URL}")];
        if let Some(overlap)=self.combo_overlap {
            lines.extend(["".to_owned(),"[Fonts]".into(),"ComboPrefix: combo".into(),format!("ComboOverlap: {overlap}")]);
        }
        for (keys,row) in &self.rows {
            lines.extend(["".to_owned(),"[Mania]".into(),format!("Keys: {keys}")]);
            lines.extend(row.iter().map(|(k,v)|format!("{k}: {v}")));
        }
        lines.join("\r\n")+"\r\n"
    }
    fn add_lane(&mut self,mode:usize,index:usize,lane:&Lane)->[String;4] {
        std::array::from_fn(|part|{
            let name=format!("note-{mode}k-{index}{}",["","h","l","t"][part]);
            self.images.insert(format!("{name}.png"),lane.parts[part].clone());
            for (i,frame) in lane.animations[part].iter().enumerate(){
                self.images.insert(format!("{name}-{i}.png"),frame.clone());
            }
            name
        })
    }
}

fn mania_row(mode: usize, upscroll: bool) -> io::Result<Vec<(String, String)>> {
    let widths = column_widths(mode).ok_or_else(|| invalid("无效键数。"))?;
    let mut row = Vec::new();
    pair(&mut row, "ColumnStart", 320 - widths.iter().sum::<u32>() / 2);
    pair(&mut row, "ColumnWidth", widths.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
    if mode == 10 {
        // The exported Gear frames one playfield. Stable otherwise splits 10K into two.
        pair(&mut row, "SplitStages", 0);
    }
    for (key, value) in [("HitPosition", "405"), ("JudgementLine", "1"), ("NoteBodyStyle", "0"),
        ("NoteFlipWhenUpsideDownT", "1"), ("KeysUnderNotes", "1")]
    {
        pair(&mut row, key, value);
    }
    if upscroll { pair(&mut row, "UpsideDown", "1"); }
    Ok(row)
}

fn apply_track_colours(row: &mut Vec<(String, String)>, tracks: &[TrackDesign]) {
    for (index, track) in tracks.iter().enumerate() {
        if let Some([r, g, b]) = track.track_colour {
            pair(row, &format!("Colour{}", index + 1), format!("{r},{g},{b},255"));
        }
    }
}

pub fn default_note_skin(modes: &[usize], design: &NoteDesign, upscroll: bool) -> io::Result<Skin> {
    let mut rows = Vec::with_capacity(modes.len());
    for &mode in modes {
        let mut row = mania_row(mode, upscroll)?;
        apply_track_colours(&mut row, &design.for_mode(mode)?);
        rows.push((mode, row));
    }
    Ok(Skin { rows, ..Skin::default() })
}

pub fn custom_skin(modes:&[usize],design:&NoteDesign,upscroll:bool)->io::Result<Skin>{
    design.validate()?;
    if modes.is_empty() || modes.iter().collect::<HashSet<_>>().len()!=modes.len(){return Err(invalid("键数不能为空或重复。"));}
    let mut skin=Skin::default();
    let mut lane_names=BTreeMap::<(Shape,Colour),[String;4]>::new();
    for &mode in modes{
        let mut row = mania_row(mode, upscroll)?;
        let tracks = design.for_mode(mode)?;
        for (index,track) in tracks.iter().enumerate(){
            let shape=track.shape.unwrap_or(design.shape);
            let colour=track.note_colour.unwrap_or_else(||design.colour(shape));
            if !lane_names.contains_key(&(shape,colour)){
                let lane=custom_note_parts(shape,colour,design.scale)?;
                lane_names.insert((shape,colour),skin.add_lane(mode,index,&lane));
            }
            let names=&lane_names[&(shape,colour)];
            for (suffix,name) in ["","H","L","T"].into_iter().zip(names){
                pair(&mut row,&format!("NoteImage{index}{suffix}"),name);
            }
        }
        apply_track_colours(&mut row, &tracks);
        skin.rows.push((mode,row));
    }
    Ok(skin)
}
/// Note-only OSK from already extracted original DJMAX lane artwork.
/// Gear, decorations and other components are separate conversion stages.
pub fn original_note_skin(sources:&SourceLanes,modes:&[usize],design:&NoteDesign,upscroll:bool,djmax_8k_lr:bool)->io::Result<Skin>{
    let prepared=prepare_original_notes(sources,modes,design,djmax_8k_lr)?;
    let mut skin=Skin::default();
    let mut lane_names=HashMap::<*const Lane,[String;4]>::new();
    for &mode in modes{
        let mut row = mania_row(mode, upscroll)?;
        for (index,lane) in prepared[&mode].iter().enumerate(){
            let key=Arc::as_ptr(lane);
            let names=lane_names.entry(key).or_insert_with(||skin.add_lane(mode,index,lane));
            for (suffix,name) in ["","H","L","T"].into_iter().zip(names.iter()){
                pair(&mut row,&format!("NoteImage{index}{suffix}"),name);
            }
        }
        apply_track_colours(&mut row, &design.for_mode(mode)?);
        skin.rows.push((mode,row));
    }
    Ok(skin)
}
fn safe_entry(name:&str)->bool{
    !name.is_empty() && !name.contains(['\\',':','\0']) && !name.chars().any(char::is_control) &&
    name.split('/').all(|part|!part.is_empty()&&part!="."&&part!="..")
}
pub fn write_archive<W:Write+Seek>(skin:&Skin,stream:W,name:&str,author:&str)->io::Result<W>{
    if skin.images.is_empty() && skin.encoded_images.is_empty() && skin.extra.is_empty() {
        return Err(invalid("没有可导出的素材。"));
    }
    let mut used=HashSet::from(["skin.ini".to_owned()]);
    let mut modes=HashSet::new();
    for (keys,row) in &skin.rows{
        if column_widths(*keys).is_none()||!modes.insert(*keys)||row.iter().any(|(k,v)|k.is_empty()||k.contains(['\n','\r',':','[',']'])||v.contains(['\n','\r'])){
            return Err(invalid("无效 skin.ini 配置。"));
        }
    }
    for name in skin.images.keys().chain(skin.extra.keys()).chain(skin.encoded_images.keys()){
        if !safe_entry(name)||!used.insert(name.to_ascii_lowercase()){return Err(invalid("无效或重复的归档文件名。"));}
    }
    let mut zip=ZipWriter::new(stream);
    let options=SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("skin.ini",options).map_err(zip_error)?;
    zip.write_all(&[0xef,0xbb,0xbf])?;
    zip.write_all(skin.ini(name,author).as_bytes())?;
    let mut counts=HashMap::<*const RgbaImage,usize>::new();
    for img in skin.images.values(){*counts.entry(Arc::as_ptr(img)).or_default()+=1;}
    let mut encoded=HashMap::<*const RgbaImage,Vec<u8>>::new();
    for (filename,img) in &skin.images{
        let key=Arc::as_ptr(img);
        if !encoded.contains_key(&key){
            let mut data=Vec::new();
            PngEncoder::new(&mut data).write_image(img.as_raw(),img.width(),img.height(),image::ExtendedColorType::Rgba8).map_err(io::Error::other)?;
            encoded.insert(key,data);
        }
        let data=&encoded[&key];
        zip.start_file(filename,options.large_file(data.len() as u64>=0x7fff_ffff)).map_err(zip_error)?;
        zip.write_all(data)?;
        let remaining=counts.get_mut(&key).expect("image counted");
        *remaining-=1;
        if *remaining==0{encoded.remove(&key);}
    }
    for (filename,data) in &skin.encoded_images{
        if !filename.to_ascii_lowercase().ends_with(".png")||!data.starts_with(b"\x89PNG\r\n\x1a\n"){
            return Err(invalid("Invalid pre-encoded skin PNG"));
        }
        zip.start_file(filename,options.large_file(data.len() as u64>=0x7fff_ffff)).map_err(zip_error)?;
        zip.write_all(data.as_slice())?;
    }
    for (filename,data) in &skin.extra{
        zip.start_file(filename,options.large_file(data.len() as u64>=0x7fff_ffff)).map_err(zip_error)?;
        zip.write_all(data)?;
    }
    zip.finish().map_err(zip_error)
}
pub fn write_skin(skin:&Skin,path:&Path,name:&str,author:&str)->io::Result<PathBuf>{
    if path.is_dir() {
        return write_skin_file(skin, &path.join(skin_filename(name)), name, author);
    }
    write_skin_file(skin, path, name, author)
}

/// Treats the selected destination as a filename, as in the save dialog.
pub fn write_skin_file(skin: &Skin, path: &Path, name: &str, author: &str) -> io::Result<PathBuf> {
    let destination = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("osk")) {
        path.to_owned()
    } else {
        path.with_extension("osk")
    };
    publish_new(&destination, |file| write_archive(skin, file, name, author))?;
    Ok(destination)
}

#[cfg(windows)]
fn publish_staged(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};

    // Canonicalizing the common directory produces an extended-length Windows path.
    let directory = source.parent().unwrap_or(Path::new(".")).canonicalize()?;
    let wide_path = |path: &Path| -> io::Result<Vec<u16>> {
        let filename = path.file_name().ok_or_else(|| invalid("Missing output filename"))?;
        let mut wide: Vec<_> = directory.join(filename).as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(invalid("Output path contains a null character"));
        }
        wide.push(0);
        Ok(wide)
    };
    let source = wide_path(source)?;
    let destination = wide_path(destination)?;
    // Both strings are nul-terminated and point into live buffers. Publish by a same-volume
    // rename which fails if the destination already exists, including on FAT32 and exFAT.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn publish_staged(source: &Path, destination: &Path) -> io::Result<()> {
    use rustix::{
        fs::{renameat_with, RenameFlags, CWD},
        io::Errno,
    };

    // Same-directory rename works on removable filesystems without hard links.
    match renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(Errno::NOSYS | Errno::INVAL | Errno::OPNOTSUPP) => link_staged(source, destination),
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn publish_staged(source: &Path, destination: &Path) -> io::Result<()> {
    link_staged(source, destination)
}

#[cfg(not(windows))]
fn link_staged(source: &Path, destination: &Path) -> io::Result<()> {
    fs::hard_link(source, destination)?;
    match fs::remove_file(source) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Shared no-clobber publisher for generated skins and practice maps.
pub(crate) fn publish_new<F>(destination:&Path,write:F)->io::Result<()>
where F:FnOnce(std::fs::File)->io::Result<std::fs::File> {
    // Stage in a same-directory file opened exclusively, then publish after the complete write.
    let parent=destination.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut staged=None;
    for n in 0..100u32{
        let temp=parent.join(format!(".respect2mania-{}-{n}.partial",std::process::id()));
        match OpenOptions::new().write(true).read(true).create_new(true).open(&temp){
            Ok(file)=>{staged=Some((temp,file));break;},
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,
            Err(e)=>return Err(e),
        }
    }
    let (temp,file)=staged.ok_or_else(||io::Error::new(io::ErrorKind::AlreadyExists,"No free staging file"))?;
    let result = (|| {
        let file = write(file)?;
        file.sync_all()?;
        drop(file);
        publish_staged(&temp, destination)
    })();
    // A successful rename freed the staging name for another export. Only clean up on failure.
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
pub fn archive_bytes(skin:&Skin,name:&str,author:&str)->io::Result<Vec<u8>>{
    write_archive(skin,Cursor::new(Vec::new()),name,author).map(Cursor::into_inner)
}
