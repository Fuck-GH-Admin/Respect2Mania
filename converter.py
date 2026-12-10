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
import os

from PIL import Image, ImageChops, ImageEnhance, ImageOps, ImageStat
from UnityPy import Environment
from UnityPy.classes import PPtr

from bundle import Archive
from catalog import CATEGORIES, load_catalog, read_skin_sources

MODES = (4, 5, 6, 8)
DECORATION_SLOTS = {"left": "左侧", "right": "右侧", "bottom": "底部"}
FOLLOW_GEAR = "follow"
# DJMAX fits 4B, 5B and 6B into the same 480 units on its 1080-high stage.
# Round its 213⅓-pixel legacy projection to a symmetric 216-pixel field.
COLUMN_WIDTHS = {4: (54,)*4, 5: (43, 43, 44, 43, 43), 6: (36,)*6, 8: (27,)*8}
LEGACY_SCALE = 1.6
LEGACY_STAGE_HEIGHT = 480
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


def has_sprite_renderer(node):
    return any(pair.component and pair.component.type.name == "SpriteRenderer"
               for pair in node.deref_parse_as_object().m_Component)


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
    animations: dict[str, tuple[Image.Image, ...]] = field(default_factory=dict)

    def frame(self, part, index):
        frames = self.animations.get(part)
        return frames[index % len(frames)] if frames else getattr(self, part)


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


def stage_pixels(image):
    return image.decode() if isinstance(image, PackedStageFrame) else image


def store_stage_frame(image, count):
    if image.width * image.height * count * 4 > STAGE_FRAME_MEMORY:
        return PackedStageFrame(image)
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

    def ini(self, name, author):
        def single_line(value):
            return " ".join(value.splitlines()).strip().replace("//", "/")

        lines = [
            "[General]",
            f"Name: {single_line(name) or 'DJMAX Mania'}",
            f"Author: {single_line(author) or 'DJMAX RESPECT V'}",
            "Version: 2.7",
            f"AnimationFramerate: {LEGACY_STAGE_FPS}",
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
        self.coolbomb_sources = None

    def close(self):
        for archive in self.archives.values():
            archive.close()
        self.archives.clear()
        self.files.clear()
        self.results.clear()
        self.__dict__.pop("fever_hud",None)
        self.__dict__.pop("timing_hud",None)
        self.__dict__.pop("native_interludes",None)
        self.__dict__.pop("stage_awards",None)
        self.__dict__.pop("stage_media",None)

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
                for files in self.files.values():
                    for file in files:
                        file._cache.clear()
        return None

    def extract(self, category, name, modes):
        key = (category, name, modes)
        if key in self.results:
            self.results.move_to_end(key)
            return self.results[key]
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
                result = extract_decorations(root, modes)
            elif category == "combo":
                from combo import extract_combo
                result = extract_combo(root, modes)
            elif category.startswith("source_"):
                from source_preview import extract_source_coolbomb, extract_source_gear, extract_source_judgement, extract_source_notes
                extract = {"source_gear": extract_source_gear, "source_notes": extract_source_notes,
                           "source_judgement": extract_source_judgement, "source_coolbomb": extract_source_coolbomb}
                result = extract[category](root, modes)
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

    def prepare(self, selection, modes, progress=lambda _: None, *, animate_sides=False, upscroll=False):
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
                if category == "combo":
                    skin.combo_digits, skin.combo_overlap = result.osu_digits()
                else:
                    setattr(skin, SKIN_FIELDS[category], result)
                if category == "judgement":
                    from judgement import bake_judgements

                    source = self.extract("source_judgement", name, ())
                    skin.judgement_animations = bake_judgements(source)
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
        populate(skin, modes, animate_sides=animate_sides, upscroll=upscroll)
        return skin


def extract_notes(root, modes):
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
    return notes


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
    else:
        middle = height // 2
        body = image.crop((0, middle, image.width, min(height, middle + max(1, height // 5))))
        if body.getbbox() is None:
            body = image
        head, tail = tap, tap
    return head, body, tail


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


def extract_gear(root, modes):
    from source_preview import read_health_bar, read_texture

    file = root.deref().assets_file
    entries = None
    line = None
    color = (15, 19, 27)
    health = None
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
                        renderer = bar.deref_parse_as_object()
                        health = read_texture(renderer.m_Sprite, renderer.m_FlipX, renderer.m_FlipY).image
    if entries is None:
        raise ValueError("找不到 Gear 按键配置。")
    refs = {(row["m_keyMode"], row["m_trackId"]): row for row in entries}
    keys = {}
    stage_lights = {}
    beam_images = {}
    for mode in modes:
        keys[mode] = []
        beams = []
        for track in TRACKS[mode]:
            refs_for_track = refs.get((mode, track))
            if refs_for_track is None:
                keys[mode].append((None, None))
                beams.append(None)
                continue
            beam_ref = dereference(file, refs_for_track.get("m_keyPressBarAnim"))
            beam = read_key_beam(beam_ref, beam_images) if beam_ref else None
            beams.append(beam)
            idle = dereference(file, refs_for_track.get("m_btnDefault"))
            active = dereference(file, refs_for_track.get("m_btnPressAnim"))
            idle_sprite = preferred_sprite(idle, ("Btn", "BtnDeco")) if idle else None
            pressed = active.deref_parse_as_object().m_GameObject if active else None
            active_sprite = preferred_sprite(pressed, ("Btn", "Hit", "BtnHit")) if pressed else None
            if idle_sprite is None and active_sprite is None:
                trigger = mode == 8 and track in (TRACKS[8][0], TRACKS[8][-1])
                # A capless Gear still needs a key texture in the first column
                # for lazer to load its legacy stage and input lights.
                if beam or (trigger and (beam_ref or (idle and pressed and has_sprite_renderer(idle)
                                                    and has_sprite_renderer(pressed)))):
                    blank = transparent()
                    keys[mode].append((blank, blank))
                    continue
            keys[mode].append((sprite_image(idle_sprite, 256) if idle_sprite else None,
                               sprite_image(active_sprite, 256) if active_sprite else None))
        if stage_light := project_stage_light(beams):
            stage_lights[mode] = stage_light
    return Gear(keys, line, color, stage_lights, health)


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


def put_stage_frames(skin, prefix, effect):
    frames = effect.frames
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


def put_gear_health(skin, source):
    # The DJMAX fill is stored as a left-to-right strip before Unity rotates it.
    # Legacy osu! handles the health value and, in stable mania, the rotation.
    scale = LEGACY_STAGE_HEIGHT / 1080
    width = max(2, round(source.width * scale))
    height = max(2, round(source.height * scale))
    fill = source.resize((2*width, 2*height), Image.Resampling.LANCZOS)
    bg = Image.new("RGBA", (2*(width+10), 2*(height+20)))
    dim = ImageEnhance.Brightness(fill).enhance(.24)
    bg.paste(dim, (10, 32))
    put_stage_frames(skin, "scorebar-bg", Effect([bg], 60, pixel_ratio=2))
    put_stage_frames(skin, "scorebar-colour", Effect([fill], 60, pixel_ratio=2))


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


def stage_foreground(width, footer, sides, *, upscroll=False):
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
        frames.append(store_stage_frame(canvas, count))
    return Effect(frames, float(count * LEGACY_STAGE_FPS / period), pixel_ratio=density)


def populate(skin, modes, *, animate_sides=False, upscroll=False):
    if skin.gear and skin.gear.health is not None:
        put_gear_health(skin, skin.gear.health)
    hint = None
    if skin.gear and skin.gear.line is not None and skin.gear.line.getbbox():
        hint = "mania-stage-hint"
        put_stage_frames(skin, hint, Effect([compact_hit_line(skin.gear.line)], 60, pixel_ratio=2))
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
    if skin.coolbomb:
        effect = skin.coolbomb
        fps = effect.fps if 1 <= effect.fps <= 240 else 60
        # Legacy mania lighting receives timing from the target client.
        indices = [min(len(effect.frames) - 1, int(i * fps / 60))
                   for i in range(min(180, max(1, round(len(effect.frames) * 60 / fps))))]
        frames_hd = {i: ImageOps.contain(effect.frames[i], (2*OSU_LIGHTING_SPAN,)*2, Image.Resampling.LANCZOS)
                     for i in set(indices)}
        frames_sd = {i: skin_resolution(image, 2) for i, image in frames_hd.items()}
        for prefix in ("lightingN", "lightingL"):
            for index, frame in enumerate(indices):
                name = prefix if len(indices) == 1 else f"{prefix}-{index}"
                put(skin, name, frames_sd[frame])
                put(skin, name + "@2x", frames_hd[frame])
    foreground_sides = {}
    source_bottom = min((-540, *(effect.source_bounds[1] for effect in skin.decorations.values()
                                  if effect.source_bounds)))
    source_height = 540 - source_bottom
    for slot, effect in skin.decorations.items():
        if slot != "bottom":
            if effect.source_bounds and (padding := effect.source_bounds[1]-source_bottom):
                frames = [store_stage_frame(ImageOps.expand(stage_pixels(frame), (0, 0, 0, padding)), len(effect.frames))
                          for frame in effect.frames]
                effect = replace(effect, frames=frames)
            representative = next((frame for frame in effect.frames if frame.getbbox()), effect.frames[0])
            if effect.overlap or (animate_sides and len(effect.frames) > 1):
                foreground_sides[slot] = effect if animate_sides else replace(effect, frames=[representative])
                put(skin, f"mania-stage-{slot}", Image.new("RGBA", (1, 1)))
            else:
                put_stage_frames(skin, f"mania-stage-{slot}", replace(effect, frames=[representative]))
            if len(effect.frames) > 1:
                for i, frame in enumerate(effect.frames):
                    put(skin, f"respect2mania/{slot}/{i:03}",
                        store_stage_frame(skin_resolution(frame, effect.pixel_ratio), len(effect.frames))
                        if effect.pixel_ratio > 1 else frame)
    note_names = {}
    foregrounds = {}
    light_names = {}
    for mode in modes:
        widths = COLUMN_WIDTHS[mode]
        stage_width = sum(widths)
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
        keys = skin.gear.keys[mode] if skin.gear else ()
        key_height = max((image.height for pair in keys for image in pair if image is not None), default=0)
        cap_height = key_height
        key_padding = 0
        footer_size = None
        footer_padding = 0
        if bottom := skin.decorations.get("bottom"):
            frame = bottom.frames[0]
            if bottom.source_bounds:
                from source_preview import HIT_Y

                x0, y0, x1, y1 = bottom.source_bounds
                scale_x = stage_width / 480
                scale_y = LEGACY_STAGE_HEIGHT / source_height
                width, height = (x1-x0)*scale_x, (y1-y0)*scale_y
                footer_padding = round((y0-source_bottom)*scale_y)
                # StageBottom sits above the keys in a legacy skin. Give the
                # caps a compact area of their own close to the authored line.
                cap_height = min(key_height, round(24*LEGACY_SCALE))
                row["HitPosition"] = str(round((540-HIT_Y)*scale_y))
            else:
                width, height = stage_width, frame.height * stage_width / frame.width
            limit = LEGACY_STAGE_HEIGHT - 240 - ceil(cap_height / LEGACY_SCALE) - footer_padding - 4
            if not keys or any(idle is None and active is None for idle, active in keys):
                # The client positions fallback keys itself, so keep their lower overlay shallow.
                limit = min(limit, 29)
            fit = min(1, max(1, limit) / height)
            footer_size = max(1, round(width * fit)), max(1, round(height * fit))
            key_padding = ceil((footer_size[1] + footer_padding) * LEGACY_SCALE)
            gap = 4 if bottom.source_bounds else 8
            hit_position = LEGACY_STAGE_HEIGHT - ceil((key_padding + cap_height) / LEGACY_SCALE) - gap
            row["HitPosition"] = str(max(240, min(int(row["HitPosition"]), hit_position)))
        if footer_size or foreground_sides:
            layout = stage_width, footer_size, footer_padding
            if layout not in foregrounds:
                footer = None
                if footer_size:
                    density = bottom.pixel_ratio
                    size = tuple(value*density for value in footer_size)
                    border = (0, footer_padding*density, 0, 0) if upscroll else (0, 0, 0, footer_padding*density)
                    footer_frames = [store_stage_frame(ImageOps.expand(
                        stage_pixels(frame).resize(size, Image.Resampling.LANCZOS), border), len(bottom.frames))
                                     for frame in bottom.frames]
                    footer = replace(bottom, frames=footer_frames)
                foreground = stage_foreground(stage_width, footer, foreground_sides, upscroll=upscroll)
                prefix = "mania-stage-bottom" if not foregrounds else f"mania-stage-bottom-layout{len(foregrounds)+1}"
                foreground = put_stage_frames(skin, prefix, foreground)
                foregrounds[layout] = prefix, foreground
            prefix, foreground = foregrounds[layout]
            skin.stage_foregrounds[mode] = foreground
            row["StageBottom"] = prefix
        if skin.gear:
            row["ColourColumnLine"] = "255,255,255,128"
            if hint:
                row["StageHint"] = hint
            if light := skin.gear.stage_lights.get(mode):
                key = id(light.image)
                if key not in light_names:
                    name = f"mania-stage-light-{mode}k" if light_names else "mania-stage-light"
                    light_names[key] = put(skin, name, light.image)
                row["StageLight"] = light_names[key]
                row["LightPosition"] = str(max(0, min(LEGACY_STAGE_HEIGHT, int(row["HitPosition"]) + light.offset)))
                for index, colour in enumerate(light.colours, 1):
                    row[f"ColourLight{index}"] = ",".join(map(str, colour))
            missing_keys = 0
            for index, (idle, active) in enumerate(keys):
                row[f"Colour{index + 1}"] = ",".join(map(str, (*skin.gear.color, 255)))
                if idle is not None or active is not None:
                    if idle is not None:
                        idle = fit_key_cap(idle, cap_height)
                    if active is not None:
                        active = fit_key_cap(active, cap_height)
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
        if skin.coolbomb:
            row.update(LightingN="lightingN", LightingL="lightingL")
        for slot in ("left", "right"):
            if slot in skin.decorations:
                row[f"Stage{slot.title()}"] = f"mania-stage-{slot}"
        skin.rows[mode] = row

    if not skin.images:
        raise ValueError("没有找到可导出的素材。")


def write_archive(skin, stream, name, author="DJMAX RESPECT V", *, sound_presets=()):
    with ZipFile(stream, "w", ZIP_STORED) as output:
        output.writestr("skin.ini", skin.ini(name, author).encode("utf-8-sig"))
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
    if destination.suffix.lower() != ".osk":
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
