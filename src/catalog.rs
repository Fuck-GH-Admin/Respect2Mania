//! Read the Unity Addressables v2 catalog used by DJMAX.
//! Port of catalog.py; game installation files are read-only.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

const NULL: u32 = u32::MAX;
const SEGMENTED: u32 = 0x4000_0000;
const UTF16: u32 = 0x8000_0000;
const MASK: u32 = 0x3fff_ffff;

pub const CATEGORIES: [(&str, &str); 5] = [
    ("note", "音符"), ("gear", "Gear"), ("judgement", "判定"),
    ("coolbomb", "Coolbomb"), ("combo", "连击"),
];
pub const CUSTOM_NOTE: &str = "NoteCustom";
pub const DEFAULT_NOTE: &str = "NoteTradition";
pub const DEFAULT_GEAR: &str = "GearBus";
pub const DEFAULT_JUDGEMENT: &str = "JudgementPixelArt";
pub const DEFAULT_COOLBOMB: &str = "CoolbombTradition";
pub const DEFAULT_COMBO: &str = "ComboDefault";

const SOURCE_PREFIXES: [(&str, &str); 10] = [
    ("note", "Skins/Notes/"), ("gear", "Gears/Prefabs/"),
    ("judgement", "Skins/Judgments/"), ("coolbomb", "Skins/Coolbombs/"),
    ("combo", "Prefabs/Gear/ComboSkins/"), ("mini_note", "Prefabs/MiniNoteV2s/"),
    ("mini_gear", "MiniGear/"), ("gear_assets", "Gears/"),
    ("gear_shared", "Prefabs/Gear/"), ("skin_shared", "Assets/ReferenceResources/Skins/"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub category: &'static str,
    pub name: String,
    pub address: String,
    pub internal_id: String,
    pub bundles: Vec<String>,
    pub resource_type: String,
}

pub type Catalog = BTreeMap<&'static str, Vec<Asset>>;

pub fn matching_coolbomb<'a>(catalog: &'a Catalog, note: &str) -> Option<&'a str> {
    let suffix = note.strip_prefix("Note")?;
    if note == CUSTOM_NOTE || suffix.is_empty() {
        return None;
    }
    catalog.get("coolbomb")?.iter().find_map(|asset| {
        (asset.name.strip_prefix("Coolbomb") == Some(suffix)).then_some(asset.name.as_str())
    })
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

struct Reader<'a> {
    data: &'a [u8],
    strings: HashMap<(u32, &'static str), String>,
    bundles: HashMap<u32, String>,
}

fn array_words<const N: usize>(bytes: &[u8]) -> io::Result<Vec<[u32; N]>> {
    let width = N.checked_mul(4).filter(|&n| n > 0).ok_or_else(|| invalid("无效的数据项长度。"))?;
    let chunks = bytes.chunks_exact(width);
    if !chunks.remainder().is_empty() { return Err(invalid("catalog.bin 数组长度不完整。")); }
    Ok(chunks.map(|chunk| {
        std::array::from_fn(|i| {
            let start = i * 4;
            u32::from_le_bytes(chunk[start..start+4].try_into().expect("four-byte chunk"))
        })
    }).collect())
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, strings: HashMap::new(), bundles: HashMap::new() }
    }

    fn slice(&self, offset: u32, size: usize) -> io::Result<&'a [u8]> {
        let start = offset as usize;
        let end = start.checked_add(size).ok_or_else(|| invalid("catalog.bin 数据长度溢出。"))?;
        self.data.get(start..end).ok_or_else(|| invalid("catalog.bin 中的偏移或长度超出文件范围。"))
    }

    fn words<const N: usize>(&self, offset: u32) -> io::Result<[u32; N]> {
        let bytes = self.slice(offset, N.checked_mul(4).ok_or_else(|| invalid("数据长度溢出。"))?)?;
        Ok(std::array::from_fn(|i| {
            let start = i * 4;
            u32::from_le_bytes(bytes[start..start+4].try_into().expect("four-byte chunk"))
        }))
    }

    fn block(&self, offset: u32) -> io::Result<&'a [u8]> {
        if offset == NULL { return Ok(&[]); }
        let prefix = offset.checked_sub(4).ok_or_else(|| invalid("catalog.bin 数据块缺少长度。"))?;
        let [size] = self.words::<1>(prefix)?;
        self.slice(offset, size as usize)
    }

    fn plain_string(&self, offset: u32) -> io::Result<String> {
        if offset == NULL { return Ok(String::new()); }
        if offset & SEGMENTED != 0 { return Err(invalid("无法读取嵌套分段字符串。")); }
        let data = self.block(offset & MASK)?;
        if offset & UTF16 != 0 {
            if data.len() % 2 != 0 { return Err(invalid("catalog.bin UTF-16 字符串长度错误。")); }
            let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).map_err(|_| invalid("catalog.bin UTF-16 字符串无效。"))
        } else {
            if !data.is_ascii() { return Err(invalid("catalog.bin ASCII 字符串无效。")); }
            Ok(std::str::from_utf8(data).expect("ASCII is UTF-8").to_owned())
        }
    }

    fn string(&mut self, offset: u32, separator: &'static str) -> io::Result<String> {
        if let Some(value) = self.strings.get(&(offset, separator)) { return Ok(value.clone()); }
        let result = if offset != NULL && offset & SEGMENTED != 0 {
            if separator.is_empty() { return Err(invalid("无法读取 catalog.bin 中的分段字符串。")); }
            let mut cursor = offset;
            let mut seen = HashSet::new();
            let mut parts = Vec::new();
            while cursor != NULL {
                if !seen.insert(cursor & MASK) { return Err(invalid("catalog.bin 中的字符串引用成环。")); }
                let [piece, next] = self.words::<2>(cursor & MASK)?;
                parts.push(self.plain_string(piece)?);
                cursor = next;
            }
            parts.reverse();
            parts.join(separator)
        } else { self.plain_string(offset)? };
        self.strings.insert((offset, separator), result.clone());
        Ok(result)
    }

    fn bundle_name(&mut self, offset: u32) -> io::Result<String> {
        if let Some(name) = self.bundles.get(&offset) { return Ok(name.clone()); }
        let [_, internal, _, _, _, _, _] = self.words::<7>(offset)?;
        let path = self.string(internal, "/")?;
        // Unity catalogs use Windows paths even on Linux.
        let name = path.rsplit(['/', '\\']).next().unwrap_or("");
        let Some(stem) = name.strip_suffix(".bundle") else { return Err(invalid("无法定位资源包。")); };
        if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')) {
            return Err(invalid("资源包文件名无效。"));
        }
        let name = name.to_owned();
        self.bundles.insert(offset, name.clone());
        Ok(name)
    }
}

pub fn parse_skin_sources(data: &[u8]) -> io::Result<Vec<Asset>> {
    let mut reader = Reader::new(data);
    let [magic, version, keys] = reader.words::<3>(0)?;
    if (magic, version) != (0x0de3_8942, 2) {
        return Err(invalid("这个版本的 catalog.bin 暂不支持。需要 Unity Addressables 二进制目录 v2。"));
    }
    let mut locations = BTreeSet::new();
    for [_, group] in array_words::<2>(reader.block(keys)?)? {
        for [offset] in array_words::<1>(reader.block(group)?)? {
            locations.insert(offset);
        }
    }
    let mut assets = Vec::new();
    for offset in locations {
        let [primary, internal, _, deps, _, _, obj_type] = reader.words::<7>(offset)?;
        let address = reader.string(primary, "/")?;
        let Some(&(category, _)) = SOURCE_PREFIXES.iter().find(|(_, prefix)| address.starts_with(prefix)) else { continue };
        if obj_type == NULL { continue; }
        let [_, class_offset] = reader.words::<2>(obj_type)?;
        let name = address.rsplit('/').next().unwrap_or("").to_owned();
        let internal_id = reader.string(internal, "/")?;
        let resource_type = reader.string(class_offset, ".")?;
        let dependencies = array_words::<1>(reader.block(deps)?)?;
        let bundles = dependencies.into_iter().map(|[dep]| reader.bundle_name(dep)).collect::<io::Result<_>>()?;
        assets.push(Asset { category, name, address, internal_id, bundles, resource_type });
    }
    Ok(assets)
}

pub fn catalog_from_sources(sources: impl IntoIterator<Item = Asset>) -> io::Result<Catalog> {
    let mut result: Catalog = CATEGORIES.into_iter().map(|(category, _)| (category, Vec::new())).collect();
    for mut asset in sources {
        if asset.resource_type != "UnityEngine.GameObject" { continue; }
        let Some(entries) = result.get_mut(asset.category) else { continue };
        if asset.category == "coolbomb" {
            let Some(name) = asset.name.strip_suffix("Preview") else { continue };
            asset.name = name.to_owned();
        }
        if asset.category == "combo" {
            asset.name = asset.address.rsplit('/').nth(1).ok_or_else(|| invalid("无效的 Combo 资源地址。"))?.to_owned();
        }
        entries.push(asset);
    }
    if result["note"].is_empty() { return Err(invalid("目录中没有找到可识别的 DJMAX 音符皮肤。")); }
    for entries in result.values_mut() {
        entries.sort_by_cached_key(|asset| asset.name.to_lowercase());
    }
    Ok(result)
}

pub fn read_skin_sources(aa: &Path) -> io::Result<Vec<Asset>> {
    parse_skin_sources(&fs::read(aa.join("catalog.bin"))?)
}

pub fn load_catalog(aa: &Path) -> io::Result<Catalog> {
    catalog_from_sources(read_skin_sources(aa)?)
}
