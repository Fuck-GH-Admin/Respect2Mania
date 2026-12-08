"""Bake the stage-facing 2D layers of a Gear prefab into skin frames."""

from bisect import bisect_right
from dataclasses import dataclass
from functools import cache
import math
import re

from PIL import Image, ImageOps

from converter import Effect, dereference, scripts, sprite_image, walk

FPS = 20
REGIONS = {
    "left": (-475, -540, -240, 540),
    "right": (240, -540, 475, 540),
    "bottom": (-260, -545, 260, -345),
}
DETAIL = .32
CONTROL = re.compile(r"^(?:[4-8]btn|btn\d|btnanalog|analogguide)|score|speed|controller|keymode|progress", re.I)
FILTER = Image.Resampling.BILINEAR


@dataclass
class Curve:
    times: list
    values: list
    step: bool = False

    def sample(self, time):
        index = bisect_right(self.times, time)
        if index == 0:
            return self.values[0]
        if self.step or index == len(self.times):
            return self.values[index - 1]
        a, b = self.times[index-1:index+1]
        weight = (time-a) / (b-a)
        left, right = self.values[index-1:index+1]
        if isinstance(left, dict):
            return {key: left[key] + (right[key] - left[key]) * weight for key in left}
        return left + (right-left)*weight


@dataclass
class Node:
    position: tuple
    scale: tuple
    angle: float
    active: bool
    renderers: list


def angle(quaternion):
    return math.atan2(2 * (quaternion["w"] * quaternion["z"] + quaternion["x"] * quaternion["y"]),
                      1 - 2 * (quaternion["y"]**2 + quaternion["z"]**2))


def pair(value):
    return value["x"], value["y"]


def insert_clip(curves, base, clip):
    for field, key in (
        ("m_PositionCurves", "position"), ("m_ScaleCurves", "scale"),
        ("m_RotationCurves", "rotation"), ("m_EulerCurves", "euler"),
        ("m_FloatCurves", "float"), ("m_PPtrCurves", "sprite"),
    ):
        for entry in clip.get(field, ()):
            path = (*base, *filter(None, entry.get("path", "").split("/")))
            prop = entry.get("attribute", key) if key == "float" else key
            if key == "float" and prop not in ("m_IsActive", "m_alpha", "m_Color.a"):
                continue
            if key == "sprite" and entry.get("attribute") != "m_Sprite":
                continue
            data = entry.get("curve", entry.get("m_Curve"))
            frames = data.get("m_Curve", []) if isinstance(data, dict) else data
            if frames:
                node_curves = curves.setdefault(path, {})
                node_curves.setdefault(prop, Curve(
                    [item["time"] for item in frames], [item["value"] for item in frames],
                    key == "sprite" or prop == "m_IsActive",
                ))


def collect(root):
    nodes, tracks = {}, {}
    for path, components in walk(root):
        if len(path) > 1 and path[1] != "GearPanel":
            continue
        if any(CONTROL.search(part) for part in path[2:]):
            continue
        transform = next((ptr.deref_parse_as_object() for ptr in components
                          if ptr.type.name in ("Transform", "RectTransform")), None)
        if transform is None:
            continue
        position, scale, rotation = transform.m_LocalPosition, transform.m_LocalScale, transform.m_LocalRotation
        obj = transform.m_GameObject.deref_parse_as_object()
        renderers = [ptr.deref_parse_as_object() for ptr in components if ptr.type.name == "SpriteRenderer"]
        nodes[path] = Node((position.x, position.y), (scale.x, scale.y),
                           angle({k: getattr(rotation, k) for k in "xyzw"}), bool(obj.m_IsActive), renderers)
        for ptr in components:
            if ptr.type.name != "Animation":
                continue
            animation = ptr.deref_parse_as_object()
            clips = [ref for ref in animation.m_Animations if ref]
            clip = animation.m_Animation or next(iter(clips), None)
            if clip:
                insert_clip(tracks, path, clip.deref_parse_as_dict())
        if renderers:
            for name, ptr in scripts(components):
                if name != "SpriteAnimator":
                    continue
                data = ptr.deref_parse_as_dict()
                frames, fps = data.get("m_sprites") or [], data.get("m_fps", 0)
                if frames and fps > 0:
                    tracks.setdefault(path, {}).setdefault("sprite", Curve(
                        [i / fps for i in range(len(frames))], frames, True))
    return nodes, tracks


def transform_nodes(nodes, tracks, time):
    world = {}
    for path, node in nodes.items():
        settings = {name: curve.sample(time) for name, curve in tracks.get(path, {}).items()}
        x, y = pair(settings["position"]) if "position" in settings else node.position
        sx, sy = pair(settings["scale"]) if "scale" in settings else node.scale
        if "rotation" in settings:
            rotation = angle(settings["rotation"])
        elif "euler" in settings:
            rotation = math.radians(settings["euler"]["z"])
        else:
            rotation = node.angle
        px, py, psx, psy, pr, parent_active = world.get(path[:-1], (0, 0, 1, 1, 0, True))
        sin, cos = math.sin(pr), math.cos(pr)
        active = parent_active and settings.get("m_IsActive", node.active)
        world[path] = (px + x*psx*cos - y*psy*sin, py + x*psx*sin + y*psy*cos,
                       sx*psx, sy*psy, pr+rotation, active)
        if active and node.renderers and len(path) >= 3:
            yield node.renderers, world[path], settings


def composite(canvas, image, rect, viewport):
    left, top, right, bottom = rect
    vx, _, _, vy = viewport
    x, y = round((left-vx)*DETAIL), round((vy-top)*DETAIL)
    width, height = round((right-left)*DETAIL), round((top-bottom)*DETAIL)
    if width < 1 or height < 1:
        return
    dst_x, dst_y = max(0, x), max(0, y)
    max_x, max_y = min(canvas.width, x+width), min(canvas.height, y+height)
    if max_x <= dst_x or max_y <= dst_y:
        return
    # Resize only the visible portion of an oversized Unity sprite.
    box = ((dst_x-x)*image.width/width, (dst_y-y)*image.height/height,
           (max_x-x)*image.width/width, (max_y-y)*image.height/height)
    tile = image.resize((max_x-dst_x, max_y-dst_y), FILTER, box)
    canvas.alpha_composite(tile, (dst_x, dst_y))


def extract_decorations(root, _modes):
    file = root.deref().assets_file
    nodes, tracks = collect(root)
    longest = max((curve.times[-1] for track in tracks.values() for curve in track.values()
                   if math.isfinite(curve.times[-1])), default=0)

    @cache
    def texture(file_id, path_id, flipx, flipy):
        sprite = dereference(file, {"m_FileID": file_id, "m_PathID": path_id}).deref_parse_as_object()
        image = sprite_image(sprite, 512)
        if flipx:
            image = ImageOps.mirror(image)
        if flipy:
            image = ImageOps.flip(image)
        return sprite, image

    output = {slot: [] for slot in REGIONS}
    frames = max(1, min(40, math.ceil(longest*FPS)))
    for index in range(frames):
        layers = {slot: [] for slot in REGIONS}
        for renderers, (x, y, sx, sy, rotation, _), settings in transform_nodes(nodes, tracks, index/FPS):
            for renderer in renderers:
                if not renderer.m_Enabled or not sx or not sy:
                    continue
                alpha = settings.get("m_alpha", settings.get("m_Color.a", renderer.m_Color.a))
                ref = dereference(file, settings["sprite"]) if "sprite" in settings else renderer.m_Sprite
                if not ref or alpha <= .003:
                    continue
                sprite = ref.deref_parse_as_object()
                base_w = renderer.m_Size.x if renderer.m_DrawMode else sprite.m_Rect.width/sprite.m_PixelsToUnits
                base_h = renderer.m_Size.y if renderer.m_DrawMode else sprite.m_Rect.height/sprite.m_PixelsToUnits
                w, h = abs(base_w*sx), abs(base_h*sy)
                center_x = x + (.5 - sprite.m_Pivot.x) * base_w * sx
                center_y = y + (.5 - sprite.m_Pivot.y) * base_h * sy
                if not all(math.isfinite(v) for v in (center_x, center_y, w, h, rotation, alpha)) or not w or not h:
                    continue
                slots = [slot for slot, (l, b, r, t) in REGIONS.items()
                         if center_x+w/2 > l and center_x-w/2 < r and center_y+h/2 > b and center_y-h/2 < t]
                if not slots:
                    continue
                _, image = texture(ref.m_FileID, ref.m_PathID,
                                   (sx < 0) != bool(renderer.m_FlipX), (sy < 0) != bool(renderer.m_FlipY))
                if abs(rotation) > .001 and w < 1500 and h < 1500:
                    sized = image.resize((max(1, round(w*DETAIL)), max(1, round(h*DETAIL))), FILTER)
                    image = sized.rotate(math.degrees(rotation), FILTER, expand=True)
                    w, h = image.width/DETAIL, image.height/DETAIL
                if alpha < .998:
                    image = image.copy()
                    image.putalpha(image.getchannel("A").point(lambda value: round(value*max(0, alpha))))
                rect = center_x-w/2, center_y+h/2, center_x+w/2, center_y-h/2
                for slot in slots:
                    layers[slot].append((renderer.m_SortingOrder, image, rect))
        for slot, viewport in REGIONS.items():
            l, b, r, t = viewport
            frame = Image.new("RGBA", (round((r-l)*DETAIL), round((t-b)*DETAIL)))
            for _, image, rect in sorted(layers[slot], key=lambda entry: entry[0]):
                composite(frame, image, rect, viewport)
            output[slot].append(frame)

    result = {}
    for slot, frames in output.items():
        boxes = [box for frame in frames if (box := frame.getbbox())]
        if not boxes:
            continue
        if slot != "bottom":
            left = min(box[0] for box in boxes) if slot == "left" else 0
            right = max(box[2] for box in boxes) if slot == "right" else frames[0].width
            frames = [frame.crop((left, 0, right, frame.height)) for frame in frames]
        reference = frames[0].tobytes()
        if all(frame.tobytes() == reference for frame in frames[1:]):
            frames = frames[:1]
        result[slot] = Effect(frames, FPS)
    return result
