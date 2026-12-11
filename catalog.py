"""Read the Unity Addressables v2 catalog used by DJMAX RESPECT V."""

import re
from collections import defaultdict
from dataclasses import dataclass, replace
from functools import cache
from ntpath import isreserved
from pathlib import Path, PureWindowsPath
from struct import calcsize, iter_unpack, unpack_from

NULL = 0xFFFFFFFF
CATEGORIES = {"note": "音符", "gear": "Gear", "judgement": "判定", "coolbomb": "Coolbomb", "combo": "连击"}
CUSTOM_NOTE = "NoteCustom"
DEFAULT_NAME = "DJMAX Mania"
NAME_PREFIXES = {"note": "Note", "gear": "Gear", "judgement": "Judgement", "coolbomb": "Coolbomb",
                 "combo": "Combo"}
DISPLAY_NAMES = {
    "GearVex2": "EXTENSION 2", "NoteTaptop": "TAPSONIC TOP", "NoteTapsonic": "TAPSONIC",
    "CoolbombTaptop": "TAPSONIC TOP", "CoolbombTapsonic": "TAPSONIC",
    "ComboDefault": "RESPECT", "JudgementDefault": "RESPECT", CUSTOM_NOTE: "自定义音符",
}
SOURCE_PREFIXES = {
    "note": "Skins/Notes/",
    "gear": "Gears/Prefabs/",
    "judgement": "Skins/Judgments/",
    "coolbomb": "Skins/Coolbombs/",
    "combo": "Prefabs/Gear/ComboSkins/",
    "mini_note": "Prefabs/MiniNoteV2s/",
    "mini_gear": "MiniGear/",
    "gear_assets": "Gears/",
    "gear_shared": "Prefabs/Gear/",
    "skin_shared": "Assets/ReferenceResources/Skins/",
}


@dataclass(frozen=True)
class Asset:
    category: str
    name: str
    address: str
    internal_id: str
    bundles: tuple[str, ...]
    resource_type: str


def component_name(category, name):
    return DISPLAY_NAMES.get(name) or name.removeprefix(NAME_PREFIXES[category]) or name


def automatic_skin_name(selection):
    return " + ".join(component_name(category, name) for category in ("gear", "note", "judgement", "combo")
                      if (name := selection.get(category))) or DEFAULT_NAME


def skin_filename(name):
    safe_name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", name).strip(". ")
    if not safe_name:
        safe_name = DEFAULT_NAME
    if isreserved(safe_name):
        safe_name = "_" + safe_name
    return safe_name + ".osk"


def read_skin_sources(aa):
    data = (aa / "catalog.bin").read_bytes()

    def read(fmt, offset):
        if not 0 <= offset <= len(data) - calcsize("<" + fmt):
            raise ValueError("catalog.bin 中的偏移超出文件范围。")
        return unpack_from("<" + fmt, data, offset)

    def block(offset):
        if offset == NULL:
            return memoryview(b"")
        size, = read("I", offset - 4)
        if offset + size > len(data):
            raise ValueError("catalog.bin 中的数据长度超出文件范围。")
        return memoryview(data)[offset:offset + size]

    @cache
    def string(offset, separator=""):
        if offset == NULL:
            return ""
        if offset & 0x40000000:
            if not separator:
                raise ValueError("无法读取 catalog.bin 中的分段字符串。")
            seen = set()
            parts = []
            while offset != NULL:
                if offset in seen:
                    raise ValueError("catalog.bin 中的字符串引用成环。")
                seen.add(offset)
                piece, offset = read("II", offset & 0x3FFFFFFF)
                parts.append(string(piece))
            return separator.join(reversed(parts))
        encoding = "utf-16-le" if offset & 0x80000000 else "ascii"
        return bytes(block(offset & 0x3FFFFFFF)).decode(encoding)

    magic, version, keys = read("III", 0)
    if (magic, version) != (0x0DE38942, 2):
        raise ValueError("这个版本的 catalog.bin 暂不支持。需要 Unity Addressables 二进制目录 v2。")
    locations = {
        offset
        for _, group in iter_unpack("<II", block(keys))
        for (offset,) in iter_unpack("<I", block(group))
    }

    @cache
    def bundle_name(offset):
        _, internal, _, _, _, _, _ = read("7I", offset)
        name = PureWindowsPath(string(internal, "/")).name
        if not re.fullmatch(r"[\w.-]+\.bundle", name, re.ASCII):
            raise ValueError(f"无法定位资源包 {name}。")
        return name

    for offset in sorted(locations):
        primary, internal, _, deps, _, _, obj_type = read("7I", offset)
        address = string(primary, "/")
        category = next((key for key, prefix in SOURCE_PREFIXES.items() if address.startswith(prefix)), None)
        if category is None or obj_type == NULL:
            continue
        _, class_offset = read("II", obj_type)
        name = address.rsplit("/", 1)[-1]
        yield Asset(category, name, address, string(internal, "/"),
                    tuple(bundle_name(dep) for (dep,) in iter_unpack("<I", block(deps))),
                    string(class_offset, "."))


def load_catalog(aa):
    result = defaultdict(list)
    for asset in read_skin_sources(aa):
        if asset.category not in CATEGORIES or asset.resource_type != "UnityEngine.GameObject":
            continue
        if asset.category == "coolbomb":
            if not asset.name.endswith("Preview"):
                continue
            asset = replace(asset, name=asset.name.removesuffix("Preview"))
        if asset.category == "combo":
            asset = replace(asset, name=asset.address.rsplit("/", 2)[1])
        result[asset.category].append(asset)
    if not result["note"]:
        raise ValueError("目录中没有找到可识别的 DJMAX 音符皮肤。")
    return {key: sorted(result[key], key=lambda asset: asset.name.casefold()) for key in CATEGORIES}
