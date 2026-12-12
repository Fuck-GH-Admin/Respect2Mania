//! Locate the installed stage videos by their container addresses.
use crate::{AssetStore, get_int, local_pack_files, sounds::packs_for};
use std::path::Path;
use unity_asset_core::UnityValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageVideo {
    Background,
    Failure,
}

impl StageVideo {
    fn address(self) -> &'static str {
        match self {
            Self::Background => "assets/bundledatas/preview/video/glorydaykr_preview.webm",
            Self::Failure => "assets/bundledatas/video/outgame/game_over_all.mp4",
        }
    }

    pub fn read(self, aa: &Path, tpk: Option<&Path>) -> Result<Vec<u8>, String> {
        let files = local_pack_files(&packs_for(aa)?)?;
        let mut schema = AssetStore::new();
        if let Some(tpk) = tpk {
            schema.load_tpk(tpk)?;
        }
        for file in files {
            let mut store = AssetStore::new();
            store.registry = schema.registry.clone();
            if store.add_bundle(&file).is_err() {
                continue;
            }
            let cabs = store.bundle_cabs(&file)?;
            let Ok(clip) = store.find_container(&cabs, self.address()) else {
                continue;
            };
            let object = store.read(clip)?;
            if object.class_id() != 329 {
                return Err("Stage video is not a Unity VideoClip".into());
            }
            let resource = object
                .get("m_ExternalResources")
                .ok_or("Missing VideoClip media reference")?;
            let path = resource
                .as_object()
                .and_then(|fields| fields.get("m_Source").and_then(UnityValue::as_str))
                .ok_or("Missing VideoClip resource path")?;
            let offset = u64::try_from(get_int(resource, "m_Offset")?)
                .map_err(|_| "Invalid VideoClip offset")?;
            let size = u64::try_from(get_int(resource, "m_Size")?)
                .map_err(|_| "Invalid VideoClip size")?;
            let bytes = store.read_resource(clip.cab, path, offset, size)?;
            let matches = match self {
                Self::Background => bytes.starts_with(b"\x1a\x45\xdf\xa3"),
                Self::Failure => bytes.get(4..8) == Some(b"ftyp"),
            };
            if !matches {
                return Err("Stage video has an unexpected container".into());
            }
            return Ok(bytes);
        }
        Err(format!(
            "VideoClip not found in local packs: {}",
            self.address()
        ))
    }
}
