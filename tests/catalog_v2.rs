use respect2mania::catalog::{catalog_from_sources, matching_coolbomb, parse_skin_sources, CUSTOM_NOTE};

const NULL: u32 = u32::MAX;
const SEG: u32 = 0x4000_0000;
const UTF16: u32 = 0x8000_0000;

struct Fixture(Vec<u8>);
impl Fixture {
    fn new() -> Self { Self(vec![0; 12]) }
    fn words(&mut self, words: &[u32]) -> u32 {
        let offset = self.0.len() as u32;
        for word in words { self.0.extend(word.to_le_bytes()); }
        offset
    }
    fn block(&mut self, data: &[u8]) -> u32 {
        self.words(&[data.len() as u32]);
        let offset = self.0.len() as u32;
        self.0.extend(data);
        offset
    }
    fn array(&mut self, words: &[u32]) -> u32 {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.block(&bytes)
    }
    fn ascii(&mut self, value: &str) -> u32 {
        assert!(value.is_ascii());
        self.block(value.as_bytes())
    }
    fn utf16(&mut self, value: &str) -> u32 {
        let bytes: Vec<u8> = value.encode_utf16().flat_map(|unit| unit.to_le_bytes()).collect();
        self.block(&bytes) | UTF16
    }
    fn segments(&mut self, parts: &[&str]) -> u32 {
        let mut link = NULL;
        for part in parts {
            let text = self.ascii(part);
            link = self.words(&[text, link]) | SEG;
        }
        link
    }
    fn bundle(&mut self, path: &str) -> u32 {
        let internal = self.ascii(path);
        self.words(&[NULL, internal, 0, NULL, 0, 0, NULL])
    }
    fn location(&mut self, primary: u32, internal: u32, deps: u32, class: u32) -> u32 {
        let obj_type = self.words(&[NULL, class]);
        self.words(&[primary, internal, 0, deps, 0, 0, obj_type])
    }
    fn finish(mut self, locations: &[u32]) -> Vec<u8> {
        let group = self.array(locations);
        let keys = self.array(&[NULL, group, NULL, group]);
        for (index, word) in [0x0de3_8942u32, 2, keys].iter().enumerate() {
            self.0[index*4..index*4+4].copy_from_slice(&word.to_le_bytes());
        }
        self.0
    }
}

#[test]
fn directory_and_selectable_skin_rules() {
    let mut f = Fixture::new();
    let game_object = f.segments(&["UnityEngine", "GameObject"]);
    let other = f.ascii("UnityEngine.Texture2D");
    let bundle = f.bundle(r"some\windows\skins.bundle");
    let deps = f.array(&[bundle]);
    let internal = f.utf16("Assets/音符");
    let mut locations = Vec::new();
    for (address, class) in [
        ("Skins/Notes/NoteZ", game_object), ("Skins/Notes/NoteA", game_object),
        ("Skins/Notes/NotASelectableObject", other), ("Gears/Prefabs/GearBlue", game_object),
        ("Skins/Judgments/JudgementDefault", game_object),
        ("Skins/Coolbombs/CoolbombOnePreview", game_object),
        ("Skins/Coolbombs/NoPreviewSuffixX", game_object),
        ("Prefabs/Gear/ComboSkins/ComboDefault/Prefab", game_object),
        ("Gears/OtherAsset", game_object), ("Unrelated/Ignore", game_object),
    ] {
        let primary = f.ascii(address);
        locations.push(f.location(primary, internal, deps, class));
    }
    let data = f.finish(&locations);
    let sources = parse_skin_sources(&data).unwrap();
    assert_eq!(sources.len(), 9); // repeated group is deduplicated
    assert_eq!(sources[0].internal_id, "Assets/音符");
    assert_eq!(sources[0].bundles, ["skins.bundle"]);
    assert_eq!(sources[8].category, "gear_assets");
    let catalog = catalog_from_sources(sources).unwrap();
    let names: Vec<_> = catalog["note"].iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["NoteA", "NoteZ"]);
    assert_eq!(catalog["gear"][0].name, "GearBlue");
    assert_eq!(catalog["coolbomb"][0].name, "CoolbombOne");
    assert_eq!(catalog["coolbomb"].len(), 1);
    assert_eq!(catalog["combo"][0].name, "ComboDefault");
    assert_eq!(matching_coolbomb(&catalog, "NoteOne"), Some("CoolbombOne"));
    assert_eq!(matching_coolbomb(&catalog, "NoteA"), None);
    assert_eq!(matching_coolbomb(&catalog, "One"), None);
    assert_eq!(matching_coolbomb(&catalog, CUSTOM_NOTE), None);
}

#[test]
fn segmented_address() {
    let mut f = Fixture::new();
    let primary = f.segments(&["Skins", "Notes", "NoteSegment"]);
    let class = f.ascii("UnityEngine.GameObject");
    let location = f.location(primary, NULL, NULL, class);
    let data = f.finish(&[location]);
    let assets = parse_skin_sources(&data).unwrap();
    assert_eq!(assets[0].address, "Skins/Notes/NoteSegment");
    assert!(assets[0].bundles.is_empty());
}

#[test]
fn malformed_offsets_and_header_fail() {
    assert!(parse_skin_sources(&[0; 12]).is_err());
    assert!(parse_skin_sources(&[]).is_err());
    let data = Fixture::new().finish(&[0xffff_fffe]);
    assert!(parse_skin_sources(&data).is_err());
    let mut data = Fixture::new().finish(&[]);
    data[8..12].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_skin_sources(&data).is_err());
    let mut f = Fixture::new();
    let group = f.block(&[1, 2, 3]);
    let keys = f.array(&[NULL, group]);
    for (i, word) in [0x0de3_8942u32, 2, keys].iter().enumerate() {
        f.0[i*4..i*4+4].copy_from_slice(&word.to_le_bytes());
    }
    assert!(parse_skin_sources(&f.0).is_err());
}

#[test]
fn cyclic_segments_fail() {
    let mut f = Fixture::new();
    let piece = f.ascii("Notes");
    let at = f.0.len() as u32;
    let primary = f.words(&[piece, at | SEG]) | SEG;
    let class = f.ascii("UnityEngine.GameObject");
    let location = f.location(primary, NULL, NULL, class);
    assert!(parse_skin_sources(&f.finish(&[location])).is_err());
}

#[test]
fn invalid_bundle_and_string_encoding_fail() {
    let mut f = Fixture::new();
    let primary = f.ascii("Skins/Notes/NoteBad");
    let class = f.ascii("UnityEngine.GameObject");
    let bundle = f.bundle("bad name.bundle");
    let deps = f.array(&[bundle]);
    let location = f.location(primary, NULL, deps, class);
    assert!(parse_skin_sources(&f.finish(&[location])).is_err());
    let mut f = Fixture::new();
    let primary = f.ascii("Skins/Notes/NoteBad");
    let class = f.ascii("UnityEngine.GameObject");
    let internal = f.block(&[0xff]);
    let location = f.location(primary, internal, NULL, class);
    assert!(parse_skin_sources(&f.finish(&[location])).is_err());
}
