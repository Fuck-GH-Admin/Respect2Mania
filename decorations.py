"""Bake the idle stage decorations using the gameplay scene and a reference tempo."""

from dataclasses import replace
from fractions import Fraction
from math import ceil, floor
import re

from PIL import Image, ImageChops

from converter import (COLUMN_WIDTHS, LEGACY_SCALE, LEGACY_STAGE_FPS, Effect, PackedStageFrame, PreviewStageFrame,
                       stage_loop_frames, stage_pixels, stage_sample_count, store_stage_frame)

# A four-beat measure lasts two seconds at the 120 BPM export reference.
MEASURE_SECONDS = 2
VIEWPORTS = {
    "left": (-960, -540, -240, 540),
    "right": (240, -540, 960, 540),
    "bottom": (-260, -545, 260, -345),
}
SOURCE_CONTROL = re.compile(r"^btn(?:\d|analog)|^hp|^analogguide|^effector|^gameover|"
                            r"score|speed|controller|keymode|progress", re.I)


def source_decoration_slot(path, bounds):
    """Assign a complete source renderer using its authored path and placement."""
    if len(path)<3 or path[1] not in ("GearPanel","FgPanel"):
        return None
    names = tuple(part.casefold() for part in path[2:])
    named_side = any(name.startswith(("gearleft","gearright","leftdeco","rightdeco")) for name in names)
    # Several prefabs group their outer frame alongside the life meter.
    if any(SOURCE_CONTROL.search(name) and not (name=="hp" and named_side) for name in names):
        return None
    left,bottom,right,top = bounds
    side_edge = VIEWPORTS["right"][0]
    center_x,center_y = (left+right)/2,(bottom+top)/2
    if right<=-side_edge or left>=side_edge or (
        named_side and (left<-side_edge and center_x<-side_edge/2 or right>side_edge and center_x>side_edge/2)
    ):
        return "left" if center_x<0 else "right"
    if path[1]=="FgPanel":
        return None
    # Some prefabs put the full-height rails and their backdrop under Bottom.
    if abs(center_x)>=side_edge and top>-250:
        return "left" if center_x<0 else "right"
    if any(name.startswith(("bottom","buttom")) for name in names):
        return "bottom"
    if abs(center_x)>=side_edge:
        return "left" if center_x<0 else "right"
    if bottom<VIEWPORTS["bottom"][3] and center_y<=-300 and top<-190:
        return "bottom"
    return None


def decoration_periods(scene):
    periods = {slot: set() for slot in VIEWPORTS}
    affected = [set() for node in scene.nodes]
    masked_orders = {slot: set() for slot in VIEWPORTS}

    def add_period(slots, seconds):
        if seconds > 0:
            frames = max(1, Fraction(seconds * LEGACY_STAGE_FPS).limit_denominator(1000))
            for slot in slots:
                periods[slot].add(frames)

    for index, node in enumerate(scene.nodes):
        for sprite in node.art:
            if not (slot := sprite.decoration_slot):
                continue
            affected[index].add(slot)
            if sprite.mask_mode:
                masked_orders[slot].add(sprite.order)
            if sprite.beats_per_measure and sprite.frames:
                add_period((slot,), MEASURE_SECONDS / sprite.beats_per_measure)
            elif sprite.frames and sprite.loop and not sprite.frame_trigger:
                add_period((slot,), len(sprite.frames) / sprite.fps)
            if opacity := sprite.beat_opacity:
                add_period((slot,), MEASURE_SECONDS / opacity.rate)
    for index in reversed(range(len(scene.nodes))):
        node = scene.nodes[index]
        affected[index].update(slot for slot, orders in masked_orders.items()
                               if any(mask.accepts(order) for mask in node.masks for order in orders))
        if node.parent is not None:
            affected[node.parent].update(affected[index])
    for clip in scene.clips:
        if clip.trigger or clip.rest_at_end or not clip.duration:
            continue
        slots = set().union(*(affected[index] for index, _, _ in clip.tracks))
        if clip.beats_per_measure:
            add_period(slots, MEASURE_SECONDS / clip.beats_per_measure)
        elif clip.automatic and (clip.loop or clip.ping_pong):
            add_period(slots, (2 if clip.ping_pong else 1) * clip.duration)
    return {slot: stage_loop_frames(values) for slot, values in periods.items()}


def fit_decoration_cycles(scene, period):
    seconds = float(period / LEGACY_STAGE_FPS)
    measures = seconds / MEASURE_SECONDS

    def fit(rate, span):
        return max(1, round(rate * span)) / span if rate > 0 else rate

    def fit_sprite(sprite):
        if not sprite.decoration_slot:
            return sprite
        changes = {}
        if sprite.frames:
            if sprite.beats_per_measure:
                changes["beats_per_measure"] = fit(sprite.beats_per_measure, measures)
            elif sprite.loop and not sprite.frame_trigger:
                changes["fps"] = len(sprite.frames) * fit(sprite.fps / len(sprite.frames), seconds)
        if opacity := sprite.beat_opacity:
            changes["beat_opacity"] = replace(opacity, rate=fit(opacity.rate, measures))
        return replace(sprite, **changes) if changes else sprite

    def fit_clip(clip):
        if clip.trigger or clip.rest_at_end or not clip.duration:
            return clip
        if clip.beats_per_measure:
            return replace(clip, beats_per_measure=fit(clip.beats_per_measure, measures))
        if clip.automatic and (clip.loop or clip.ping_pong):
            duration = clip.duration * (2 if clip.ping_pong else 1)
            return replace(clip, playback_rate=duration * fit(1 / duration, seconds))
        return clip

    return replace(scene, nodes=tuple(replace(node, art=tuple(map(fit_sprite, node.art))) for node in scene.nodes),
                   clips=tuple(map(fit_clip, scene.clips)))


def layer_bounds(layer):
    a, b, c, d, x, y = layer.matrix
    points = [(a*u+b*v+x, c*u+d*v+y) for u in (layer.x, layer.x+layer.width)
              for v in (layer.top, layer.top-layer.height)]
    xs, ys = zip(*points)
    return min(xs), min(ys), max(xs), max(ys)


def bake_slot(scene, slot, period, textures, *, preview_sides=None):
    from PySide6.QtCore import QPointF, QRectF, Qt
    from PySide6.QtGui import QImage, QPainter

    from source_render import paint_source_layer

    count = stage_sample_count(period)
    preview = preview_sides is not None
    still = preview_sides is False and slot in ("left", "right")
    scene = fit_decoration_cycles(scene, period)
    times = (float(index * period / (count * LEGACY_STAGE_FPS)) for index in range(count))
    samples = [scene.layers(time, measure=time/MEASURE_SECONDS, decoration_slots=(slot,), settled=True)
               for time in times]
    bounds = [layer_bounds(layer) for layers in samples for layer in layers if layer.alpha]
    if not bounds:
        return None
    left, bottom, right, top = VIEWPORTS[slot]
    bottom = floor(min(bottom, min(box[1] for box in bounds)))
    if slot == "left":
        right = min(VIEWPORTS["right"][0], ceil(max(right, max(box[2] for box in bounds))))
        left = max(left, floor(min(VIEWPORTS[slot][2]-1, min(box[0] for box in bounds))))
    elif slot == "right":
        left = max(VIEWPORTS["left"][2], floor(min(left, min(box[0] for box in bounds))))
        right = min(right, ceil(max(VIEWPORTS[slot][0]+1, max(box[2] for box in bounds))))
    else:
        from source_preview import HIT_Y

        half = min(VIEWPORTS["right"][2], ceil(max(right, max(max(-box[0], box[2]) for box in bounds))))
        left, right = -half, half
        top = min(HIT_Y, ceil(max(top, max(box[3] for box in bounds))))
    width, height = right-left, top-bottom
    viewport = QRectF(0, 0, width, height)
    origin = QPointF(-left, top)
    frames = []
    for layers in samples:
        target = QImage(width, height, QImage.Format.Format_ARGB32_Premultiplied)
        target.fill(Qt.GlobalColor.transparent)
        tinted, masks = {}, {}

        def picture(image, tint):
            if id(image) not in textures:
                raw = image if image.mode == "RGBA" else image.convert("RGBA")
                textures[id(image)] = (raw, QImage(raw.tobytes(), raw.width, raw.height, raw.width*4,
                                                   QImage.Format.Format_RGBA8888).copy())
            raw, original = textures[id(image)]
            if tint == (255, 255, 255):
                return original
            key = (id(image), tint)
            if key not in tinted:
                rgba = ImageChops.multiply(raw, Image.new("RGBA", raw.size, (*tint,255)))
                tinted[key] = QImage(rgba.tobytes(), rgba.width, rgba.height, rgba.width*4,
                                     QImage.Format.Format_RGBA8888).copy()
            return tinted[key]

        painter = QPainter(target)
        try:
            painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
            for layer in sorted(layers, key=lambda item: item.order):
                paint_source_layer(painter, layer, viewport, origin, 1, masks, picture)
        finally:
            painter.end()
        rgba = target.convertToFormat(QImage.Format.Format_RGBA8888)
        image = Image.frombytes("RGBA", (width, height), rgba.bits())
        if still:
            if image.getbbox():
                frames.append(image)
                break
        else:
            frames.append(store_stage_frame(image, count, preview=preview))
    boxes = [box for frame in frames if (box := frame.getbbox())]
    if not boxes:
        return None
    overlap = 0
    if slot in ("left", "right"):
        edge = VIEWPORTS[slot][2 if slot == "left" else 0]
        seam = edge-left
        x0 = min(seam, min(box[0] for box in boxes))
        x1 = max(seam, max(box[2] for box in boxes))
        overlap = x1-seam if slot == "left" else seam-x0
        # Match the lanes' horizontal scale. StageLeft and StageRight measure
        # their native width in framework pixels, unlike StageBottom.
        source_width = VIEWPORTS["right"][0] - VIEWPORTS["left"][2]
        scale = sum(COLUMN_WIDTHS[4]) * LEGACY_SCALE * 2 / source_width
        outer_width = round((x1-x0-overlap) * scale)
        overlap = round(overlap * scale)
        size = max(1, outer_width+overlap), height
        frames = [store_stage_frame(stage_pixels(frame).crop((x0, 0, x1, height))
                                   .resize(size, Image.Resampling.LANCZOS), len(frames), preview=preview)
                  for frame in frames]
    first = frames[0]
    if isinstance(first, PreviewStageFrame):
        identical = all(first.pixels == frame.pixels for frame in frames[1:])
    elif isinstance(first, PackedStageFrame):
        identical = all(first.png == frame.png for frame in frames[1:])
    else:
        identical = all(ImageChops.difference(first, frame).getbbox(alpha_only=False) is None for frame in frames[1:])
    if identical:
        frames = frames[:1]
    return Effect(frames, float(count * LEGACY_STAGE_FPS / period), overlap, pixel_ratio=2,
                  source_bounds=(left, bottom, right, top))


def extract_decorations(root, _modes, *, preview_sides=None):
    from source_preview import extract_source_gear

    # Key roots are excluded from the decoration slots. Use a consistent
    # portrait choice so re-exporting the same Gear produces the same artwork.
    scene = extract_source_gear(root, (4,), portrait_choice=0)
    textures = {}
    return {slot: effect for slot, period in decoration_periods(scene).items()
            if (effect := bake_slot(scene, slot, period, textures, preview_sides=preview_sides)) is not None}
