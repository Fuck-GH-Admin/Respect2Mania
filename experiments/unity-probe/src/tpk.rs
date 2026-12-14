use std::{fs::File, io::Read, path::Path};
use unity_asset_binary::{
    compression::{CompressionType, decompress},
    typetree::TpkTypeTreeRegistry,
};

const HEADER_SIZE: usize = 20;
const MAX_PAYLOAD: usize = super::MAX_METADATA as usize;
const INVALID: &str = "Invalid TPK v2 type-tree table";

pub(crate) fn load(path: &Path) -> Result<TpkTypeTreeRegistry, String> {
    let file = File::open(path).map_err(|err| format!("TPK load failed: {err}"))?;
    if file.metadata().map_err(|err| err.to_string())?.len() > super::MAX_ASSET {
        return Err("TPK file budget exceeded".into());
    }
    let mut data = Vec::new();
    file.take(super::MAX_ASSET + 1)
        .read_to_end(&mut data)
        .map_err(|err| format!("TPK load failed: {err}"))?;
    if data.len() as u64 > super::MAX_ASSET {
        return Err("TPK file budget exceeded".into());
    }
    if data.starts_with(b"TPK*\x02") {
        data = v2_type_tree_as_v1(&data)?;
    }
    TpkTypeTreeRegistry::from_bytes(&data).map_err(|err| format!("TPK load failed: {err:?}"))
}

fn unpack_v2(header: &[u8], packed: &[u8]) -> Result<Vec<u8>, String> {
    if header[6] != 0 {
        return Err("TPK v2 data must be a type-tree package".into());
    }
    let packed_size = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(header[16..20].try_into().unwrap()) as usize;
    if packed.len() != packed_size || size > MAX_PAYLOAD {
        return Err("Incorrect TPK v2 payload size".into());
    }
    let mut payload = Vec::new();
    match header[5] {
        0 if size == packed_size => payload.extend_from_slice(packed),
        1 => {
            payload = decompress(packed, CompressionType::Lz4, size)
                .map_err(|err| format!("TPK LZ4 decompression failed: {err}"))?;
        }
        2 => {
            use lzma_rs::decompress::{Options, UnpackedSize};
            let options = Options {
                unpacked_size: UnpackedSize::UseProvided(Some(size as u64)),
                memlimit: Some(MAX_PAYLOAD),
                ..Options::default()
            };
            let mut stream = packed;
            lzma_rs::lzma_decompress_with_options(&mut stream, &mut payload, &options)
                .map_err(|err| format!("TPK LZMA decompression failed: {err}"))?;
        }
        3 => {
            brotli::Decompressor::new(packed, 4096)
                .take(size as u64 + 1)
                .read_to_end(&mut payload)
                .map_err(|err| format!("TPK Brotli decompression failed: {err}"))?;
        }
        _ => return Err("Invalid TPK v2 compression or payload size".into()),
    }
    if payload.len() != size {
        return Err("Incorrect TPK v2 decompressed size".into());
    }
    Ok(payload)
}

fn take<'a>(bytes: &mut &'a [u8], size: usize) -> Result<&'a [u8], String> {
    let (part, remaining) = bytes.split_at_checked(size).ok_or(INVALID)?;
    *bytes = remaining;
    Ok(part)
}

fn count(bytes: &mut &[u8], item_size: usize) -> Result<usize, String> {
    let size = u32::from_le_bytes(take(bytes, 4)?.try_into().unwrap()) as usize;
    if size > bytes.len() / item_size {
        return Err(INVALID.into());
    }
    Ok(size)
}

fn common_string_bounds(payload: &[u8]) -> Result<(usize, usize), String> {
    let mut bytes = payload;
    take(&mut bytes, 8)?;
    let versions = count(&mut bytes, 8)?;
    take(&mut bytes, versions * 8)?;
    for _ in 0..count(&mut bytes, 8)? {
        take(&mut bytes, 4)?;
        for _ in 0..count(&mut bytes, 9)? {
            if take(&mut bytes, 9)?[8] != 0 {
                let flags = take(&mut bytes, 5)?[4];
                take(&mut bytes, ((flags & 0xc0).count_ones() * 2) as usize)?;
            }
        }
    }
    let start = payload.len() - bytes.len();
    for _ in 0..count(&mut bytes, 12)? {
        take(&mut bytes, 8)?;
        let entries = count(&mut bytes, 4)?;
        take(&mut bytes, entries * 4)?;
    }
    Ok((start, payload.len() - bytes.len()))
}

fn node_cost(
    index: usize,
    children: &[&[u8]],
    costs: &mut [Option<(u32, u8)>],
    remaining_depth: u8,
) -> Result<(u32, u8), String> {
    if remaining_depth == 0 {
        return Err(INVALID.into());
    }
    if let Some(cost) = *costs.get(index).ok_or(INVALID)? {
        return if cost.1 <= remaining_depth {
            Ok(cost)
        } else {
            Err(INVALID.into())
        };
    }
    let mut size = 1;
    let mut depth = 1;
    for child in children[index].chunks_exact(2) {
        let child = usize::from(u16::from_le_bytes(child.try_into().unwrap()));
        let (child_size, child_depth) = node_cost(child, children, costs, remaining_depth - 1)?;
        size += child_size;
        depth = depth.max(child_depth + 1);
        if size > u32::from(u16::MAX) {
            return Err(INVALID.into());
        }
    }
    costs[index] = Some((size, depth));
    Ok((size, depth))
}

fn validate_node_and_string_tables(mut bytes: &[u8]) -> Result<(), String> {
    let nodes = count(&mut bytes, 17)?;
    if nodes > usize::from(u16::MAX) + 1 {
        return Err(INVALID.into());
    }
    let mut children = Vec::with_capacity(nodes);
    for _ in 0..nodes {
        take(&mut bytes, 15)?;
        let count = u16::from_le_bytes(take(&mut bytes, 2)?.try_into().unwrap()) as usize;
        children.push(take(&mut bytes, count * 2)?);
    }
    let mut costs = vec![None; nodes];
    for index in 0..nodes {
        // Bound recursion and expansion before the registry materializes this graph.
        node_cost(index, &children, &mut costs, 128)?;
    }
    for _ in 0..count(&mut bytes, 1)? {
        let mut length = 0;
        for shift in (0..=28).step_by(7) {
            let byte = take(&mut bytes, 1)?[0];
            if shift == 28 && byte >= 8 {
                return Err(INVALID.into());
            }
            length |= usize::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                break;
            }
        }
        take(&mut bytes, length)?;
    }
    if !bytes.is_empty() {
        return Err(INVALID.into());
    }
    Ok(())
}

fn v2_type_tree_as_v1(data: &[u8]) -> Result<Vec<u8>, String> {
    let (header, packed) = data
        .split_at_checked(HEADER_SIZE)
        .ok_or("Truncated TPK header")?;
    let payload = unpack_v2(header, packed)?;
    let (start, end) = common_string_bounds(&payload)?;
    validate_node_and_string_tables(&payload[end..])?;
    let mut output = Vec::with_capacity(HEADER_SIZE + payload.len());
    output.extend_from_slice(b"TPK*\x01\0\0\0");
    output.extend_from_slice(&[0; 4]);
    let size = (payload.len() - (end - start) + 8) as u32;
    output.extend_from_slice(&size.to_le_bytes());
    output.extend_from_slice(&size.to_le_bytes());
    output.extend_from_slice(&payload[..start]);
    // The registry builds trees from the node/string tables. It skips the common-string table.
    output.extend_from_slice(&[0; 8]);
    output.extend_from_slice(&payload[end..]);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unity_asset_binary::typetree::TypeTreeRegistry;

    fn fixture(child: Option<u16>) -> Vec<u8> {
        let version = (6000u64 << 48) | (3 << 32) | (28 << 16) | (3 << 8) | 1;
        let mut payload = vec![0; 8];
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&version.to_le_bytes());
        for value in [1u32, 28, 1] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        payload.extend_from_slice(&version.to_le_bytes());
        // A present class with release root 0.
        payload.extend_from_slice(&[1, 0, 0, 0, 0, 0x80, 0, 0]);
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&version.to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&[0, 0, 1, 0]); // Common string offset and index.
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&[0; 15]);
        payload.extend_from_slice(&u16::from(child.is_some()).to_le_bytes());
        if let Some(child) = child {
            payload.extend_from_slice(&child.to_le_bytes());
        }
        payload.extend_from_slice(&2u32.to_le_bytes());
        payload.extend_from_slice(b"\x09Texture2D\x04Base");
        let mut data = b"TPK*\x02\0\0\0".to_vec();
        data.extend_from_slice(&[0; 4]);
        for _ in 0..2 {
            data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        }
        data.extend(payload);
        data
    }

    #[test]
    fn resolves_class_with_v2_common_string_entries() {
        let package = v2_type_tree_as_v1(&fixture(None)).unwrap();
        let registry = TpkTypeTreeRegistry::from_bytes(&package).unwrap();
        assert!(registry.resolve("6000.3.28f1", 28).is_some());
    }

    #[test]
    fn rejects_invalid_v2_node_graph_and_truncated_input() {
        assert!(v2_type_tree_as_v1(&fixture(Some(0))).is_err());
        assert!(v2_type_tree_as_v1(&fixture(Some(1))).is_err());
        let mut data = fixture(None);
        data.pop();
        assert!(v2_type_tree_as_v1(&data).is_err());
    }
}
