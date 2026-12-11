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
