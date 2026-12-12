//! Locate the installed stage videos by their container addresses.
use crate::{AssetStore, ObjectId, get_int, local_pack_files, sounds::packs_for};
use std::path::Path;
use unity_asset_core::UnityValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageVideo {
    Background,
    Failure,
}

pub struct FailureAudio {
    pub effect: Option<Vec<u8>>,
    pub music: Option<Vec<u8>>,
}

pub fn read_failure_audio(aa: &Path, tpk: Option<&Path>) -> Result<FailureAudio, String> {
    let [effect, music] = read_assets(
        aa,
        tpk,
        [
            "assets/bundledatas/defaultsound/se_gameover.bytes",
            "assets/bundledatas/defaultsound/bgm_gameover.bytes",
        ],
        AssetStore::sound_payload,
    )?;
    Ok(FailureAudio { effect, music })
}

impl StageVideo {
    fn address(self) -> &'static str {
        match self {
            Self::Background => "assets/bundledatas/preview/video/glorydaykr_preview.webm",
            Self::Failure => "assets/bundledatas/video/outgame/game_over_all.mp4",
        }
    }

    pub fn read(self, aa: &Path, tpk: Option<&Path>) -> Result<Vec<u8>, String> {
        let [video] = read_assets(aa, tpk, [self.address()], |store, clip| {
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
            Ok(bytes)
        })?;
        video.ok_or_else(|| format!("VideoClip not found in local packs: {}", self.address()))
    }
}

fn read_assets<const N: usize>(
    aa: &Path,
    tpk: Option<&Path>,
    addresses: [&str; N],
    read: impl Fn(&mut AssetStore, ObjectId) -> Result<Vec<u8>, String>,
) -> Result<[Option<Vec<u8>>; N], String> {
    let files = local_pack_files(&packs_for(aa)?)?;
    let mut schema = AssetStore::new();
    if let Some(tpk) = tpk {
        schema.load_tpk(tpk)?;
    }
    let mut data = std::array::from_fn(|_| None);
    for file in files {
        let mut store = AssetStore::new();
        store.registry = schema.registry.clone();
        if store.add_bundle(&file).is_err() {
            continue;
        }
        let cabs = store.bundle_cabs(&file)?;
        for (address, bytes) in addresses.iter().zip(&mut data) {
            if bytes.is_none() {
                if let Ok(asset) = store.find_container(&cabs, address) {
                    *bytes = Some(read(&mut store, asset)?);
                }
            }
        }
        if data.iter().all(Option::is_some) {
            break;
        }
    }
    Ok(data)
}
