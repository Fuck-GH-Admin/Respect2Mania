"""Convert selected DJMAX sprite assets into an osu!mania skin archive."""

from collections import Counter, OrderedDict
from dataclasses import dataclass, field, replace
from fractions import Fraction
from functools import cached_property
from io import BytesIO
from math import ceil, gcd, lcm
from pathlib import Path
from statistics import median
from tempfile import NamedTemporaryFile
from zipfile import ZIP64_LIMIT, ZIP_STORED, ZipFile
import json
import os

import lz4.block
from PIL import Image, ImageChops, ImageEnhance, ImageOps, ImageStat
from UnityPy import Environment
from UnityPy.classes import PPtr

from bundle import Archive
from catalog import CATEGORIES, CUSTOM_NOTE, DEFAULT_NAME, load_catalog, read_skin_sources, skin_filename
from note_design import NOTE_SCALE_RANGE, NoteDesign, custom_note_parts, recolour, scale_note
from project import REPOSITORY_URL

SOURCE_MODES = (4, 5, 6, 8)
MODES = tuple(range(1, 11))
DECORATION_SLOTS = {"left": "左侧", "right": "右侧", "bottom": "底部"}
FOLLOW_GEAR = "follow"
# DJMAX fits 4B, 5B and 6B into the same 480 units on its 1080-high stage.
# Round its 213⅓-pixel legacy projection to a symmetric 216-pixel field.
COLUMN_WIDTHS = {1: (44,), 2: (54, 54), 3: (43, 44, 43), 4: (54,)*4, 5: (43, 43, 44, 43, 43),
                 6: (36,)*6, 7: (31, 31, 31, 30, 31, 31, 31), 8: (27,)*8, 9: (24,)*9,
                 10: (22, 21, 22, 21, 22, 22, 21, 22, 21, 22)}
LEGACY_SCALE = 1.6
LEGACY_STAGE_HEIGHT = 480
STABLE_HEALTH_SCALE = .7
STAGE_BAKE_FPS = 20
LEGACY_STAGE_FPS = 60
STAGE_LOOP_BUDGET = LEGACY_STAGE_FPS * 60
MAX_STAGE_SAMPLES = 180
MIN_LONG_STAGE_BAKE_FPS = 6
STAGE_FRAME_MEMORY = 64 * 1024 * 1024
OSU_COMBO_PREFIX = "combo"
OSU_COMBO_POSITION = 140
MANIA_MARKER_FPS = 60
MANIA_HOLD_BODY_FRAME_MS = 30
OSU_LIGHTING_SPAN = 72  # Native texture pixels at the client's default 30px column width.
DEFAULTS = {
    "note": "NoteTradition",
    "gear": "GearBus",
    "judgement": "JudgementPixelArt",
    "coolbomb": "CoolbombTradition",
    "combo": "ComboDefault",
}
TRACKS = {
    4: (3, 4, 5, 6),
    5: (3, 4, 5, 6, 7),
    6: (3, 4, 5, 6, 7, 8),
    8: (10, 3, 4, 5, 6, 7, 8, 11),
}
SIDE_TRACKS = (2, 9)
# Each pair addresses a DJMAX button by its mode and its order from the left.
# Use 5B's centre for odd layouts, and extend the two 6B halves outwards.
OSU_LANES = {
    **{mode: tuple((mode, index) for index in range(mode)) for mode in (4, 5, 6)},
    1: ((5, 2),),
    2: ((4, 1), (4, 2)),
    3: ((5, 1), (5, 2), (5, 3)),
    7: ((6, 0), (6, 1), (6, 2), (5, 2), (6, 3), (6, 4), (6, 5)),
    8: ((6, 1), (6, 0), (6, 1), (6, 2), (6, 3), (6, 4), (6, 5), (6, 4)),
    9: ((6, 1), (6, 0), (6, 1), (6, 2), (5, 2), (6, 3), (6, 4), (6, 5), (6, 4)),
    10: ((6, 0), (6, 1), (6, 0), (6, 1), (6, 2), (6, 3), (6, 4), (6, 5), (6, 4), (6, 5)),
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
        try:
            script = component.deref_parse_as_object().m_Script
        except ValueError:
            reader = component.deref()
            script = dereference(reader.assets_file,reader.parse_as_dict(check_read=False).get("m_Script"))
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


def renderer_art(renderer):
    from source_preview import IDENTITY, Node, compose, read_texture, rotation_z, transform_of

    texture = read_texture(renderer.m_Sprite, renderer.m_FlipX, renderer.m_FlipY)
    transform = transform_of(renderer)
    matrix = IDENTITY
    while transform:
        tr = transform.deref_parse_as_object()
        node = Node((), None, tr.m_LocalPosition.x, tr.m_LocalPosition.y, tr.m_LocalScale.x,
                    tr.m_LocalScale.y, rotation_z(tr.m_LocalRotation), True, (), ())
        matrix = compose(node.matrix({}), matrix)
        transform = tr.m_Father
    w, h = ((renderer.m_Size.x, renderer.m_Size.y) if renderer.m_DrawMode else
            (texture.image.width / texture.units, texture.image.height / texture.units))
    return texture, w, h, matrix


def gear_art(node, preferred):
    candidates = [(path[-1].casefold(), renderer) for path, components in walk(node)
                  for component in components if component.type.name == "SpriteRenderer"
                  if (renderer := component.deref_parse_as_object()).m_Sprite]
    if not candidates:
        return None, None
    renderer = min(candidates, key=lambda item: preferred.index(item[0]) if item[0] in preferred
                   else len(preferred))[1]
    texture, w, h, (a, b, c, d, x, y) = renderer_art(renderer)
    x0, x1 = -texture.pivot_x*w, (1-texture.pivot_x)*w
    y0, y1 = -texture.pivot_y*h, (1-texture.pivot_y)*h
    size = abs(a)*w + abs(b)*h, abs(c)*w + abs(d)*h
    center_x = x + a*(x0+x1)/2 + b*(y0+y1)/2
    center_y = y + c*(x0+x1)/2 + d*(y0+y1)/2
    return texture.image, (*size, center_y, center_x)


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
    animations: dict[str, tuple[Image.Image, ...]] = field(default_factory=dict)

    def frame(self, part, index):
        frames = self.animations.get(part)
        return frames[index % len(frames)] if frames else getattr(self, part)


def prepare_note_art(notes, modes, design, *, custom):
    lanes = {}
    images = {}

    def render(image, colour):
        key = (id(image), colour)
        if key not in images:
            images[key] = scale_note(recolour(image, colour) if colour else image, design.scale)
        return images[key]

    prepared = {}
    for mode in modes:
        prepared[mode] = result = []
        for index, track in enumerate(design.for_mode(mode)):
            if custom:
                shape = track.shape or design.shape
                colour = track.note_colour or design.default_colour(shape)
                key = (shape, colour)
                if key not in lanes:
                    lanes[key] = Lane(*(scale_note(image, design.scale) for image in custom_note_parts(shape, colour)))
            else:
                source = notes[mode][index]
                colour = track.note_colour
                if colour is None and design.scale == 100:
                    result.append(source)
                    continue
                key = (id(source), colour)
                if key not in lanes:
                    parts = (render(getattr(source, part), colour) for part in ("tap", "head", "body", "tail"))
                    frames = {part: tuple(render(image, colour) for image in sequence)
                              for part, sequence in source.animations.items()}
                    lanes[key] = Lane(*parts, animations=frames)
            result.append(lanes[key])
    return prepared


class PackedStageFrame:
    """Hold a high-resolution frame as PNG until the preview needs its pixels."""

    def __init__(self, image):
        self.size = self.width, self.height = image.size
        self.bounds = image.getbbox()
        output = BytesIO()
        image.save(output, "PNG", compress_level=2)
        self.png = output.getvalue()

    def getbbox(self):
        return self.bounds

    def decode(self):
        with Image.open(BytesIO(self.png)) as image:
            return image.copy()


class PreviewStageFrame(PackedStageFrame):
    def __init__(self, image):
        self.size = self.width, self.height = image.size
        self.bounds = image.getbbox()
        self.pixels = lz4.block.compress(image.tobytes())

    def decode(self):
        return Image.frombytes("RGBA", self.size, lz4.block.decompress(self.pixels))


def stage_pixels(image):
    return image.decode() if isinstance(image, PackedStageFrame) else image


def store_stage_frame(image, count, *, preview=False):
    if image.width * image.height * count * 4 > STAGE_FRAME_MEMORY:
        return PreviewStageFrame(image) if preview else PackedStageFrame(image)
    return image


@dataclass
class Effect:
    frames: list[Image.Image | PackedStageFrame]
    fps: float
    overlap: int = 0  # Side image pixels that extend over the lanes.
    pixel_ratio: int = 1
    source_bounds: tuple[int, int, int, int] | None = None


@dataclass
class StageLight:
    image: Image.Image
    offset: int
    colours: tuple[tuple[int, int, int, int], ...]


@dataclass
class Gear:
    keys: dict
    line: Image.Image | None
    color: tuple[int, int, int]
    stage_lights: dict[int, StageLight] = field(default_factory=dict)
    health: Image.Image | None = None
    key_layout: dict = field(default_factory=dict)
    health_placement: "GearHealthPlacement | None" = None


@dataclass(frozen=True)
class GearHealthPlacement:
    x: float
    y: float
    length: float
    thickness: float
    direction: int
    slots: tuple[str, ...]
    flip_y: bool = False


@dataclass(frozen=True)
class HealthHUD:
    x: float
    rows: tuple[float, ...]
    direction: int

    def layout(self):
        def component(kind, x, y, anchor, origin=None, *, rotation=0, scale=1):
            return {"Type": f"osu.Game.{kind}, osu.Game", "Position": {"x": x, "y": y},
                    "Rotation": rotation, "Scale": {"x": scale, "y": scale}, "Anchor": anchor,
                    "Origin": origin or anchor, "UsesFixedAnchor": True}

        components = [
            component("Skinning.LegacyScoreCounter", 0, 0, "TopRight"),
            component("Skinning.LegacyAccuracyCounter", 0, 48, "TopRight"),
            component("Skinning.LegacySongProgress", -100, 64, "TopRight", "CentreRight"),
            component("Screens.Play.HUD.HitErrorMeters.BarHitErrorMeter", 0, 0,
                      "BottomCentre", "CentreLeft", rotation=-90),
        ]
        # LegacyHealthDisplay offsets the fill by (3, 10) × 1.6 inside the component.
        direction = self.direction
        for y in self.rows:
            components.append(component("Skinning.LegacyHealthDisplay",
                                        round((self.x-16*direction)*LEGACY_SCALE, 4),
                                        round((y+4.8*direction)*LEGACY_SCALE, 4),
                                        "TopCentre", "TopLeft", rotation=-90*direction, scale=LEGACY_SCALE))
        return {"Version": 1, "DrawableInfo": {"global": components}}


@dataclass
class Skin:
    images: dict[str, Image.Image | PackedStageFrame] = field(default_factory=dict)
    rows: dict[int, dict[str, str]] = field(default_factory=dict)
    notes: dict[int, list[Lane]] = field(default_factory=dict)
    gear: Gear | None = None
    judgements: dict[str, Image.Image] = field(default_factory=dict)
    coolbomb: Effect | None = None
    decorations: dict[str, Effect] = field(default_factory=dict)
    stage_foregrounds: dict[int, Effect] = field(default_factory=dict)
    warnings: list[str] = field(default_factory=list)
    combo_digits: dict[str, Image.Image] = field(default_factory=dict)
    combo_overlap: int = 0
    judgement_animations: dict[str, Effect] = field(default_factory=dict)
    preview_layout: tuple | None = None
    preview_key_backdrop: Image.Image | None = None
    health_hud: HealthHUD | None = None
    stable_health: bool = False

    def ini(self, name, author):
        def single_line(value):
            return " ".join(value.splitlines()).strip().replace("//", "/")

        lines = [
            "[General]",
            f"Name: {single_line(name) or DEFAULT_NAME}",
            f"Author: {single_line(author) or 'DJMAX RESPECT V'}",
            "Version: 2.7",
            f"AnimationFramerate: {LEGACY_STAGE_FPS}",
            f"// Exported with Respect2Mania: {REPOSITORY_URL}",
        ]
        if self.combo_digits:
            lines += ["", "[Fonts]", f"ComboPrefix: {OSU_COMBO_PREFIX}", f"ComboOverlap: {self.combo_overlap}"]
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
        self.decoration_results = OrderedDict()
        self.coolbomb_sources = None

    def close(self):
        for archive in self.archives.values():
            archive.close()
        self.archives.clear()
        self.files.clear()
        self.results.clear()
        self.decoration_results.clear()
        self.__dict__.pop("fever_hud",None)
        self.__dict__.pop("timing_hud",None)
        self.__dict__.pop("native_interludes",None)
        self.__dict__.pop("stage_awards",None)
        self.__dict__.pop("stage_media",None)

    def release_read_cache(self):
        for files in self.files.values():
            for file in files:
                file._cache.clear()
        for archive in self.archives.values():
            archive.release_blocks()

    @cached_property
    def fever_hud(self):
        from fever import extract_fever_hud
        return self.shared_hud("Gears/GearFeverEffect",extract_fever_hud)

    @cached_property
    def timing_hud(self):
        from timing import extract_timing_hud
        return self.shared_hud("Prefabs/Gear/RateMeter/RateIndicator",extract_timing_hud)

    @cached_property
    def native_interludes(self):
        from countdown import load_interludes

        return load_interludes(self.directory.parent.parent.parent/"data.unity3d")

    @property
    def pause_countdown(self):
        return self.native_interludes[0]

    @property
    def clear_intro(self):
        return self.native_interludes[1]

    @property
    def stage_opening(self):
        return self.native_interludes[2]

    @cached_property
    def stage_media(self):
        from stage_failure import load_stage_media

        return load_stage_media(self.directory.parent.parent/"Packs")

    @property
    def background_sample(self):
        return self.stage_media[0]

    @property
    def stage_failure(self):
        return self.stage_media[1]

    @cached_property
    def stage_awards(self):
        from stage_awards import extract_stage_award

        addresses = {"maxcombo":"Gears/GearMaxComboEffect","perfect":"Gears/GearPerfectEffect"}
        return {event: award for event,address in addresses.items()
                if (award := self.shared_hud(address,extract_stage_award)) is not None}

    def shared_hud(self, address, extract):
        asset = next((asset for asset in read_skin_sources(self.directory.parent)
                      if asset.address == address),None)
        if asset:
            try:
                return extract(self.prefab(asset))
            finally:
                self.release_read_cache()
        return None

    def extract(self, category, name, modes, *, djmax_8k_lr=False, preview_sides=None):
        key = (category, name, modes, djmax_8k_lr, preview_sides)
        results = self.decoration_results if category == "decoration" else self.results
        if key in results:
            results.move_to_end(key)
            return results[key]
        source_category = {"decoration": "gear", "source_gear": "gear", "source_notes": "note",
                           "source_judgement": "judgement", "source_coolbomb": "coolbomb"}.get(category, category)
        asset = None
        if category in ("coolbomb", "source_coolbomb"):
            if self.coolbomb_sources is None:
                self.coolbomb_sources = {item.name: item for item in read_skin_sources(self.directory.parent)
                                         if item.category == "coolbomb" and not item.name.endswith("Preview")}
            asset = self.coolbomb_sources.get(name)
        if asset is None and category != "source_coolbomb":
            asset = next((item for item in self.catalog[source_category] if item.name == name), None)
        if asset is None:
            raise ValueError(f"找不到{CATEGORIES[source_category]}皮肤 {name}。")
        try:
            root = self.prefab(asset)
            convert = {"note": extract_notes, "gear": extract_gear,
                       "judgement": extract_judgements, "coolbomb": extract_effect}
            if category == "decoration":
                from decorations import extract_decorations
                result = extract_decorations(root, modes, preview_sides=preview_sides)
            elif category == "combo":
                from combo import extract_combo
                result = extract_combo(root, modes)
            elif category.startswith("source_"):
                from source_preview import extract_source_coolbomb, extract_source_gear, extract_source_judgement, extract_source_notes
                extract = {"source_gear": extract_source_gear, "source_notes": extract_source_notes,
                           "source_judgement": extract_source_judgement, "source_coolbomb": extract_source_coolbomb}
                result = extract[category](root, modes)
            elif category in ("note", "gear"):
                result = convert[category](root, modes, djmax_8k_lr=djmax_8k_lr)
            else:
                result = convert[category](root, modes)
        except Exception as error:
            raise ValueError(f"{name} 转换失败。{error}") from error
        finally:
            self.release_read_cache()
        results[key] = result
        if len(results) > (2 if category == "decoration" else 6):
            results.popitem(last=False)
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

    def prepare(self, selection, modes, progress=lambda _: None, *, animate_sides=False, upscroll=False,
                hit_explosions=True, stage_lights=True, djmax_8k_lr=False, native_health=True, note_design=None,
                preview=False, previous_preview=None):
        modes = tuple(sorted(set(modes)))
        if not modes or set(modes) - set(MODES):
            raise ValueError("请选择 1K 到 10K。")
        if not any(selection.values()):
            raise ValueError("请至少选择一种皮肤。")
        note_design = note_design or NoteDesign()
        if not NOTE_SCALE_RANGE[0] <= note_design.scale <= NOTE_SCALE_RANGE[1]:
            raise ValueError("音符尺寸必须在 50% 到 100% 之间。")
        skin = Skin()
        for category, label in CATEGORIES.items():
            name = selection.get(category)
            if name and (category != "coolbomb" or hit_explosions):
                progress(f"读取{label} · {name}")
                if category == "note" and name == CUSTOM_NOTE:
                    continue
                if category in ("note", "gear"):
                    result = self.extract(category, name, modes, djmax_8k_lr=djmax_8k_lr and 8 in modes)
                else:
                    result = self.extract(category, name, ())
                if category == "combo":
                    skin.combo_digits, skin.combo_overlap = result.osu_digits()
                else:
                    setattr(skin, SKIN_FIELDS[category], result)
                if category == "judgement":
                    from judgement import bake_judgements

                    source = self.extract("source_judgement", name, ())
                    skin.judgement_animations = bake_judgements(source)
        custom = selection.get("note") == CUSTOM_NOTE
        if custom or skin.notes:
            skin.notes = prepare_note_art(skin.notes, modes, note_design, custom=custom)
        matching_slots = set()
        for slot, label in DECORATION_SLOTS.items():
            name = selection.get(slot, FOLLOW_GEAR)
            if name == FOLLOW_GEAR:
                name = selection.get("gear")
            if name:
                progress(f"读取{label}饰件 · {name}")
                layers = self.extract("decoration", name, (), preview_sides=animate_sides if preview else None)
                if slot in layers:
                    skin.decorations[slot] = layers[slot]
                    if name == selection.get("gear"):
                        matching_slots.add(slot)
                else:
                    skin.warnings.append(f"{name} 在{label}没有可导出的饰件。")
        progress("整理 osu!mania 素材")
        if (skin.gear and skin.gear.health_placement
                and not matching_slots.issuperset(skin.gear.health_placement.slots)):
            skin.gear = replace(skin.gear, health_placement=None)
        populate(skin, modes, animate_sides=animate_sides, upscroll=upscroll,
                 hit_explosions=hit_explosions, stage_lights=stage_lights, djmax_8k_lr=djmax_8k_lr,
                 native_health=native_health, note_design=note_design, preview=preview,
                 previous_preview=previous_preview)
        return skin


def osu_lanes(mode, djmax_8k_lr=False):
    if mode == 8 and djmax_8k_lr:
        return tuple((8, index) for index in range(8))
    return OSU_LANES[mode]


def osu_source_modes(modes, djmax_8k_lr):
    return sorted({source for mode in modes for source, _ in osu_lanes(mode, djmax_8k_lr)})


def extract_notes(root, modes, *, djmax_8k_lr=False):
    file = root.deref().assets_file
    source = next((component.deref_parse_as_dict() for _, components in walk(root)
                   for name, component in scripts(components) if name == "SteamNoteSource"), None)
    if source is None:
        raise ValueError("找不到音符轨道配置。")
    notes = {}
    extracted = {}
    tap_images = {}
    hold_parts = {}

    def tap_image(reader):
        key = id(reader)
        if key not in tap_images:
            tap_images[key] = sprite_image(reader.parse_as_object(), 384)
        return tap_images[key]

    def split_hold(reader, fallback):
        key = (id(reader), id(fallback))
        if key not in hold_parts:
            hold_parts[key] = hold_images(reader.parse_as_object(), fallback)
        return hold_parts[key]

    for mode in osu_source_modes(modes, djmax_8k_lr):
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
            tap_base = tap.object_reader
            hold_base = (long or tap).object_reader
            tap_frames = note_frame_readers(file, row["TrackSingleNoteSource"], "m_spriteAnimator", tap_base)
            hold_frames = note_frame_readers(file, row["TrackLongNoteSource"], "m_tailSpriteAnimator", hold_base)
            image_key = tuple(tuple(map(id, sequence)) for sequence in ((tap_base, hold_base), tap_frames, hold_frames))
            if image_key not in extracted:
                tap_art = tap_image(tap_base)
                head, body, tail = split_hold(hold_base, tap_art)
                lane = Lane(tap_art, head, body, tail)
                if len(tap_frames) > 1:
                    lane.animations["tap"] = note_sequence(tuple(map(tap_image, tap_frames)), tap_art)
                if len(hold_frames) > 1:
                    parts = zip(*(split_hold(frame, tap_art) for frame in hold_frames))
                    for part, values in zip(("head", "body", "tail"), parts):
                        lane.animations[part] = note_sequence(values, getattr(lane, part), body=part == "body")
                lane.animations = {part: frames for part, frames in lane.animations.items() if frames}
                extracted[image_key] = lane
            lanes.append(extracted[image_key])
        notes[mode] = lanes
    return {mode: [notes[source][index] for source, index in osu_lanes(mode, djmax_8k_lr)] for mode in modes}


def note_frame_readers(file, binding, field, fallback):
    controller = dereference(file, binding)
    if not controller:
        return ()
    animator = dereference(controller.deref().assets_file, controller.deref_parse_as_dict().get(field))
    if not animator:
        return ()
    local = animator.deref().assets_file
    return tuple(ref.deref() if (ref := dereference(local, value)) else fallback
                 for value in animator.deref_parse_as_dict()["m_sprites"])


def note_sequence(images, fallback, *, body=False):
    first = images[0].tobytes()
    frames = tuple(image if image.size == fallback.size else image.resize(fallback.size, Image.Resampling.LANCZOS)
                   for image in images)
    if all(image.size == images[0].size and image.tobytes() == first for image in images[1:]):
        return () if frames[0].tobytes() == fallback.tobytes() else frames[:1]
    # Use a two-beat cycle at 120 BPM as the reference and keep every original frame.
    body_count = max(len(frames), round(1000 / MANIA_HOLD_BODY_FRAME_MS))
    count = body_count if body else round(body_count * MANIA_HOLD_BODY_FRAME_MS * MANIA_MARKER_FPS / 1000)
    return tuple(frames[index * len(frames) // count] for index in range(count))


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
        # The legacy renderer joins the body at the midpoint of each marker.
        # Place the original slice seam there when the cap tapers past it.
        if bottom:
            head = align_hold_cap(head, body, body.height - 1)
        if top:
            tail = align_hold_cap(tail, body, 0)
    else:
        middle = height // 2
        body = image.crop((0, middle, image.width, min(height, middle + max(1, height // 5))))
        if body.getbbox() is None:
            body = image
        head, tail = tap, tap
    return head, body, tail


def align_hold_cap(cap, body, seam_row):
    def opaque_span(image, row):
        return image.getchannel("A").crop((0, row, image.width, row + 1)).point(
            lambda alpha: 255 if alpha >= 128 else 0).getbbox()

    seam = opaque_span(body, seam_row)
    middle = opaque_span(cap, cap.height // 2)
    if seam and (middle is None or seam[0] < middle[0] - 1 or seam[2] > middle[2] + 1):
        return ImageOps.expand(cap, (0, cap.height, 0, 0))
    return cap


@dataclass(frozen=True)
class KeyBeam:
    image: Image.Image
    offset: int
    colour: tuple[int, int, int, int]


def read_key_beam(ref, images):
    from source_preview import HIT_Y, STAGE_HEIGHT, read_texture

    components = ref.deref_parse_as_object().m_GameObject.deref_parse_as_object().m_Component
    renderer = next((ptr.deref_parse_as_object() for pair in components if (ptr := pair.component)
                     and ptr.type.name == "SpriteRenderer"), None)
    if renderer is None or not renderer.m_Sprite:
        return None
    transform = next(pair.component.deref_parse_as_object() for pair in components if pair.component
                     and pair.component.type.name == "Transform")
    sprite_ref = renderer.m_Sprite
    sprite = sprite_ref.deref_parse_as_object()
    height = renderer.m_Size.y if renderer.m_DrawMode else sprite.m_Rect.height / sprite.m_PixelsToUnits
    height *= abs(transform.m_LocalScale.y)
    scale = LEGACY_STAGE_HEIGHT / STAGE_HEIGHT
    key = (id(sprite_ref.assetsfile), sprite_ref.m_FileID, sprite_ref.m_PathID,
           renderer.m_FlipX, renderer.m_FlipY, round(height * scale * LEGACY_SCALE))
    if key not in images:
        texture = read_texture(sprite_ref, renderer.m_FlipX, renderer.m_FlipY)
        images[key] = texture.image.resize((texture.image.width, max(1, key[-1])), Image.Resampling.LANCZOS)
    pivot_y = 1 - sprite.m_Pivot.y if renderer.m_FlipY else sprite.m_Pivot.y
    bottom = transform.m_LocalPosition.y - height * pivot_y
    colour = tuple(round(255 * max(0, min(1, getattr(renderer.m_Color, channel)))) for channel in "rgba")
    return KeyBeam(images[key], round((HIT_Y - bottom) * scale), colour)


def project_stage_light(beams):
    present = [beam for beam in beams if beam is not None]
    if not present:
        return None

    profiles = {}
    for beam in present:
        image = beam.image
        if id(image) not in profiles:
            alpha = image.getchannel("A")
            premultiplied = ImageChops.multiply(image.convert("RGB"), Image.merge("RGB", (alpha,)*3))
            profiles[id(image)] = ImageStat.Stat(premultiplied).mean
    # osu! shares one texture for all columns. A neutral original can also
    # carry the hue of a second original by using each column's tint.
    carrier = max(present, key=lambda beam: min(profiles[id(beam.image)]))
    reference = profiles[id(carrier.image)]
    colours = []
    for beam in beams:
        if beam is None:
            colours.append((0, 0, 0, 1))
            continue
        rgb = tuple(min(255, round(channel * measured / base)) if base else channel
                    for channel, measured, base in zip(beam.colour, profiles[id(beam.image)], reference))
        # Both clients treat exactly zero alpha as opaque for a legacy tint.
        colours.append((*rgb, max(1, beam.colour[3])))
    return StageLight(carrier.image, round(median(beam.offset for beam in present)), tuple(colours))


def read_health_art(renderer):
    from source_preview import HIT_Y

    texture, _, h, (a, b, c, d, x, y) = renderer_art(renderer)
    image = texture.image
    tint = tuple(round(255*min(1, max(0, getattr(renderer.m_Color, channel)))) for channel in "rgba")
    if tint != (255, 255, 255, 255):
        image = ImageChops.multiply(image, Image.new("RGBA", image.size, tint))
    # DJMAX's tiled progress renderer grows to the original sprite's pixel width.
    if abs(a) > 1e-4 or abs(d) > 1e-4 or not b or not c or not image.getbbox():
        return image, None
    direction = 1 if c > 0 else -1
    y -= c*texture.pivot_x*image.width
    top = (1-texture.pivot_y)*h
    across = -b*h
    length = abs(c)*image.width
    x += b*top
    flip_y = across*direction < 0
    if flip_y:
        x += across
    center = x+direction*abs(across)/2
    if abs(center) >= 200:
        slots = ("left" if center < 0 else "right",)
    elif max(y, y+direction*length) <= HIT_Y:
        slots = ("bottom",)
    else:
        slots = ("left", "right")
    return image, GearHealthPlacement(x, y, length, abs(across), direction, slots, flip_y)


def extract_gear(root, modes, *, djmax_8k_lr=False):
    from source_preview import read_health_bar

    file = root.deref().assets_file
    entries = None
    line = None
    color = (15, 19, 27)
    health = None
    health_placement = None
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
        if entries is None or len(path) == 1:
            for class_name, component in scripts(components):
                if class_name == "SteamGearButtonsController":
                    entries = component.deref_parse_as_dict()["m_trackButtons"]
                elif class_name == "SteamGearControllerV2":
                    data = component.deref_parse_as_dict()
                    pointer = dereference(component.deref().assets_file, data.get("m_hp"))
                    if pointer and (bar := read_health_bar(pointer)):
                        health, health_placement = read_health_art(bar.deref_parse_as_object())
    if entries is None:
        raise ValueError("找不到 Gear 按键配置。")
    refs = {(row["m_keyMode"], row["m_trackId"]): row for row in entries}
    keys = {}
    key_layout = {}
    beams_by_mode = {}
    beam_images = {}
    for mode in osu_source_modes(modes, djmax_8k_lr):
        keys[mode] = []
        key_layout[mode] = []
        beams = beams_by_mode[mode] = []
        for track in TRACKS[mode]:
            refs_for_track = refs.get((mode, track))
            if refs_for_track is None:
                keys[mode].append((None, None))
                key_layout[mode].append((None, None))
                beams.append(None)
                continue
            beam_ref = dereference(file, refs_for_track.get("m_keyPressBarAnim"))
            beam = read_key_beam(beam_ref, beam_images) if beam_ref else None
            beams.append(beam)
            idle = dereference(file, refs_for_track.get("m_btnDefault"))
            active = dereference(file, refs_for_track.get("m_btnPressAnim"))
            pressed = active.deref_parse_as_object().m_GameObject if active else None
            idle_image, idle_pose = gear_art(idle, ("btn", "btndeco")) if idle else (None, None)
            down_image, down_pose = gear_art(pressed, ("btn", "hit", "btnhit")) if pressed else (None, None)
            # A recorded capless key must still have an explicit texture to
            # keep the client's default cap out of the playfield.
            if idle_image is None and down_image is None:
                blank = transparent()
                keys[mode].append((blank, blank))
            else:
                keys[mode].append((idle_image, down_image))
            key_layout[mode].append((idle_pose, down_pose))
    osu_keys = {}
    osu_key_layout = {}
    stage_lights = {}
    for mode in modes:
        sources = osu_lanes(mode, djmax_8k_lr)
        osu_keys[mode] = [keys[source][index] for source, index in sources]
        osu_key_layout[mode] = [key_layout[source][index] for source, index in sources]
        lane_beams = [beams_by_mode[source][index] for source, index in sources]
        if stage_light := project_stage_light(lane_beams):
            stage_lights[mode] = stage_light
    return Gear(osu_keys, line, color, stage_lights, health, osu_key_layout, health_placement)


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


def decode_effect(animation):
    data = animation.deref_parse_as_dict()
    file = animation.deref().assets_file
    frames = [dereference(file, frame) for frame in data["m_sprites"]]
    if not any(frames):
        return None
    images = [sprite_image(frame.deref_parse_as_object(), 384) if frame else None for frame in frames]
    width = max(image.width for image in images if image is not None)
    height = max(image.height for image in images if image is not None)
    padded = []
    for image in images:
        canvas = Image.new("RGBA", (width, height))
        if image is not None:
            canvas.paste(image, ((width - image.width) // 2, (height - image.height) // 2))
        padded.append(canvas)
    return Effect(padded, float(data["m_fps"]))


def extract_effect(root, _):
    _, components = next(walk(root))
    for name, component in scripts(components):
        if name == "SteamCoolbombController":
            controller = component.deref_parse_as_dict()
            file = component.deref().assets_file
            for track in TRACKS[4]:
                row = next((row for row in controller["m_key4Coolbombs"] if row["TrackIndex"] == track), None)
                if row and (animation := dereference(file, row["NormalSpriteAnim"])):
                    if effect := decode_effect(animation):
                        return effect
            raise ValueError("找不到打歌用的普通击键动画。")

    for path, components in walk(root):
        if "normal" not in (name.lower() for name in path[1:]):
            continue
        for name, component in scripts(components):
            if name == "SpriteAnimator" and (effect := decode_effect(component)):
                return effect
        sprite = next(sprites(components), None)
        if sprite:
            return Effect([sprite_image(sprite, 384)], 60)
    raise ValueError("找不到 Coolbomb 的普通击键帧。")


def put(skin, name, image):
    skin.images[name + ".png"] = image
    return name


def skin_resolution(image, ratio):
    return stage_pixels(image).resize(tuple(max(1, round(value / ratio)) for value in image.size),
                                      Image.Resampling.LANCZOS)


def put_stage_frames(skin, prefix, effect, *, preview=False):
    frames = effect.frames
    if preview and effect.pixel_ratio == 2 and len(frames) == 1:
        put(skin, prefix + "@2x", stage_pixels(frames[0]))
        return effect
    count = stage_frame_count(effect) if len(frames) > 1 else 1
    indices = tuple(index * len(frames) // count for index in range(count))
    sd_frames = [store_stage_frame(skin_resolution(frame, 2), len(frames)) for frame in frames] if effect.pixel_ratio == 2 else frames
    use_hd = effect.pixel_ratio == 2
    if use_hd and isinstance(frames[0], PackedStageFrame):
        hd_size = sum(len(frames[i].png) for i in indices)
        # Avoid requiring ZIP64 just to add a second copy of a long animation.
        if hd_size > ZIP64_LIMIT // 2:
            sd_frames = [frame if isinstance(frame, PackedStageFrame) else PackedStageFrame(frame)
                         for frame in sd_frames]
            if hd_size + sum(len(sd_frames[i].png) for i in indices) >= ZIP64_LIMIT:
                use_hd = False
                skin.warnings.append("舞台动画过大，使用普通分辨率保留全部帧。")
    for index in range(count):
        sample = indices[index]
        name = f"{prefix}-{index}" if count > 1 else prefix
        image = stage_pixels(frames[sample]) if count == 1 else frames[sample]
        if use_hd:
            put(skin, name + "@2x", image)
        put(skin, name, stage_pixels(sd_frames[sample]) if count == 1 else sd_frames[sample])
    return effect if use_hd or effect.pixel_ratio == 1 else replace(effect, frames=sd_frames, pixel_ratio=1)


def compact_hit_line(source):
    # Lazer uses 0.9 logical pixels of height per texel after the HD scale.
    # Keep the authored colour/shape close to the actual judgement centre.
    crop = source.crop(source.getbbox())
    return crop.resize((min(432, crop.width), 5), Image.Resampling.LANCZOS)


def fit_key_cap(image, height):
    if image.height <= height:
        return image
    art = image.resize((max(1, round(image.width*height/image.height)), height), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (image.width, height))
    canvas.paste(art, ((image.width-art.width)//2, 0))
    return canvas


def scale_key_cap(image, ratio):
    if image is None or ratio == 1:
        return image
    size = tuple(max(1, round(size * ratio)) for size in image.size)
    return image.resize(size, Image.Resampling.LANCZOS)


def project_key_cap(image, pose, lane_width, band, source_scale, key_axis=None, backdrop=None):
    width = round(lane_width * LEGACY_SCALE)
    top, bottom = band
    height = round((bottom-top)*LEGACY_SCALE)
    area = Image.new("RGBA", (width, round((LEGACY_STAGE_HEIGHT-top)*LEGACY_SCALE)))
    if backdrop is not None:
        area.paste(backdrop.resize((width, height), Image.Resampling.BILINEAR))
    if image is not None and pose is not None and image.getbbox():
        native_width, native_height, center_y, center_x = pose
        # Fit the actual picture to the lane only when the authored size would overlap another key.
        scale = min(source_scale, (lane_width-1) / max(1, native_width))
        size = tuple(max(1, round(value*scale*LEGACY_SCALE)) for value in (native_width, native_height))
        y = (540-center_y) * source_scale - top
        x = (width-size[0])//2
        if key_axis is not None:
            art_offset = (center_x-key_axis) * sum(COLUMN_WIDTHS[4]) / 480
            x = max(0, min(width-size[0], x+round(art_offset*LEGACY_SCALE)))
        area.alpha_composite(image.resize(size, Image.Resampling.LANCZOS),
                             (x, round(y*LEGACY_SCALE-size[1]/2)))
    return area


def cut_foreground_bands(foreground, key_area, line_area, upscroll, *, preview=False):
    if foreground is None or (key_area is None and line_area is None):
        return foreground, None
    density = foreground.pixel_ratio
    sample = stage_pixels(foreground.frames[0])
    origin_y = 0 if upscroll else LEGACY_STAGE_HEIGHT*density - sample.height

    def band_box(area):
        if area is None:
            return None
        width, top, bottom = area
        if upscroll:
            top, bottom = LEGACY_STAGE_HEIGHT-bottom, LEGACY_STAGE_HEIGHT-top
        x = (sample.width-width*density)//2
        top, bottom = top*density-origin_y, bottom*density-origin_y
        if bottom > 0 and top < sample.height:
            return x, top, x+width*density, bottom

    key_box = band_box(key_area)
    line_box = band_box(line_area)
    if key_box is None and line_box is None:
        return foreground, None
    backdrop = sample.crop(key_box) if key_box else None
    sequence = []
    for frame in foreground.frames:
        image = stage_pixels(frame).copy()
        for box in (key_box, line_box):
            if box is not None:
                image.paste((0, 0, 0, 0), box)
        sequence.append(store_stage_frame(image, len(foreground.frames), preview=preview))
    return replace(foreground, frames=sequence), ImageOps.flip(backdrop) if upscroll and backdrop else backdrop


def compact_health_strip(source):
    width = source.width
    mask = source.getchannel("A").point(lambda alpha: int(alpha >= 32)).tobytes()
    coverage = [sum(mask[start:start+width]) for start in range(0, len(mask), width)]
    if not (maximum := max(coverage, default=0)):
        return source
    peak = coverage.index(maximum)
    rows = [y for y, count in enumerate(coverage) if count * 4 >= maximum]
    top, bottom = peak, peak+1
    present = set(rows)
    while top-1 in present:
        top -= 1
    while bottom in present:
        bottom += 1
    strip = source.crop((0, top, source.width, bottom))
    return strip.crop(strip.getbbox())


def put_gear_health(skin, source, *, padding=0, preview=False):
    # Some authored fills contain two rails with hundreds of transparent rows between them.
    source = compact_health_strip(source)
    width = min(156, max(88, round(source.width*LEGACY_STAGE_HEIGHT/1080)))
    height = min(13, max(4, round(source.height*width/source.width)))
    fill = source.resize((2*width, 2*height), Image.Resampling.LANCZOS)
    bg = Image.new("RGBA", (2*(width+10), 2*(padding+height+20)))
    dim = ImageEnhance.Brightness(fill).enhance(.24)
    bg.paste(dim, (10, 2*(padding+16)))
    fill = ImageOps.expand(fill, (0, 2*padding, 0, 0)) if padding else fill
    put_stage_frames(skin, "scorebar-bg", Effect([bg], 60, pixel_ratio=2), preview=preview)
    put_stage_frames(skin, "scorebar-colour", Effect([fill], 60, pixel_ratio=2), preview=preview)


def put_gear_health_at_source(skin, source_scale, source_bottom, upscroll, *, preview=False):
    source = skin.gear.health_placement
    if source is None or any(not (slot in skin.decorations and skin.decorations[slot].source_bounds)
                             for slot in source.slots):
        return False
    bottom_slot = source.slots == ("bottom",)
    scale_x = source_scale if bottom_slot else sum(COLUMN_WIDTHS[4]) / 480
    x, y = source.x*scale_x, (540-source.y)*source_scale
    length = max(1, round(source.length*source_scale))
    thickness = max(1, round(source.thickness*scale_x))
    rows = (y,)
    if upscroll and (footer := skin.decorations.get("bottom")) and footer.source_bounds:
        _, y0, _, y1 = footer.source_bounds
        height = max(1, round((y1-y0)*source_scale))
        padding = round((y0-source_bottom)*source_scale)
        if bottom_slot:
            rows = (y+height+2*padding-LEGACY_STAGE_HEIGHT,)
        else:
            y += height+padding
            # Upscroll shifts and wraps the baked side textures at the stage edges.
            # Draw each visible copy with the same live fill level.
            rows = tuple(origin for origin in (y-LEGACY_STAGE_HEIGHT, y)
                         if min(origin, origin-source.direction*length) < LEGACY_STAGE_HEIGHT
                         and max(origin, origin-source.direction*length) > 0)
    if not rows:
        return False
    art = ImageOps.flip(skin.gear.health) if source.flip_y else skin.gear.health
    fill = art.resize((2*length, 2*thickness), Image.Resampling.LANCZOS)
    skin.health_hud = HealthHUD(x, rows, source.direction)
    bg = Image.new("RGBA", (2*(length+5), 2*(thickness+16)))
    put_stage_frames(skin, "scorebar-bg", Effect([bg], 60, pixel_ratio=2), preview=preview)
    put_stage_frames(skin, "scorebar-colour", Effect([fill], 60, pixel_ratio=2), preview=preview)
    return True


def stage_loop_frames(periods):
    periods = set(periods)
    if not periods:
        return 1
    shared = Fraction(lcm(*(period.numerator for period in periods)),
                      gcd(*(period.denominator for period in periods)))
    longest = max(periods)
    # Use at least one complete repetition of the slowest source animation.
    limit = max(longest, STAGE_LOOP_BUDGET)
    if shared <= limit:
        return shared

    def playback_error(duration):
        # Keep the longest cycle aligned and find the smallest speed change
        # needed to fit whole repetitions of the other cycles.
        return max(abs(period * max(1, round(duration / period)) / duration - 1) for period in periods)

    return min((longest * repeats for repeats in range(1, limit // longest + 1)),
               key=playback_error)


def stage_sample_count(period):
    seconds = period / LEGACY_STAGE_FPS
    sample_limit = max(MAX_STAGE_SAMPLES, ceil(seconds * MIN_LONG_STAGE_BAKE_FPS))
    return min(sample_limit, ceil(seconds * STAGE_BAKE_FPS))


def stage_frame_period(effect):
    return max(1, Fraction(len(effect.frames) * LEGACY_STAGE_FPS / effect.fps).limit_denominator(1000))


def stage_frame_count(effect):
    return round(stage_frame_period(effect))


def stage_foreground(width, footer, sides, *, upscroll=False, move_footer_band=False, preview=False):
    if not sides:
        return footer
    # Legacy side sprites use intrinsic width and stretch vertically. The
    # foreground slot applies a fixed 1.6 scale to both axes instead.
    density = max(effect.pixel_ratio for effect in ([footer] if footer else []) + list(sides.values()))
    width *= density
    height = LEGACY_STAGE_HEIGHT * density
    side_widths = {side: max(1, round(effect.frames[0].width * density / (LEGACY_SCALE * effect.pixel_ratio)))
                   for side, effect in sides.items()}
    overlaps = {side: round(effect.overlap * density / (LEGACY_SCALE * effect.pixel_ratio))
                for side, effect in sides.items()}
    margins = {side: side_widths[side] - overlaps[side] for side in sides}
    margin = max(margins.values())
    if footer:
        footer_width = footer.frames[0].width * density // footer.pixel_ratio
        margin = max(margin, ceil((footer_width-width)/2))
    band = (footer.frames[0].height * density // footer.pixel_ratio
            if upscroll and move_footer_band and footer else 0)
    sequences = dict(sides)
    if footer:
        sequences = {"bottom": footer, **sequences}
    periods = {slot: stage_frame_period(effect) for slot, effect in sequences.items()}
    period = stage_loop_frames(periods[slot] for slot, effect in sequences.items() if len(effect.frames) > 1)
    count = stage_sample_count(period)
    repeats = {slot: max(1, round(period / value)) for slot, value in periods.items()}
    frames = []
    previous = {}
    for index in range(count):
        canvas = Image.new("RGBA", (width + 2 * margin, height))
        for slot, effect in sequences.items():
            sequence = effect.frames
            source = sequence[(index * repeats[slot] * len(sequence) // count) % len(sequence)]
            if slot not in previous or previous[slot][0] is not source:
                frame = stage_pixels(source)
                if slot == "bottom":
                    size = tuple(value*density//effect.pixel_ratio for value in frame.size)
                else:
                    size = side_widths[slot], height
                if frame.size != size:
                    frame = frame.resize(size, Image.Resampling.LANCZOS)
                if slot != "bottom" and band and effect.source_bounds:
                    frame = ImageChops.offset(frame, 0, band)
                previous[slot] = source, frame
            else:
                frame = previous[slot][1]
            if slot == "bottom":
                y = 0 if upscroll else height - frame.height
                position = (margin + (width - frame.width) // 2, y)
            else:
                position = (margin - margins[slot] if slot == "left" else margin + width - overlaps[slot], 0)
            if overlaps.get(slot):
                canvas.alpha_composite(frame, position)
            else:
                canvas.paste(frame, position)
        frames.append(store_stage_frame(canvas, count, preview=preview))
    return Effect(frames, float(count * LEGACY_STAGE_FPS / period), pixel_ratio=density)


def populate(skin, modes, *, animate_sides=False, upscroll=False, hit_explosions=True, stage_lights=True,
             djmax_8k_lr=False, native_health=True, note_design=None, preview=False, previous_preview=None):
    hint = None
    if skin.gear and skin.gear.line is not None and skin.gear.line.getbbox():
        hint = "mania-stage-hint"
        put_stage_frames(skin, hint, Effect([compact_hit_line(skin.gear.line)], 60, pixel_ratio=2), preview=preview)
    for char, image in skin.combo_digits.items():
        put(skin, f"{OSU_COMBO_PREFIX}-{char}", image)
    if skin.judgements:
        for result, image in skin.judgements.items():
            put(skin, f"mania-hit{result}", image)
        if len(skin.judgements) < len(JUDGEMENT_MAP):
            skin.warnings.append("缺少部分判定图，osu! 会使用默认资源。")
    for result, animation in skin.judgement_animations.items():
        for index, frame in enumerate(animation.frames):
            put(skin, f"mania-hit{result}-{index}", frame)
    if not hit_explosions:
        skin.coolbomb = None
        # A missing texture can be supplied by the client's default skin.
        for name in ("lightingN", "lightingL"):
            put(skin, name, transparent())
    elif skin.coolbomb:
        effect = skin.coolbomb
        fps = effect.fps if 1 <= effect.fps <= 240 else 60
        # Legacy mania lighting receives timing from the target client.
        indices = [min(len(effect.frames) - 1, int(i * fps / 60))
                   for i in range(min(180, max(1, round(len(effect.frames) * 60 / fps))))]
        frames_hd = {i: ImageOps.contain(effect.frames[i], (2*OSU_LIGHTING_SPAN,)*2, Image.Resampling.LANCZOS)
                     for i in set(indices)}
        frames_sd = {i: skin_resolution(image, 2) for i, image in frames_hd.items()} if not preview else {}
        for prefix in ("lightingN", "lightingL"):
            for index, frame in enumerate(indices):
                name = prefix if len(indices) == 1 else f"{prefix}-{index}"
                if not preview:
                    put(skin, name, frames_sd[frame])
                put(skin, name + "@2x", frames_hd[frame])
    foreground_sides = {}
    static_sides = {}
    source_bottom = min((-540, *(effect.source_bounds[1] for effect in skin.decorations.values()
                                  if effect.source_bounds)))
    source_scale = LEGACY_STAGE_HEIGHT / (540 - source_bottom)
    bottom = skin.decorations.get("bottom")
    health = skin.gear.health if skin.gear else None
    skin.stable_health = health is not None and not native_health
    if health is not None and native_health:
        if not put_gear_health_at_source(skin, source_scale, source_bottom, upscroll, preview=preview):
            put_gear_health(skin, health, preview=preview)
    move_footer_band = bool(upscroll and bottom and bottom.source_bounds)
    for slot, effect in skin.decorations.items():
        if slot != "bottom":
            if effect.source_bounds and (padding := effect.source_bounds[1]-source_bottom):
                frames = [store_stage_frame(stage_pixels(frame).crop((0, 0, frame.width, frame.height+padding)),
                                            len(effect.frames), preview=preview)
                          for frame in effect.frames]
                effect = replace(effect, frames=frames)
            representative = next((frame for frame in effect.frames if frame.getbbox()), effect.frames[0])
            if effect.overlap or (animate_sides and len(effect.frames) > 1) or (move_footer_band and effect.source_bounds):
                foreground_sides[slot] = effect if animate_sides else replace(effect, frames=[representative])
                put(skin, f"mania-stage-{slot}", Image.new("RGBA", (1, 1)))
            else:
                static_sides[slot] = replace(effect, frames=[representative])
            if not preview and len(effect.frames) > 1:
                for i, frame in enumerate(effect.frames):
                    put(skin, f"respect2mania/{slot}/{i:03}",
                        store_stage_frame(skin_resolution(frame, effect.pixel_ratio), len(effect.frames))
                        if effect.pixel_ratio > 1 else frame)
    note_names = {}
    foregrounds = {}
    side_names = {}
    light_names = {}
    stable_health_margin = 0
    reuse_foreground = (preview and previous_preview and skin.decorations.keys() == previous_preview.decorations.keys()
                        and all(previous_preview.decorations[slot] is effect for slot, effect in skin.decorations.items()))
    for mode in modes:
        widths = COLUMN_WIDTHS[mode]
        stage_width = sum(widths)
        # Keep the Gear at its authored width. Narrow note fields sit inside
        # the same rails and only the keys and notes take up fewer columns.
        gear_width = max(stage_width, sum(COLUMN_WIDTHS[4]))
        colour = skin.gear.color if skin.gear else (0, 0, 0)
        # DJMAX's translucent playfield cover dims the Gear background in play.
        if skin.gear and mode in skin.gear.key_layout:
            colour = tuple(round(channel * .48) for channel in colour)
        column_colour = (*colour, 255)
        row = {
            "ColumnStart": str(320 - stage_width // 2),
            "ColumnWidth": ",".join(map(str, widths)),
            "HitPosition": "405",
            "JudgementLine": "1",
            "NoteBodyStyle": "0",
            "NoteFlipWhenUpsideDownT": "1",
            "KeysUnderNotes": "1",
        }
        if upscroll:
            row["UpsideDown"] = "1"
        if skin.combo_digits:
            row["ComboPosition"] = str(OSU_COMBO_POSITION)
        keys = []
        poses = None
        key_area = None
        backdrop = None
        if skin.gear:
            poses = skin.gear.key_layout.get(mode)
            if poses is not None:
                keys = skin.gear.keys[mode]
            else:
                for width, pair, (source_mode, source_index) in zip(widths, skin.gear.keys[mode],
                                                                   osu_lanes(mode, djmax_8k_lr), strict=True):
                    ratio = width / COLUMN_WIDTHS[source_mode][source_index]
                    keys.append(tuple(scale_key_cap(image, ratio) for image in pair))
        fixed_anchor = poses is not None or bool(bottom and bottom.source_bounds)
        if fixed_anchor:
            from source_preview import HIT_Y
            row["HitPosition"] = str(round((540-HIT_Y)*LEGACY_STAGE_HEIGHT/1080))
        if poses:
            visible = [pose for pair in poses for pose in pair if pose is not None]
            if visible:
                top = max(int(row["HitPosition"])+(2 if hint else 0),
                          min(int((540-y-h/2)*source_scale) for _, h, y, _ in visible))
                end = min(LEGACY_STAGE_HEIGHT, max(ceil((540-y+h/2)*source_scale) for _, h, y, _ in visible))
                if end > top:
                    key_area = stage_width, top, end
        key_height = max((image.height for pair in keys for image in pair if image is not None and image.getbbox()),
                         default=0)
        cap_height = key_height
        key_padding = 0
        footer_size = None
        footer_padding = 0
        playfield_overlap = 0
        if bottom:
            frame = bottom.frames[0]
            if bottom.source_bounds:
                x0, y0, x1, y1 = bottom.source_bounds
                width, height = (x1-x0)*source_scale, (y1-y0)*source_scale
                footer_padding = round((y0-source_bottom)*source_scale)
                footer_size = max(1, round(width)), max(1, round(height))
                playfield_overlap = max(0, int(row["HitPosition"]) + footer_size[1] + footer_padding-LEGACY_STAGE_HEIGHT)
            else:
                width, height = stage_width, frame.height * stage_width / frame.width
                limit = LEGACY_STAGE_HEIGHT - 240 - ceil(cap_height / LEGACY_SCALE) - 4
                if not keys or any(idle is None and active is None for idle, active in keys):
                    limit = min(limit, 29)
                fit = min(1, max(1, limit) / height)
                footer_size = max(1, round(width * fit)), max(1, round(height * fit))
                key_padding = ceil(footer_size[1] * LEGACY_SCALE)
                if not fixed_anchor:
                    hit_position = LEGACY_STAGE_HEIGHT - ceil((key_padding + cap_height) / LEGACY_SCALE) - 8
                    row["HitPosition"] = str(max(240, min(int(row["HitPosition"]), hit_position)))
        if footer_size or foreground_sides:
            foreground_width = 0
            if foreground_sides:
                authored = any(skin.decorations[slot].source_bounds for slot in foreground_sides)
                foreground_width = gear_width if authored else stage_width
            footer_cut = (stage_width, playfield_overlap) if playfield_overlap else None
            # Side art can overlap the field even after trimming the footer.
            # Keep the legacy judgement texture visible above both decorations.
            hit_position = int(row["HitPosition"])
            line_area = (stage_width, hit_position-2, hit_position+2) if hint and fixed_anchor else None
            layout = foreground_width, footer_size, footer_padding, key_area, footer_cut, line_area
            if preview:
                skin.preview_layout = (*layout, animate_sides, upscroll)
            if reuse_foreground and skin.preview_layout == previous_preview.preview_layout:
                prefix = "mania-stage-bottom"
                foreground = next(iter(previous_preview.stage_foregrounds.values()))
                foregrounds[layout] = prefix, foreground, previous_preview.preview_key_backdrop
            elif layout not in foregrounds:
                footer = None
                if footer_size:
                    density = bottom.pixel_ratio
                    size = tuple(value*density for value in footer_size)
                    border = (0, footer_padding*density, 0, 0) if upscroll else (0, 0, 0, footer_padding*density)
                    footer_frames = []
                    for frame in bottom.frames:
                        projected = ImageOps.expand(stage_pixels(frame).resize(size, Image.Resampling.LANCZOS), border)
                        if footer_cut:
                            width = stage_width*density
                            x = (projected.width-width)//2
                            thickness = min(projected.height, (playfield_overlap+1)*density)
                            top = projected.height-thickness if upscroll else 0
                            projected.paste((0, 0, 0, 0), (x, top, x+width, top+thickness))
                        footer_frames.append(store_stage_frame(projected, len(bottom.frames), preview=preview))
                    footer = replace(bottom, frames=footer_frames)
                foreground = stage_foreground(foreground_width, footer, foreground_sides, upscroll=upscroll,
                                              move_footer_band=move_footer_band, preview=preview)
                foreground, backdrop = cut_foreground_bands(foreground, key_area, line_area, upscroll, preview=preview)
                prefix = "mania-stage-bottom" if not foregrounds else f"mania-stage-bottom-layout{len(foregrounds)+1}"
                if not preview:
                    foreground = put_stage_frames(skin, prefix, foreground)
                foregrounds[layout] = prefix, foreground, backdrop
            prefix, foreground, backdrop = foregrounds[layout]
            if preview:
                skin.preview_key_backdrop = backdrop
            skin.stage_foregrounds[mode] = foreground
            row["StageBottom"] = prefix
        if skin.gear:
            row["ColourColumnLine"] = "255,255,255,70"
            if hint:
                row["StageHint"] = hint
            if stage_lights and (light := skin.gear.stage_lights.get(mode)):
                key = id(light.image)
                if key not in light_names:
                    name = f"mania-stage-light-{mode}k" if light_names else "mania-stage-light"
                    light_names[key] = put(skin, name, light.image)
                row["StageLight"] = light_names[key]
                row["LightPosition"] = str(max(0, min(LEGACY_STAGE_HEIGHT, int(row["HitPosition"]) + light.offset)))
                for index, colour in enumerate(light.colours, 1):
                    row[f"ColourLight{index}"] = ",".join(map(str, colour))
            missing_keys = 0
            offset = 0
            for index, (idle, active) in enumerate(keys):
                width = widths[index]
                lane_center = offset+(width-stage_width)/2
                local = (backdrop.crop((offset*backdrop.width//stage_width, 0,
                                       (offset+width)*backdrop.width//stage_width, backdrop.height)) if backdrop else None)
                offset += width
                row[f"Colour{index + 1}"] = ",".join(map(str, column_colour))
                if key_area:
                    idle_pose, active_pose = poses[index]
                    key_axis = None
                    if mode == 4 and (rest := idle_pose or active_pose):
                        # Some 4B caps are grouped closer together than the note lanes.
                        # Match the osu! beam axis and keep the press motion around it.
                        key_axis = rest[3]
                    elif mode in (5, 6):
                        key_axis = lane_center * 480 / sum(COLUMN_WIDTHS[4])
                    idle_image = project_key_cap(idle, idle_pose, width, key_area[1:], source_scale, key_axis, local)
                    row[f"KeyImage{index}"] = put(skin, f"gear-{mode}k-key{index}", idle_image)
                    row[f"KeyImage{index}D"] = (put(skin, f"gear-{mode}k-key{index}d",
                                                    project_key_cap(active, active_pose, width, key_area[1:],
                                                                    source_scale, key_axis, local))
                                                 if active is not None else row[f"KeyImage{index}"])
                elif idle is not None or active is not None:
                    if idle is not None and idle.getbbox():
                        idle = fit_key_cap(idle, cap_height)
                    if active is not None and active.getbbox():
                        active = fit_key_cap(active, cap_height)
                    if key_padding:
                        border = (0, 0, 0, key_padding)
                        if idle is not None:
                            idle = ImageOps.expand(idle, border)
                        if active is not None:
                            active = ImageOps.expand(active, border)
                    row[f"KeyImage{index}"] = put(skin, f"gear-{mode}k-key{index}", idle or transparent())
                    row[f"KeyImage{index}D"] = (put(skin, f"gear-{mode}k-key{index}d", active) if active is not None
                                                  else row[f"KeyImage{index}"])
                else:
                    missing_keys += 1
            if missing_keys:
                skin.warnings.append(f"{mode}K 的 {missing_keys} 列使用默认按键图。")
        if skin.notes:
            for index, lane in enumerate(skin.notes[mode]):
                key = id(lane)
                if key not in note_names:
                    names = note_names[key] = {}
                    for suffix, part in (("", "tap"), ("H", "head"), ("L", "body"), ("T", "tail")):
                        basename = f"note-{mode}k-{index}{suffix.lower()}"
                        names[suffix] = put(skin, basename, getattr(lane, part))
                        for i, frame in enumerate(lane.animations.get(part, ())):
                            put(skin, f"{basename}-{i}", frame)
                for suffix, basename in note_names[key].items():
                    row[f"NoteImage{index}{suffix}"] = basename
        if not stage_lights or (skin.gear and mode not in skin.gear.stage_lights):
            name = "mania-stage-light-clear" if stage_lights else "mania-stage-light"
            if f"{name}.png" not in skin.images:
                put(skin, name, transparent())
            row.update(StageLight=name, LightPosition=row["HitPosition"])
            for index in range(1, mode + 1):
                row[f"ColourLight{index}"] = "255,255,255,0"
        if skin.coolbomb or not hit_explosions:
            row.update(LightingN="lightingN", LightingL="lightingL")
        for slot in ("left", "right"):
            if slot in skin.decorations:
                prefix = f"mania-stage-{slot}"
                effect = static_sides.get(slot)
                inset = (gear_width-stage_width) / 2 if skin.decorations[slot].source_bounds else 0
                if inset:
                    prefix += f"-{stage_width}w"
                if prefix not in side_names and (effect or inset):
                    if effect:
                        frame = stage_pixels(effect.frames[0])
                        amount = round(inset * LEGACY_SCALE * effect.pixel_ratio)
                        if amount:
                            fill = column_colour if poses is not None else (0, 0, 0, 0)
                            canvas = Image.new("RGBA", (frame.width+amount, frame.height), fill)
                            if slot == "left":
                                canvas.paste(frame, (0, 0))
                            else:
                                canvas.paste(frame, (amount, 0))
                            frame = canvas
                        effect = replace(effect, frames=[frame])
                    else:
                        strip = Image.new("RGBA", (round(inset*LEGACY_SCALE*2), 2), column_colour)
                        effect = Effect([strip], 60, pixel_ratio=2)
                    put_stage_frames(skin, prefix, effect, preview=preview)
                    side_names[prefix] = True
                row[f"Stage{slot.title()}"] = prefix
        if skin.stable_health:
            foreground = skin.stage_foregrounds.get(mode)
            if foreground is not None:
                stable_health_margin = max(stable_health_margin,
                                           (foreground.frames[0].width/foreground.pixel_ratio-stage_width)/2)
            if right := row.get("StageRight"):
                if hd := skin.images.get(f"{right}@2x.png"):
                    stable_health_margin = max(stable_health_margin, hd.width/(2*LEGACY_SCALE))
                elif sd := skin.images.get(f"{right}.png"):
                    stable_health_margin = max(stable_health_margin, sd.width/LEGACY_SCALE)
        if note_design:
            for index, track in enumerate(note_design.for_mode(mode), 1):
                if track.track_colour is not None:
                    row[f"Colour{index}"] = ",".join(map(str, (*track.track_colour, 255)))
        skin.rows[mode] = row

    if skin.stable_health:
        # Stable rotates the scorebar at the stage's right edge. Padding across
        # the fill moves it outside the foreground without changing drain length.
        padding = max(0, ceil((stable_health_margin+4)*LEGACY_SCALE/STABLE_HEALTH_SCALE)-16)
        put_gear_health(skin, health, padding=padding, preview=preview)

    if not skin.images:
        raise ValueError("没有找到可导出的素材。")


def write_archive(skin, stream, name, author="DJMAX RESPECT V", *, sound_presets=()):
    with ZipFile(stream, "w", ZIP_STORED) as output:
        output.writestr("skin.ini", skin.ini(name, author).encode("utf-8-sig"))
        if skin.health_hud:
            output.writestr("MainHUDComponents.json", json.dumps(skin.health_hud.layout(), separators=(",", ":")))
        remaining = Counter(map(id, skin.images.values()))
        encoded = {}
        for filename, image in skin.images.items():
            if isinstance(image, PackedStageFrame):
                output.writestr(filename, image.png)
                continue
            key = id(image)
            packet = encoded.get(key)
            if packet is None:
                data = BytesIO()
                image.save(data, "PNG")
                packet = data.getvalue()
                if remaining[key] > 1:
                    encoded[key] = packet
            output.writestr(filename, packet)
            remaining[key] -= 1
            if not remaining[key]:
                encoded.pop(key, None)
        for preset in sound_presets:
            for sample in preset.samples:
                output.writestr(f"respect2mania/sounds/{sample.event}.ogg", sample.ogg)


def write_skin(skin, path, name, author="DJMAX RESPECT V", *, sound_presets=()):
    destination = Path(path).expanduser()
    if destination.is_dir():
        destination /= skin_filename(name)
    elif destination.suffix.lower() != ".osk":
        destination = destination.with_suffix(".osk")
    temporary = None
    try:
        with NamedTemporaryFile(dir=destination.parent, suffix=".partial", delete=False) as stream:
            temporary = Path(stream.name)
            write_archive(skin, stream, name, author, sound_presets=sound_presets)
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
