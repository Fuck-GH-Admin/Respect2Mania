"""Bake the source judgement sprites into osu!mania hit bursts."""

from math import ceil

from PIL import Image, ImageChops
from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import QImage, QPainter

from converter import Effect, JUDGEMENT_MAP
from source_render import paint_source_layer

JUDGEMENT_FPS = 20
JUDGEMENT_VISIBLE_SECONDS = .22


def bake_judgements(source):
    result = {}
    for slot, name in JUDGEMENT_MAP.items():
        key = f"max{name}" if name.isdigit() else name.lower()
        if key in source and (effect := bake_judgement(source[key])):
            result[slot] = effect
    return result


def layer_corners(layer):
    a, b, c, d, x, y = layer.matrix
    for u in (layer.x, layer.x + layer.width):
        for v in (layer.top, layer.top - layer.height):
            yield a*u + b*v + x, c*u + d*v + y


def bake_judgement(visual):
    duration = visual.duration / visual.speed if visual.speed > 0 else 0
    if duration <= 0:
        return None
    # Keep the native sequence of poses within the client's visible hit burst.
    # Ignore the empty time before and after the source artwork is shown.
    sample_count = max(1, ceil(duration * 120))
    samples = [visual.layers(duration*(index+.5)/sample_count) for index in range(sample_count)]
    visible = [index for index, layers in enumerate(samples) if any(layer.alpha > 1/255 for layer in layers)]
    if not visible:
        return None
    count = ceil(JUDGEMENT_VISIBLE_SECONDS * JUDGEMENT_FPS)
    first, last = visible[0], visible[-1]
    material = [samples[first + (2*index+1)*(last-first+1)//(2*count)] for index in range(count)]
    points = [point for layers in material for layer in layers for point in layer_corners(layer)]
    if not points:
        return None
    xs, ys = zip(*points)
    left, right, bottom, top = min(xs), max(xs), min(ys), max(ys)
    max_side = max(right-left, top-bottom)
    if max_side <= 0:
        return None

    scale = min(1, 508/max_side)
    viewport = QRectF(0, 0, ceil((right-left)*scale)+4, ceil((top-bottom)*scale)+4)
    origin = QPointF(2-left*scale, 2+top*scale)
    converted = {}

    def picture(image, tint):
        key = id(image), tint
        if key not in converted:
            rgba = image.convert("RGBA") if image.mode != "RGBA" else image
            if tint != (255, 255, 255):
                rgba = ImageChops.multiply(rgba, Image.new("RGBA", rgba.size, (*tint, 255)))
            converted[key] = QImage(rgba.tobytes(), rgba.width, rgba.height, rgba.width*4,
                                    QImage.Format.Format_RGBA8888).copy()
        return converted[key]

    frames = []
    for layers in material:
        image = QImage(round(viewport.width()), round(viewport.height()), QImage.Format.Format_ARGB32_Premultiplied)
        image.fill(Qt.GlobalColor.transparent)
        painter = QPainter(image)
        try:
            painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
            masks = {}
            for layer in sorted(layers, key=lambda item: item.order):
                paint_source_layer(painter, layer, viewport, origin, scale, masks, picture)
        finally:
            painter.end()
        rgba = image.convertToFormat(QImage.Format.Format_RGBA8888)
        frames.append(Image.frombytes("RGBA", (rgba.width(), rgba.height()), rgba.bits()))
    if any(frame.getbbox() for frame in frames) and any(
        ImageChops.difference(frames[0], frame).getbbox(alpha_only=False) for frame in frames[1:]
    ):
        return Effect(frames, JUDGEMENT_FPS)
    return None
