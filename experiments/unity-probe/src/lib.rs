//! Candidate asset graph: bounded UnityFS reads, strict TypeTrees and texture pixels.
//! Only caller-registered local bundles may be opened. No extraction of unrelated assets.
use respect2mania::{bundle::{Archive,Entry},sprite::BottomRect,texture};
use std::{borrow::Cow,collections::{BTreeMap,HashMap},io::{Cursor,Read,Seek,SeekFrom},path::{Path,PathBuf},sync::Arc};
use unity_asset_binary::{
    asset::{header::SerializedFileHeader, ObjectInfo, SerializedFile,SerializedFileParser, SerializedType},
    object::UnityObject,
    reader::{BinaryReader, ByteOrder},
    typetree::{TypeTree,TypeTreeRegistry,TypeTreeParseMode,TypeTreeParseOptions,TypeTreeSerializer},
};
use unity_asset_core::{UnityClass, UnityValue};
pub mod export_cli;
pub mod export_progress;
pub mod prefab;
pub mod selection;
pub mod sounds;
pub mod stage_video;
mod tpk;

const MAX_ASSET:u64=256*1024*1024;
const MAX_METADATA:u64=32*1024*1024;
const MAX_CACHE:u64=512*1024*1024;
const MAX_OBJECT:u32=128*1024*1024;
const MAX_RESOURCE:u64=128*1024*1024;
const GENERIC_TYPELESS_DATA_LIMIT: u32 = 1_000_000;

#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct ObjectId{pub cab:usize,pub path_id:i64}
#[derive(Clone,Debug)]
struct Location{bundle:PathBuf,index:usize,entry:Entry}

fn local_pack_files(packs: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(packs).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry.file_type().map_err(|error| error.to_string())?.is_file() {
            paths.push(entry.path());
            if paths.len() > 10_000 { return Err("Too many local pack files".into()); }
        }
    }
    paths.sort();
    Ok(paths)
}

fn entry_range(location: &Location, offset: u64, size: usize) -> Result<Vec<u8>, String> {
    if offset.checked_add(size as u64).is_none_or(|end| end > location.entry.size) {
        return Err("Unity object or resource outside bundle entry".into());
    }
    let mut archive = Archive::open(&location.bundle).map_err(|error| error.to_string())?;
    let mut reader = archive.entry_reader(location.index).map_err(|error| error.to_string())?;
    reader.seek(SeekFrom::Start(offset)).map_err(|error| error.to_string())?;
    let mut data = vec![0; size];
    reader.read_exact(&mut data).map_err(|error| error.to_string())?;
    Ok(data)
}

fn serialized_read_size(location: &Location) -> Result<usize, String> {
    if location.entry.size <= MAX_ASSET { return Ok(location.entry.size as usize); }
    // The upstream parser supports lazy objects, so only the header and metadata
    // need to be contiguous for large packs. Object bodies are read on demand.
    let header = entry_range(location, 0, 48)?;
    let mut reader = BinaryReader::new(&header, ByteOrder::Big);
    let header = SerializedFileHeader::from_reader(&mut reader).map_err(|error| format!("SerializedFile header: {error:?}"))?;
    header.validate().map_err(|error| format!("SerializedFile header: {error:?}"))?;
    if header.version < 9 || header.file_size != location.entry.size || header.data_offset > MAX_METADATA {
        return Err("Large SerializedFile metadata outside supported range".into());
    }
    Ok(header.data_offset as usize)
}
pub struct AssetStore{
    entries:Vec<Location>,
    names:BTreeMap<String,Vec<usize>>,
    loaded:HashMap<usize,SerializedFile>,
    loaded_bytes:u64,
    registry:Option<Arc<dyn TypeTreeRegistry>>,
}
fn name_key(path:&str)->Result<String,String>{
    let name=path.rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty()||name=="."||name==".."||name.chars().any(char::is_control){
        return Err("Invalid internal CAB/resource name".into());
    }
    Ok(name.to_ascii_lowercase())
}
fn get_int(value:&UnityValue,name:&str)->Result<i64,String>{
    value.as_object().and_then(|v|v.get(name)).and_then(UnityValue::as_i64).ok_or_else(||format!("Missing or invalid integer field {name}"))
}
fn bytes(value:&UnityValue)->Result<Vec<u8>,String>{
    if let Some(data)=value.as_bytes(){
        if data.len() as u64>MAX_RESOURCE{return Err("Texture byte budget exceeded".into());}
        return Ok(data.to_vec());
    }
    if let Some(data)=value.as_array(){
        if data.len() as u64>MAX_RESOURCE{return Err("Texture byte budget exceeded".into());}
        return data.iter().map(|v|v.as_i64().and_then(|n|u8::try_from(n).ok()).ok_or_else(||"Invalid texture byte".into())).collect();
    }
    Err("Unsupported texture byte value".into())
}

fn object_type_tree<'a>(file: &'a SerializedFile, info: &ObjectInfo) -> Result<Cow<'a, TypeTree>, String> {
    let internal = if info.type_index >= 0 {
        file.types.get(info.type_index as usize)
    } else {
        file.types.iter().find(|serialized| serialized.class_id == info.type_id)
    };
    if let Some(serialized) = internal.filter(|item| file.enable_type_tree && !item.type_tree.is_empty()) {
        return Ok(Cow::Borrowed(&serialized.type_tree));
    }
    file.type_tree_registry.as_ref()
        .and_then(|registry| registry.resolve(&file.unity_version, info.type_id))
        .map(|tree| Cow::Owned(tree.as_ref().clone()))
        .ok_or_else(|| "Object has no complete TypeTree properties; supply a compatible TPK/schema".into())
}

fn parse_large_inline_texture(
    tree: &TypeTree,
    ref_types: &[SerializedType],
    reader: &mut BinaryReader<'_>,
    info: ObjectInfo,
) -> Result<UnityObject, String> {
    let (index, image) = tree.nodes.first().and_then(|root| {
        root.children.iter().enumerate().find(|(_, field)| {
            field.type_name == "TypelessData" && matches!(field.name.as_str(), "image data" | "m_ImageData")
        })
    }).ok_or("Missing inline Texture2D image field")?;
    let options = TypeTreeParseOptions { mode: TypeTreeParseMode::Strict };
    let mut prefix = TypeTreeSerializer::new(tree)
        .parse_object_prefix_detailed_with_ref_types(reader, options, index, ref_types)
        .map_err(|error| format!("Texture2D metadata: {error:?}"))?;
    let length = reader.read_i32().map_err(|error| error.to_string())?;
    let length = u32::try_from(length).map_err(|_| "Negative Texture2D byte count")?;
    // The generic parser limits TypelessData to one million bytes. Texture data
    // has its own byte budget, and the reader checks the serialized object boundary.
    if length <= GENERIC_TYPELESS_DATA_LIMIT || u64::from(length) > MAX_RESOURCE || !prefix.warnings.is_empty() {
        return Err("Invalid large inline texture".into());
    }
    let data = reader.read_bytes(length as usize).map_err(|error| error.to_string())?;
    prefix.properties.insert(image.name.clone(), UnityValue::Bytes(data));
    let mut class = UnityClass::new(info.type_id, "Texture2D".into(), info.path_id.to_string());
    class.update_properties(prefix.properties);
    Ok(UnityObject::from_info_and_class(info, class))
}

#[cfg(test)]
mod texture_tests {
    use super::*;
    use unity_asset_binary::typetree::TypeTreeNode;

    #[test]
    fn inline_image_uses_the_texture_budget_and_requires_all_bytes() {
        let mut tree = TypeTree::new();
        let mut root = TypeTreeNode::with_info("Texture2D".into(), "Base".into(), -1);
        root.children.push(TypeTreeNode::with_info("int".into(), "m_Width".into(), 4));
        root.children.push(TypeTreeNode::with_info("TypelessData".into(), "image data".into(), -1));
        tree.add_node(root);

        let length = 1_036_800u32;
        let mut data = 1920i32.to_le_bytes().to_vec();
        data.extend_from_slice(&length.to_le_bytes());
        data.resize(data.len() + length as usize, 17);
        let info = ObjectInfo::new(42, 0, data.len() as u32, 28, 0);
        let mut reader = BinaryReader::new(&data, ByteOrder::Little);
        let result = parse_large_inline_texture(&tree, &[], &mut reader, info.clone()).unwrap();
        assert_eq!(result.get("m_Width").and_then(UnityValue::as_i64), Some(1920));
        assert_eq!(result.get("image data").and_then(UnityValue::as_bytes), Some(&data[8..]));

        let mut truncated = BinaryReader::new(&data[..data.len() - 1], ByteOrder::Little);
        assert!(parse_large_inline_texture(&tree, &[], &mut truncated, info).is_err());
    }
}

impl Default for AssetStore{fn default()->Self{Self::new()}}
impl AssetStore{
    pub fn new()->Self{Self{entries:vec![],names:BTreeMap::new(),loaded:HashMap::new(),loaded_bytes:0,registry:None}}
    pub fn clear_cache(&mut self){self.loaded.clear();self.loaded_bytes=0;}
    pub fn load_tpk(&mut self,path:&Path)->Result<(),String>{
        let registry=tpk::load(path)?;
        self.registry=Some(Arc::new(registry));self.clear_cache();Ok(())
    }
    pub fn add_bundle(&mut self,path:&Path)->Result<(),String>{
        let path=path.canonicalize().map_err(|e|e.to_string())?;
        if self.entries.iter().any(|l|l.bundle==path){return Ok(());}
        let archive=Archive::open(&path).map_err(|e|e.to_string())?;
        let pending=archive.entries().iter().enumerate().map(|(index,entry)|{
            Ok((name_key(&entry.name)?,Location{bundle:path.clone(),index,entry:entry.clone()}))
        }).collect::<Result<Vec<_>,String>>()?;
        for (name,location) in pending{
            self.names.entry(name).or_default().push(self.entries.len());self.entries.push(location);
        }
        Ok(())
    }
    fn lookup(&self,name:&str,source:Option<usize>,serialized:bool)->Result<usize,String>{
        let key=name_key(name)?;
        let ids=self.names.get(&key).ok_or_else(||format!("Internal file not registered: {name}"))?;
        let matches=ids.iter().copied().filter(|&id|(self.entries[id].entry.flags&4!=0)==serialized).collect::<Vec<_>>();
        if let Some(source)=source.and_then(|id|self.entries.get(id)){
            let same=matches.iter().copied().filter(|&id|self.entries[id].bundle==source.bundle).collect::<Vec<_>>();
            if same.len()==1{return Ok(same[0]);}
            if same.len()>1{return Err(format!("Ambiguous file inside bundle: {name}"));}
        }
        if matches.len()==1{Ok(matches[0])}else{Err(format!("Missing or ambiguous internal file: {name}"))}
    }
    pub fn cab(&self,name:&str)->Result<usize,String>{self.lookup(name,None,true)}
    fn location(&self,id:usize)->Result<&Location,String>{self.entries.get(id).ok_or_else(||"Unknown CAB index".into())}
    fn load(&mut self,id:usize)->Result<&SerializedFile,String>{
        if !self.loaded.contains_key(&id){
            let location=self.location(id)?.clone();
            if location.entry.flags&4==0{return Err("Invalid SerializedFile entry".into());}
            let size = serialized_read_size(&location)?;
            if self.loaded_bytes + size as u64 > MAX_CACHE { self.clear_cache(); }
            let data = entry_range(&location, 0, size)?;
            let mut file=SerializedFileParser::from_bytes(data).map_err(|e|format!("SerializedFile parse failed: {e:?}"))?;
            if let Some(registry)=&self.registry{file.set_type_tree_registry(Some(registry.clone()));}
            self.loaded_bytes+=size as u64;self.loaded.insert(id,file);
        }
        Ok(self.loaded.get(&id).expect("loaded CAB"))
    }
    pub fn resolve(&mut self,source:usize,file_id:i32,path_id:i64)->Result<Option<ObjectId>,String>{
        if path_id==0{return Ok(None);}
        if file_id<0{return Err("Negative external file ID".into());}
        let target=if file_id==0{source}else{
            let path=self.load(source)?.externals.get((file_id-1)as usize).ok_or("External file ID outside table")?.path.clone();
            self.lookup(&path,Some(source),true)?
        };
        if self.load(target)?.find_object(path_id).is_none(){return Err(format!("Object {path_id} not found in CAB"));}
        Ok(Some(ObjectId{cab:target,path_id}))
    }
    pub fn resolve_value(&mut self,source:usize,value:&UnityValue)->Result<Option<ObjectId>,String>{
        let file_id=i32::try_from(get_int(value,"m_FileID")?).map_err(|_|"File ID out of range")?;
        self.resolve(source,file_id,get_int(value,"m_PathID")?)
    }
    pub fn class_id(&mut self,id:ObjectId)->Result<i32,String>{
        self.load(id.cab)?.find_object(id.path_id).map(|o|o.type_id).ok_or_else(||"Object path ID not found".into())
    }
    pub fn objects_of_class(&mut self,cab:usize,class_id:i32)->Result<Vec<ObjectId>,String>{
        Ok(self.load(cab)?.objects.iter().filter(|o|o.type_id==class_id).map(|o|ObjectId{cab,path_id:o.path_id}).collect())
    }
    pub fn bundle_cabs(&self,path:&Path)->Result<Vec<usize>,String>{
        let path=path.canonicalize().map_err(|e|e.to_string())?;
        Ok(self.entries.iter().enumerate().filter_map(|(i,l)|(l.bundle==path&&l.entry.flags&4!=0).then_some(i)).collect())
    }
    pub fn read(&mut self,id:ObjectId)->Result<UnityObject,String>{
        let file=self.load(id.cab)?;
        let object=file.find_object_handle(id.path_id).ok_or("Object path ID not found")?;
        if object.byte_size()>MAX_OBJECT{return Err("Object size budget exceeded".into());}
        let options = TypeTreeParseOptions { mode: TypeTreeParseMode::Strict };
        let parsed = if file.data().len() as u64 >= file.header.file_size {
            object.read_with_options(options).map_err(|error| format!("TypeTree read failed: {error:?}"))?
        } else {
            let info = object.info().clone();
            let bytes = entry_range(self.location(id.cab)?, info.byte_start, info.byte_size as usize)?;
            let file = self.load(id.cab)?;
            let tree = object_type_tree(file, &info)?;
            let mut reader = BinaryReader::new(&bytes, file.header.byte_order());
            let serializer = TypeTreeSerializer::new(&tree);
            let output = serializer.parse_object_detailed_with_ref_types(&mut reader, options, &file.ref_types)
                .map_err(|error| format!("TypeTree read failed: {error:?}"))?;
            if !output.warnings.is_empty() { return Err("Incomplete streamed TypeTree properties".into()); }
            let class_name = unity_asset_core::get_class_name(info.type_id).unwrap_or_else(|| format!("Class_{}", info.type_id));
            let mut class = UnityClass::new(info.type_id, class_name, id.path_id.to_string());
            class.update_properties(output.properties);
            UnityObject::from_info_and_class(info, class)
        };
        if !parsed.typetree_warnings().is_empty()||parsed.property_names().is_empty(){return Err("Object has no complete TypeTree properties; supply a compatible TPK/schema".into());}
        Ok(parsed)
    }

    fn read_large_inline_texture(&mut self, id: ObjectId) -> Result<UnityObject, String> {
        let file = self.load(id.cab)?;
        let object = file.find_object_handle(id.path_id).ok_or("Texture2D path ID not found")?;
        if object.class_id() != 28 || object.byte_size() <= GENERIC_TYPELESS_DATA_LIMIT || object.byte_size() > MAX_OBJECT {
            return Err("Invalid large inline Texture2D object".into());
        }
        let info = object.info().clone();
        let data = entry_range(self.location(id.cab)?, info.byte_start, info.byte_size as usize)?;
        let file = self.load(id.cab)?;
        let schema = object_type_tree(file, &info)?;
        let mut reader = BinaryReader::new(&data, file.header.byte_order());
        parse_large_inline_texture(&schema, &file.ref_types, &mut reader, info)
    }

    pub fn read_resource(&self,source:usize,path:&str,offset:u64,size:u64)->Result<Vec<u8>,String>{
        if size>MAX_RESOURCE{return Err("Stream resource exceeds read budget".into());}
        let id=self.lookup(path,Some(source),false)?;
        let location=self.location(id)?;
        entry_range(location, offset, size as usize)
    }
    pub fn decode_texture(&mut self,id:ObjectId)->Result<image::RgbaImage,String>{
        self.decode_texture_pixels(id, None).map(|(pixels, _)| pixels)
    }

    fn decode_texture_pixels(&mut self, id: ObjectId, region: Option<BottomRect>) -> Result<(image::RgbaImage, [u32; 2]), String> {
        let object = self.read(id).or_else(|error| self.read_large_inline_texture(id).map_err(|_| error))?;
        if object.class_id()!=28{return Err("Object is not Texture2D".into());}
        let integer=|name:&str|object.get(name).and_then(UnityValue::as_i64).ok_or_else(||format!("Missing Texture2D {name}"));
        let width=usize::try_from(integer("m_Width")?).map_err(|_|"Invalid width")?;
        let height=usize::try_from(integer("m_Height")?).map_err(|_|"Invalid height")?;
        let format=i32::try_from(integer("m_TextureFormat")?).map_err(|_|"Invalid texture format")?;
        let format_enum=texture::Format::from_unity(format).ok_or("Unsupported Unity texture format")?;
        let expected = match region {
            Some(_) => texture::atlas_mip0_size(format_enum, width, height),
            None => texture::mip0_size(format_enum, width, height),
        }.map_err(|error| format!("Texture {width}×{height} (format {format}): {error}"))?;
        let dims = [width as u32, height as u32];
        let inline: Cow<'_, [u8]> = match object.get("image data").or_else(|| object.get("m_ImageData")) {
            Some(UnityValue::Bytes(data)) => Cow::Borrowed(data.as_slice()),
            Some(value) => Cow::Owned(bytes(value)?),
            None => Cow::Borrowed(&[]),
        };
        if !inline.is_empty() {
            if inline.len() < expected { return Err("Inline texture is smaller than mip0".into()); }
            let image = match region {
                Some(rect) => texture::decode_region(format_enum, [width, height], rect, &mut Cursor::new(inline), 0),
                None => texture::decode_mip0(format_enum, width, height, &inline, true),
            };
            return image.map(|pixels| (pixels, dims)).map_err(|error| error.to_string());
        }
        let stream=object.get("m_StreamData").ok_or("Texture has no inline or stream data")?;
        let offset=u64::try_from(get_int(stream,"offset")?).map_err(|_|"Negative stream offset")?;
        let size=u64::try_from(get_int(stream,"size")?).map_err(|_|"Negative stream size")?;
        let path=stream.as_object().and_then(|s|s.get("path")).and_then(UnityValue::as_str).ok_or("Stream path missing")?;
        if size<expected as u64{return Err("Stream smaller than texture mip0".into());}
        let image = if let Some(rect) = region {
            let resource = self.lookup(path, Some(id.cab), false)?;
            let location = self.location(resource)?;
            if offset.checked_add(expected as u64).is_none_or(|end| end > location.entry.size) {
                return Err("Stream texture outside entry".into());
            }
            let mut archive = Archive::open(&location.bundle).map_err(|error| error.to_string())?;
            let mut reader = archive.entry_reader(location.index).map_err(|error| error.to_string())?;
            texture::decode_region(format_enum, [width, height], rect, &mut reader, offset)
        } else {
            let data = self.read_resource(id.cab, path, offset, expected as u64)?;
            texture::decode_mip0(format_enum, width, height, &data, true)
        };
        image.map(|pixels| (pixels, dims)).map_err(|error| error.to_string())
    }
}
