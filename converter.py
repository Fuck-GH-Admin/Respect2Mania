"""Convert selected DJMAX sprite assets into an osu!mania skin archive."""

from collections import OrderedDict
from dataclasses import dataclass, field
from io import BytesIO
from math import ceil
from pathlib import Path
from tempfile import NamedTemporaryFile
from zipfile import ZIP_STORED, ZipFile
import os

from PIL import Image, ImageOps
from UnityPy import Environment
from UnityPy.classes import PPtr

from bundle import Archive
from catalog import CATEGORIES, load_catalog

MODES = (4, 5, 6, 8)
DECORATION_SLOTS = {"left": "左侧", "right": "右侧", "bottom": "底部"}
FOLLOW_GEAR = "follow"
COLUMN_WIDTHS = {4: 46, 5: 42, 6: 38, 8: 32}
LEGACY_SCALE = 1.6
DEFAULTS = {
    "note": "NoteTradition",
    "gear": "GearBus",
    "judgement": "JudgementPixelArt",
    "coolbomb": "CoolbombTradition",
}
TRACKS = {
    4: (3, 4, 5, 6),
    5: (3, 4, 5, 6, 7),
    6: (3, 4, 5, 6, 7, 8),
    8: (10, 3, 4, 5, 6, 7, 8, 11),
}
NOTE_FIELDS = {
    4: "m_key4NoteSources",
    5: "m_key5NoteSource",
    6: "m_key6NoteSource",
}
JUDGEMENT_MAP = {
    "300g": "MAX", "300": "100", "200": "80", "100": "60", "50": "40", "0": "BREAK",
}
SKIN_FIELDS = {"note": "notes", "gear": "gear", "judgement": "judgements", "coolbomb": "coolbomb"}


def dereference(file, value):
    if not value or not value["m_PathID"]:
        return None
    return PPtr(m_FileID=value["m_FileID"], m_PathID=value["m_PathID"], assetsfile=file)


def walk(root):
    stack = [((), root)]
    while stack:
        path, pointer = stack.pop()
        obj = pointer.deref_parse_as_object()
        path = (*path, obj.m_Name)
        components = [pair.component for pair in obj.m_Component if pair.component]
        yield path, components
        for component in components:
            if component.type.name in ("Transform", "RectTransform"):
                children = component.deref_parse_as_object().m_Children
                stack.extend((path, child.deref_parse_as_object().m_GameObject)
                             for child in reversed(children) if child)


def scripts(components):
    for component in components:
        if component.type.name != "MonoBehaviour":
            continue
        script = component.deref_parse_as_object().m_Script
        if script:
            yield script.deref_parse_as_object().m_ClassName, component


def sprites(components):
    for component in components:
        if component.type.name == "SpriteRenderer":
            renderer = component.deref_parse_as_object()
            if renderer.m_Sprite:
                yield renderer.m_Sprite.deref_parse_as_object()


def resized(image, max_size):
    if max(image.size) > max_size:
        return ImageOps.contain(image, (max_size, max_size), Image.Resampling.LANCZOS)
    return image


def sprite_image(sprite, max_size=512):
    return resized(sprite.image.convert("RGBA"), max_size)


def transparent():
    return Image.new("RGBA", (16, 16))


def preferred_sprite(node, preferred):
    candidates = [(path[-1].casefold(), sprite) for path, components in walk(node)
                  for sprite in sprites(components)]
    if not candidates:
        return None
    for name in preferred:
        for candidate, sprite in candidates:
            if candidate == name.lower():
                return sprite
    return candidates[0][1]


def note_sprite(file, source, *names):
    controller = dereference(file, source)
    if controller is None:
        return None
    owner = controller.deref_parse_as_object().m_GameObject
    return preferred_sprite(owner, names)


@dataclass
class Lane:
    tap: Image.Image
    head: Image.Image
    body: Image.Image
    tail: Image.Image


@dataclass
class Effect:
    frames: list[Image.Image]
    fps: float


@dataclass
class Gear:
    keys: dict
    line: Image.Image | None
    color: tuple[int, int, int]


@dataclass
class Skin:
    images: dict[str, Image.Image] = field(default_factory=dict)
    rows: dict[int, dict[str, str]] = field(default_factory=dict)
    notes: dict[int, list[Lane]] = field(default_factory=dict)
    gear: Gear | None = None
    judgements: dict[str, Image.Image] = field(default_factory=dict)
    coolbomb: Effect | None = None
    decorations: dict[str, Effect] = field(default_factory=dict)
    warnings: list[str] = field(default_factory=list)

    def ini(self, name, author):
        def single_line(value):
            return " ".join(value.splitlines()).strip().replace("//", "/")

        lines = [
            "[General]",
            f"Name: {single_line(name) or 'DJMAX Mania'}",
            f"Author: {single_line(author) or 'DJMAX RESPECT V'}",
            "Version: 2.7",
            "AnimationFramerate: 20",
        ]
        for mode, row in self.rows.items():
            lines += ["", "[Mania]", f"Keys: {mode}", *(f"{key}: {value}" for key, value in row.items())]
        return "\r\n".join(lines) + "\r\n"


class Converter:
    def __init__(self, aa):
        self.catalog = load_catalog(aa)
        self.directory = aa / "StandaloneWindows64"
        self.environment = Environment()
        self.archives = {}
        self.files = {}
        self.results = OrderedDict()

    def close(self):
        for archive in self.archives.values():
            archive.close()
        self.archives.clear()
        self.files.clear()
        self.results.clear()

    def extract(self, category, name, modes):
        key = (category, name, modes)
        if key in self.results:
            self.results.move_to_end(key)
            return self.results[key]
        source_category = "gear" if category == "decoration" else category
        asset = next((item for item in self.catalog[source_category] if item.name == name), None)
        if asset is None:
            raise ValueError(f"找不到{CATEGORIES[source_category]}皮肤 {name}。")
        try:
            root = self.prefab(asset)
            convert = {"note": extract_notes, "gear": extract_gear,
                       "judgement": extract_judgements, "coolbomb": extract_effect}
            if category == "decoration":
                from decorations import extract_decorations
                result = extract_decorations(root, modes)
            else:
                result = convert[category](root, modes)
        except Exception as error:
            raise ValueError(f"{name} 转换失败。{error}") from error
        finally:
            for files in self.files.values():
                for file in files:
                    file._cache.clear()
        self.results[key] = result
        if len(self.results) > 12:
            self.results.popitem(last=False)
        return result

    def prefab(self, asset):
        for name in asset.bundles:
            if name in self.archives:
                continue
            path = self.directory / name
            if not path.is_file():
                raise FileNotFoundError(f"找不到资源包 {name}。")
            archive = Archive(path)
            try:
                self.files[name] = archive.attach(self.environment)
            except Exception:
                archive.close()
                raise
            self.archives[name] = archive
        for name in asset.bundles:
            for file in self.files[name]:
                if asset.internal_id in file.container:
                    return file.container[asset.internal_id]
        raise ValueError("在本地资源包中找不到预制体。")

    def prepare(self, selection, modes, progress=lambda _: None):
        modes = tuple(sorted(set(modes)))
        if not modes or set(modes) - set(MODES):
            raise ValueError("请选择 4K、5K、6K 或 8K。")
        if not any(selection.values()):
            raise ValueError("请至少选择一种皮肤。")

        skin = Skin()
        for category, label in CATEGORIES.items():
            name = selection.get(category)
            if name:
                progress(f"读取{label} · {name}")
                result = self.extract(category, name, modes if category in ("note", "gear") else ())
                setattr(skin, SKIN_FIELDS[category], result)
        for slot, label in DECORATION_SLOTS.items():
            name = selection.get(slot, FOLLOW_GEAR)
            if name == FOLLOW_GEAR:
                name = selection.get("gear")
            if name:
                progress(f"读取{label}饰件 · {name}")
                layers = self.extract("decoration", name, ())
                if slot in layers:
                    skin.decorations[slot] = layers[slot]
                else:
                    skin.warnings.append(f"{name} 在{label}没有可导出的饰件。")
        progress("整理 osu!mania 素材")
        populate(skin, modes)
        return skin


def extract_notes(root, modes):
    file = root.deref().assets_file
    source = next((component.deref_parse_as_dict() for _, components in walk(root)
                   for name, component in scripts(components) if name == "SteamNoteSource"), None)
    if source is None:
        raise ValueError("找不到音符轨道配置。")
    notes = {}
    extracted = {}
    for mode in modes:
        rows = source[NOTE_FIELDS[min(mode, 6)]]
        tracks = {row["TrackIndex"]: row for row in rows}
        if mode == 8:
            tracks.update((row["TrackIndex"], row) for row in source["m_lrSource"])
        lanes = []
        for track in TRACKS[mode]:
            row = tracks[track]
            tap = note_sprite(file, row["TrackSingleNoteSource"], "SingleNoteSprite", "LRNoteSprite")
            long = note_sprite(file, row["TrackLongNoteSource"], "NoteTailSprite", "LRNoteSprite")
            if tap is None:
                raise ValueError(f"{mode}K 的 Track {track} 没有短音符图像。")
            image_key = (tap.object_reader.path_id, long.object_reader.path_id if long else None)
            if image_key not in extracted:
                tap_image = sprite_image(tap, 384)
                head, body, tail = hold_images(long or tap, tap_image)
                extracted[image_key] = Lane(tap_image, head, body, tail)
            lanes.append(extracted[image_key])
        notes[mode] = lanes
    return notes


def hold_images(sprite, tap):
    image = sprite_image(sprite)
    width, height = image.size
    border = sprite.m_Border
    scale = height / max(1, sprite.m_Rect.height)
    # A sliced sprite can leave a fraction of a source pixel for the middle.
    # Preserve one seam row even when both caps round to the full height.
    top = min(height - 1, max(0, round(border.w * scale)))
    bottom = min(height - top - 1, max(0, round(border.y * scale)))
    if top or bottom:
        body = image.crop((0, top, width, height - bottom))
        if (top and bottom and border.x + border.z >= sprite.m_Rect.width * .7
                and .7 <= width / height <= 1.35):
            # Mania draws the body behind both markers. Leave the rounded ends
            # unobstructed and maintain a shared lane-width canvas for all parts.
            margin = round(width * .30)
            ribbon = Image.new("RGBA", body.size)
            ribbon.paste(body.crop((margin, 0, width - margin, body.height)), (margin, 0))
            return image, ribbon, ImageOps.flip(image)
        head = image.crop((0, height - bottom, width, height)) if bottom else tap
        upper = image.crop((0, 0, width, top)) if top else transparent()
        tail = ImageOps.flip(upper)
    else:
        middle = height // 2
        body = image.crop((0, middle, image.width, min(height, middle + max(1, height // 5))))
        if body.getbbox() is None:
            body = image
        head, tail = tap, tap
    return head, body, tail


def extract_gear(root, modes):
    file = root.deref().assets_file
    entries = None
    line = None
    color = (15, 19, 27)
    for path, components in walk(root):
        name = path[-1].lower()
        if name == "judgmentline" and line is None:
            line_sprite = next(sprites(components), None)
            if line_sprite:
                line = sprite_image(line_sprite, 768)
        if name == "bg" and path[-2:] == ("BgPanel", "BG"):
            background = next(sprites(components), None)
            if background:
                sample = sprite_image(background, 64).resize((1, 1), Image.Resampling.BOX).getpixel((0, 0))
                if sample[3]:
                    color = tuple(round(channel * sample[3] / 255) for channel in sample[:3])
        if entries is None:
            for class_name, component in scripts(components):
                if class_name == "SteamGearButtonsController":
                    entries = component.deref_parse_as_dict()["m_trackButtons"]
                    break
    if entries is None:
        raise ValueError("找不到 Gear 按键配置。")
    refs = {(row["m_keyMode"], row["m_trackId"]): row for row in entries}
    keys = {}
    for mode in modes:
        keys[mode] = []
        for track in TRACKS[mode]:
            refs_for_track = refs.get((mode, track))
            if refs_for_track is None:
                keys[mode].append((None, None))
                continue
            idle = dereference(file, refs_for_track.get("m_btnDefault"))
            active = dereference(file, refs_for_track.get("m_btnPressAnim"))
            idle_sprite = preferred_sprite(idle, ("Btn", "BtnDeco")) if idle else None
            active_sprite = None
            if active:
                owner = active.deref_parse_as_object().m_GameObject
                active_sprite = preferred_sprite(owner, ("Btn", "Hit", "BtnHit"))
            keys[mode].append((sprite_image(idle_sprite, 256) if idle_sprite else None,
                               sprite_image(active_sprite, 256) if active_sprite else None))
    return Gear(keys, line, color)


def extract_judgements(root, _):
    available = {}
    for path, components in walk(root):
        if len(path) < 2:
            continue
        result_name = path[1].upper()
        leaf = path[-1].upper()
        if result_name in JUDGEMENT_MAP.values() and leaf == result_name and result_name not in available:
            sprite = next(sprites(components), None)
            if sprite:
                available[result_name] = sprite_image(sprite, 512)
    if not available:
        raise ValueError("找不到判定文字精灵。")
    return {target: available[source] for target, source in JUDGEMENT_MAP.items() if source in available}


def extract_effect(root, _):
    file = root.deref().assets_file
    for path, components in walk(root):
        if "normal" not in (name.lower() for name in path[1:]):
            continue
        for name, component in scripts(components):
            if name != "SpriteAnimator":
                continue
            data = component.deref_parse_as_dict()
            frames = [dereference(file, frame) for frame in data["m_sprites"]]
            if any(frames):
                images = [sprite_image(frame.deref_parse_as_object(), 384) if frame else None
                          for frame in frames]
                width = max(image.width for image in images if image is not None)
                height = max(image.height for image in images if image is not None)
                padded = []
                for image in images:
                    canvas = Image.new("RGBA", (width, height))
                    if image is not None:
                        canvas.paste(image, ((width - image.width) // 2, (height - image.height) // 2))
                    padded.append(canvas)
                return Effect(padded, float(data["m_fps"]))
        sprite = next(sprites(components), None)
        if sprite:
            return Effect([sprite_image(sprite, 384)], 60)
    raise ValueError("找不到 Coolbomb 的普通击键帧。")


def put(skin, name, image):
    skin.images[name + ".png"] = image
    return name


def populate(skin, modes):
    if skin.judgements:
        for result, image in skin.judgements.items():
            put(skin, f"mania-hit{result}", image)
        if len(skin.judgements) < len(JUDGEMENT_MAP):
            skin.warnings.append("缺少部分判定图，osu! 会使用默认资源。")
    if skin.coolbomb:
        effect = skin.coolbomb
        fps = effect.fps if 1 <= effect.fps <= 240 else 60
        # Legacy mania lighting receives timing from the target client.
        indices = [min(len(effect.frames) - 1, int(i * fps / 60))
                   for i in range(min(180, max(1, round(len(effect.frames) * 60 / fps))))]
        for prefix in ("lightingN", "lightingL"):
            if len(indices) == 1:
                put(skin, prefix, effect.frames[indices[0]])
            else:
                for i, frame in enumerate(indices):
                    put(skin, f"{prefix}-{i}", effect.frames[frame])
    for slot, effect in skin.decorations.items():
        if slot != "bottom":
            representative = next((frame for frame in effect.frames if frame.getbbox()), effect.frames[0])
            put(skin, f"mania-stage-{slot}", representative)
            if len(effect.frames) > 1:
                for i, frame in enumerate(effect.frames):
                    put(skin, f"respect2mania/{slot}/{i:03}", frame)
    for mode in modes:
        width = COLUMN_WIDTHS[mode]
        row = {
            "ColumnStart": str(320 - width * mode // 2),
            "ColumnWidth": ",".join([str(width)] * mode),
            "HitPosition": "405",
            "JudgementLine": "1",
            "NoteBodyStyle": "0",
            "NoteFlipWhenUpsideDownT": "1",
            "KeysUnderNotes": "1",
        }
        keys = skin.gear.keys[mode] if skin.gear else ()
        key_padding = 0
        if bottom := skin.decorations.get("bottom"):
            frame = bottom.frames[0]
            # osu! scales both the legacy column widths and StageBottom from 480p.
            scale = width * mode / frame.width
            if not keys or any(idle is None and active is None for idle, active in keys):
                # The client positions fallback keys itself, so keep their lower overlay shallow.
                scale = min(scale, 29 / frame.height)
            size = (max(1, round(frame.width * scale)), max(1, round(frame.height * scale)))
            prefix = f"mania-stage-bottom-{mode}k"
            for i, frame in enumerate(bottom.frames):
                name = prefix if len(bottom.frames) == 1 else f"{prefix}-{i}"
                put(skin, name, frame.resize(size, Image.Resampling.LANCZOS))
            row["StageBottom"] = prefix
            # StageBottom overlays the stage. Keep the printed keys and hit line above it.
            key_padding = ceil(size[1] * LEGACY_SCALE)
            key_height = max((image.height for pair in keys for image in pair if image is not None), default=0)
            hit_position = 480 - ceil((key_padding + key_height) / LEGACY_SCALE) - 8
            row["HitPosition"] = str(max(240, min(405, hit_position)))
        if skin.gear:
            if skin.gear.line is not None and skin.gear.line.getbbox():
                row["StageHint"] = put(skin, "mania-stage-hint", skin.gear.line)
            missing_keys = 0
            for index, (idle, active) in enumerate(keys):
                row[f"Colour{index + 1}"] = ",".join(map(str, (*skin.gear.color, 255)))
                if idle is not None or active is not None:
                    if key_padding:
                        border = (0, 0, 0, key_padding)
                        if idle is not None:
                            idle = ImageOps.expand(idle, border)
                        if active is not None:
                            active = ImageOps.expand(active, border)
                    row[f"KeyImage{index}"] = put(skin, f"gear-{mode}k-key{index}", idle or transparent())
                    if active is not None:
                        row[f"KeyImage{index}D"] = put(skin, f"gear-{mode}k-key{index}d", active)
                else:
                    missing_keys += 1
            if missing_keys:
                skin.warnings.append(f"{mode}K 的 {missing_keys} 列使用默认按键图。")
        if skin.notes:
            for index, lane in enumerate(skin.notes[mode]):
                for suffix, piece in (("", lane.tap), ("H", lane.head), ("L", lane.body), ("T", lane.tail)):
                    basename = f"note-{mode}k-{index}{suffix.lower()}"
                    row[f"NoteImage{index}{suffix}"] = put(skin, basename, piece)
        if skin.coolbomb:
            row.update(LightingN="lightingN", LightingL="lightingL")
        for slot in ("left", "right"):
            if slot in skin.decorations:
                row[f"Stage{slot.title()}"] = f"mania-stage-{slot}"
        skin.rows[mode] = row

    if not skin.images:
        raise ValueError("没有找到可导出的素材。")


def write_archive(skin, stream, name, author="DJMAX RESPECT V"):
    with ZipFile(stream, "w", ZIP_STORED) as output:
        output.writestr("skin.ini", skin.ini(name, author).encode("utf-8-sig"))
        encoded = {}
        for filename, image in skin.images.items():
            if id(image) not in encoded:
                data = BytesIO()
                image.save(data, "PNG")
                encoded[id(image)] = data.getvalue()
            output.writestr(filename, encoded[id(image)])


def write_skin(skin, path, name, author="DJMAX RESPECT V"):
    destination = Path(path).expanduser()
    if destination.suffix.lower() != ".osk":
        destination = destination.with_suffix(".osk")
    temporary = None
    try:
        with NamedTemporaryFile(dir=destination.parent, suffix=".partial", delete=False) as stream:
            temporary = Path(stream.name)
            write_archive(skin, stream, name, author)
            stream.flush()
            os.fsync(stream.fileno())
        if os.name == "nt":
            os.rename(temporary, destination)
        else:
            os.link(temporary, destination)
    except FileExistsError as error:
        raise FileExistsError(f"{destination.name} 已存在，请换一个文件名。") from error
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)
    return destination
