"""Verify that the frozen Windows binary requests the caller's permissions."""

import sys
from xml.etree import ElementTree

import pefile

binary = pefile.PE(sys.argv[1])
if binary.FILE_HEADER.Machine != 0x8664:
    raise SystemExit("Expected a Windows x86-64 executable.")
manifests = [
    binary.get_data(data.data.struct.OffsetToData, data.data.struct.Size)
    for resource in binary.DIRECTORY_ENTRY_RESOURCE.entries
    if resource.id == pefile.RESOURCE_TYPE["RT_MANIFEST"]
    for name in resource.directory.entries
    for data in name.directory.entries
]
if not manifests:
    raise SystemExit("Missing Windows executable manifest.")
for manifest in manifests:
    tree = ElementTree.fromstring(manifest.rstrip(b"\0"))
    levels = tree.findall(".//{*}requestedExecutionLevel")
    if len(levels) != 1 or levels[0].attrib != {"level": "asInvoker", "uiAccess": "false"}:
        raise SystemExit("The executable must use asInvoker with uiAccess=false.")
print("Windows manifest verified (asInvoker, uiAccess=false).")
