"""Generate minimal, non-game Unity SerializedFile v17 and UnityFS v7 fixtures."""
from pathlib import Path
from struct import pack
import sys

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
# One TextAsset object, path ID 42, class ID 49. No embedded TypeTree:
# this probe tests metadata only, not object field decoding.
body = pack("<I", 4) + b"Test" + pack("<I", 4) + b"data"
meta = bytearray(b"2019.4.0f1\0")
meta += pack("<iBi", 19, 0, 1)
meta += pack("<iBh", 49, 0, -1) + bytes(16)
meta += pack("<i", 1)
while (20 + len(meta)) % 4:
    meta.append(0)
meta += pack("<qIIi", 42, 0, len(body), 0)
meta += pack("<ii", 0, 0) + b"\0"  # scripts, externals, user information
offset = (20 + len(meta) + 15) & ~15
header = pack(">IIII", len(meta), offset + len(body), 17, offset) + bytes(4)
asset = header + meta + bytes(offset - 20 - len(meta)) + body
(out / "fixture.assets").write_bytes(asset)

info = bytes(16) + pack(">I", 1)
info += pack(">IIH", len(asset), len(asset), 0)
info += pack(">IQQI", 1, 0, len(asset), 4) + b"CAB-respect2mania-fixture\0"
prefix = b"UnityFS\0" + pack(">I", 7) + b"2019.4.0f1\0" * 2
header_len = (len(prefix) + 20 + 15) & ~15
size = header_len + len(info) + len(asset)
header = prefix + pack(">QIII", size, len(info), len(info), 0x40)
bundle = header + bytes(header_len - len(header)) + info + asset
assert len(bundle) == size
(out / "fixture.bundle").write_bytes(bundle)
print(f"synthetic serialized={len(asset)} bundle={len(bundle)}")


# Embedded TypeTrees and a cross-file PPtr. These are deliberately minimal synthetic
# schemas, not replacements for the real game class definitions.
def node_blob(nodes):
    strings = bytearray()
    offsets = {}
    def string_offset(value):
        if value not in offsets:
            offsets[value] = len(strings)
            strings.extend(value.encode("ascii") + b"\0")
        return offsets[value]
    records = bytearray()
    for i, (level, type_name, name, size, flags) in enumerate(nodes):
        records += pack("<HBBIIiii", 1, level, 0, string_offset(type_name), string_offset(name), size, i, flags)
    return pack("<ii", len(nodes), len(strings)) + records + strings

def serialized(class_id, path_id, nodes, body, externals=()):
    meta = bytearray(b"2019.4.0f1\0")
    meta += pack("<iBi", 19, 1, 1)
    meta += pack("<iBh", class_id, 0, -1) + bytes(16)
    meta += node_blob(nodes)
    meta += pack("<i", 1)
    while (20 + len(meta)) % 4:
        meta.append(0)
    meta += pack("<qIIi", path_id, 0, len(body), 0)
    meta += pack("<ii", 0, len(externals))
    for external in externals:
        meta += b"\0" + bytes(16) + pack("<i", 0) + external.encode("ascii") + b"\0"
    meta += b"\0"
    offset = (20 + len(meta) + 15) & ~15
    header = pack(">IIII", len(meta), offset + len(body), 17, offset) + bytes(4)
    return header + meta + bytes(offset - 20 - len(meta)) + body

def unityfs(entries):
    payload = b"".join(data for _, _, data in entries)
    info = bytes(16) + pack(">I", 1) + pack(">IIH", len(payload), len(payload), 0) + pack(">I", len(entries))
    offset = 0
    for name, flags, data in entries:
        info += pack(">QQI", offset, len(data), flags) + name.encode("ascii") + b"\0"
        offset += len(data)
    prefix = b"UnityFS\0" + pack(">I", 7) + b"2019.4.0f1\0" * 2
    first = (len(prefix) + 20 + 15) & ~15
    size = first + len(info) + len(payload)
    header = prefix + pack(">QIII", size, len(info), len(info), 0x40)
    return header + bytes(first - len(header)) + info + payload

source_nodes = [(0, "GameObject", "Base", -1, 0),
                (1, "PPtr<Texture2D>", "m_Texture", 12, 0),
                (2, "int", "m_FileID", 4, 0),
                (2, "SInt64", "m_PathID", 8, 0)]
texture_nodes = [(0, "Texture2D", "Base", -1, 0),
                 (1, "int", "m_Width", 4, 0),
                 (1, "int", "m_Height", 4, 0),
                 (1, "int", "m_TextureFormat", 4, 0),
                 (1, "TypelessData", "image data", -1, 0),
                 (2, "Array", "Array", -1, 0),
                 (3, "int", "size", 4, 0),
                 (3, "UInt8", "data", 1, 0)]
texture_bytes = bytes([255, 0, 0, 128, 0, 255, 0, 255])
source = serialized(1, 101, source_nodes, pack("<iq", 1, 202), ["archive:/CAB-graph-texture/CAB-graph-texture"])
texture = serialized(28, 202, texture_nodes, pack("<iiii", 1, 2, 4, len(texture_bytes)) + texture_bytes)
(out / "graph-source.bundle").write_bytes(unityfs([("CAB-graph-source", 4, source)]))
(out / "graph-texture.bundle").write_bytes(unityfs([("CAB-graph-texture", 4, texture), ("CAB-graph-texture.resS", 0, b"AXYZB")]))
