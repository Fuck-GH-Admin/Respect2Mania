"""Create skin library previews from the installed DJMAX assets."""

from dataclasses import dataclass
from io import BytesIO
import logging

from PIL import Image, ImageChops, ImageOps

from catalog import read_skin_sources
from converter import (NOTE_FIELDS, TRACKS, Converter, dereference, extract_judgements, note_sprite, scripts,
                       sprite_image, walk)
from note_design import custom_note_parts


THUMBNAIL_CATEGORIES = ("note", "gear", "judgement", "combo")
THUMBNAIL_SIZE = (64, 52)
PREVIEW_SIZE = (192, 156)
logger = logging.getLogger(__name__)


@dataclass(frozen=True)
class Thumbnail:
    png: bytes = b""
    shape: str = ""


def visible_art(image):
    alpha = image.getchannel("A")
    bounds = alpha.point(lambda value: 255 if value >= 36 else 0).getbbox() or alpha.getbbox()
    return image.crop(bounds) if bounds else image


def note_shape(images):
    # Short-key silhouettes in the installed skins fall into two groups. Use
    # ordinary lanes and trim empty atlas padding before measuring.
    shapes = {"球" if image.width < 1.45*image.height else "砖" for image in images if image.getbbox()}
    return "球／砖" if len(shapes) > 1 else next(iter(shapes), "")


def place(canvas, image, box):
    x, y, width, height = box
    art = ImageOps.contain(image, (width, height), Image.Resampling.LANCZOS)
    canvas.alpha_composite(art, (x+(width-art.width)//2, y+(height-art.height)//2))


def custom_note_thumbnail(design):
    canvas = Image.new("RGBA", PREVIEW_SIZE)
    for shape, box in (("ball", (18, 24, 75, 108)), ("brick", (100, 24, 76, 108))):
        tap, *_ = custom_note_parts(shape, design.default_colour(shape))
        place(canvas, visible_art(tap), box)
    output = BytesIO()
    canvas.save(output, "PNG")
    return Thumbnail(output.getvalue(), "球／砖")


def note_thumbnail(root):
    _, components = next(walk(root))
    pool = next(ptr for name, ptr in scripts(components) if name == "SteamNotePoolV2")
    source = dereference(pool.deref().assets_file, pool.deref_parse_as_dict()["m_source"])
    file = source.deref().assets_file
    rows = {row["TrackIndex"]: row for row in source.deref_parse_as_dict()[NOTE_FIELDS[4]]}
    images = [visible_art(sprite_image(sprite, 256)) for track in TRACKS[4]
              if (sprite := note_sprite(file, rows[track]["TrackSingleNoteSource"], "SingleNoteSprite"))]
    shape = note_shape(images)
    canvas = Image.new("RGBA", PREVIEW_SIZE)
    if shape == "球":
        boxes = ((9, 34, 82, 88), (101, 34, 82, 88))
    else:
        boxes = ((8, 14, 176, 59), (8, 83, 176, 59))
    for image, box in zip(images, boxes):
        place(canvas, image, box)
    return canvas, shape


def combo_thumbnail(combo):
    digits, overlap = combo.osu_digits()
    images = [digits[char] for char in "123"]
    width = sum(image.width for image in images) - overlap*(len(images)-1)
    canvas = Image.new("RGBA", (width, max(image.height for image in images)))
    x = 0
    for image in images:
        canvas.alpha_composite(image, (x, 0))
        x += image.width-overlap
    return visible_art(canvas)


def render_gear_thumbnail(scene):
    from PySide6.QtCore import QPointF, QRectF, Qt
    from PySide6.QtGui import QImage, QPainter

    from decorations import layer_bounds
    from source_render import paint_source_layer

    layers = scene.layers(.4, decoration_slots=("left", "right", "bottom"), settled=True)
    if not layers:
        layers = scene.layers(.4, settled=True)
    if not layers:
        raise ValueError("没有 Gear 缩略图素材。")
    boxes = [layer_bounds(layer) for layer in layers]
    left = min(box[0] for box in boxes)
    bottom = min(box[1] for box in boxes)
    right = max(box[2] for box in boxes)
    top = max(box[3] for box in boxes)
    width, height = PREVIEW_SIZE
    scale = min(width/max(1, right-left), height/max(1, top-bottom))
    width, height = max(1, round((right-left)*scale)), max(1, round((top-bottom)*scale))
    viewport = QRectF(0, 0, width, height)
    origin = QPointF(-left*scale, top*scale)
    target = QImage(width, height, QImage.Format.Format_ARGB32_Premultiplied)
    target.fill(Qt.GlobalColor.transparent)
    textures = {}

    def picture(image, tint):
        key = id(image), tint
        if key not in textures:
            rgba = image.convert("RGBA")
            if tint != (255, 255, 255):
                rgba = ImageChops.multiply(rgba, Image.new("RGBA", rgba.size, (*tint, 255)))
            textures[key] = QImage(rgba.tobytes(), rgba.width, rgba.height, rgba.width*4,
                                   QImage.Format.Format_RGBA8888).copy()
        return textures[key]

    masks = {}
    painter = QPainter(target)
    try:
        painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        for layer in sorted(layers, key=lambda layer: layer.order):
            paint_source_layer(painter, layer, viewport, origin, scale, masks, picture)
    finally:
        painter.end()
    target = target.convertToFormat(QImage.Format.Format_RGBA8888)
    return Image.frombytes("RGBA", (width, height), target.bits())


class ThumbnailReader:
    """Own a separate Unity environment for the library worker."""

    def __init__(self, aa):
        self.aa = aa
        self.converter = None
        self.mini_gears = {}

    def read_batch(self, entries):
        if self.converter is None:
            self.converter = Converter(self.aa)
            self.mini_gears = {asset.name.casefold().removeprefix("mini"): asset
                               for asset in read_skin_sources(self.aa)
                               if asset.category == "mini_gear" and asset.resource_type == "UnityEngine.Sprite"}
        try:
            return [(entry.name, self.read(entry)) for entry in entries]
        finally:
            self.converter.release_read_cache()

    def read(self, entry):
        try:
            shape = ""
            converter = self.converter
            if entry.category == "note":
                canvas, shape = note_thumbnail(converter.prefab(entry))
            else:
                if entry.category == "gear":
                    mini = self.mini_gears.get(entry.name.casefold())
                    image = (sprite_image(converter.prefab(mini).deref_parse_as_object()) if mini else
                             render_gear_thumbnail(converter.extract("source_gear", entry.name, (4,))))
                elif entry.category == "judgement":
                    images = extract_judgements(converter.prefab(entry), ())
                    image = images.get("300g") or next(iter(images.values()))
                else:
                    image = combo_thumbnail(converter.extract("combo", entry.name, ()))
                canvas = Image.new("RGBA", PREVIEW_SIZE)
                width, height = PREVIEW_SIZE
                place(canvas, visible_art(image), (8, 8, width-16, height-16))
            if not canvas.getbbox():
                return Thumbnail(shape=shape)
            output = BytesIO()
            canvas.save(output, "PNG")
            return Thumbnail(output.getvalue(), shape)
        except (OSError, ValueError, KeyError, StopIteration, AttributeError) as error:
            logger.debug("Could not read thumbnail for %s: %s", entry.address, error)
            return Thumbnail()

    def close(self):
        if self.converter is not None:
            self.converter.close()
