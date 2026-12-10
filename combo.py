"""Read the bitmap digits and tweener curves of the installed DJMAX combo styles."""

from dataclasses import dataclass
from math import ceil

from PIL import Image

from converter import dereference, scripts, walk
from source_preview import IDENTITY, Layer, hud_background_order
from unity_curves import VisualTween, read_tween


COMBO_POSITION_RANGE = (-14, 2)
COMBO_POSITION_STEP = 30
COMBO_DEFAULT_Y = 300
OSU_COMBO_DIGIT_HEIGHT = 40


@dataclass(frozen=True)
class Glyph:
    image: Image.Image
    x: float
    top: float
    width: float
    height: float
    advance: float


@dataclass(frozen=True)
class ComboSkin:
    root_x: float
    root_y: float
    root_scale_x: float
    root_scale_y: float
    duration: float
    speed: float
    label: Glyph
    heading: VisualTween
    digits: dict[str, Glyph]
    number: VisualTween
    label_order: int
    digits_order: int
    heading_rise: float

    @property
    def visible_duration(self):
        return self.duration/self.speed

    def osu_digits(self):
        """Pack the original atlas glyphs on a common baseline with a shared overlap."""
        scale = OSU_COMBO_DIGIT_HEIGHT / max(glyph.height for glyph in self.digits.values())
        left = min(0, *(glyph.x for glyph in self.digits.values()))
        top = max(glyph.top for glyph in self.digits.values())
        bottom = min(glyph.top-glyph.height for glyph in self.digits.values())
        placements = {}
        for char, glyph in self.digits.items():
            x = round((glyph.x-left)*scale)
            y = round((top-glyph.top)*scale)
            right = round((glyph.x-left+glyph.width)*scale)
            height = max(1, round(glyph.height*scale))
            advance = max(1, round(glyph.advance*scale))
            placements[char] = (glyph.image, x, y, max(1, right-x), height, advance)
        overlap = max(0, *(x+width-advance for _,x,_,width,_,advance in placements.values()))
        canvas_height = max(ceil((top-bottom)*scale), *(y+height for _,_,y,_,height,_ in placements.values()))
        images = {}
        for char, (image,x,y,width,height,advance) in placements.items():
            canvas = Image.new("RGBA", (advance+overlap, canvas_height))
            canvas.paste(image.resize((width,height), Image.Resampling.LANCZOS), (x,y))
            images[char] = canvas
        return images, overlap

    def layers(self, count, time, visible_age=None):
        """Yield image, placement, tint and opacity in stage coordinates."""
        if count <= 0 or not 0 <= time*self.speed < self.duration:
            return
        elapsed = time*self.speed
        heading_pose = self.heading.pose(elapsed)
        if visible_age is not None:
            alpha_time = max(elapsed,min(visible_age*self.speed,self.heading_rise))
            heading_pose = (*heading_pose[:4],self.heading.opacity(alpha_time))
        yield self.place(self.label,heading_pose,self.heading.tint(elapsed))
        glyphs = [self.digits[char] for char in str(count)]
        offset = -sum(glyph.advance for glyph in glyphs)/2
        pose = self.number.pose(elapsed)
        tint = self.number.tint(elapsed)
        for glyph in glyphs:
            yield self.place(glyph,pose,tint,offset)
            offset += glyph.advance

    def stage_layers(self, count, time, visible_age=None, *, position=0, display="front"):
        if display == "off":
            return
        offset = COMBO_DEFAULT_Y+position*COMBO_POSITION_STEP-self.root_y
        for index, (image,x,y,width,height,tint,alpha) in enumerate(self.layers(count,time,visible_age)):
            order = self.digits_order if index else self.label_order
            if display == "back":
                order = hud_background_order(order)
            yield Layer(order,IDENTITY,image,x,y+offset,width,height,alpha,tint=tint)

    def place(self, glyph, pose, tint, offset=0):
        x, y, sx, sy, alpha = pose
        return (glyph.image, self.root_x + self.root_scale_x*(x+sx*(offset+glyph.x)),
                self.root_y + self.root_scale_y*(y+sy*glyph.top),
                self.root_scale_x*sx*glyph.width, self.root_scale_y*sy*glyph.height, tint, alpha)


def extract_combo(root, _modes):
    group = None
    bindings = {}
    heading = number = label = digits = None
    label_order = digits_order = 0
    for path, components in walk(root):
        states = {name: ptr for name, ptr in scripts(components)}
        if len(path) == 1:
            ptr = states["GroupTweener"]
            group = ptr.deref_parse_as_dict()
            group_transform = transform(components)
            file = ptr.deref().assets_file
            for ref in group["m_subTweener"]:
                child = dereference(file, ref)
                if child:
                    data = child.deref_parse_as_dict()
                    bindings[data["m_GameObject"]["m_PathID"]] = data
        elif bindings:
            placement = transform(components)
            tween = bindings.get(placement.m_GameObject.m_PathID)
            if tween is None:
                continue
            for ptr in components:
                if ptr.type.name == "SpriteRenderer":
                    renderer = ptr.deref_parse_as_object()
                    label_order = renderer.m_SortingOrder
                    sprite = renderer.m_Sprite.deref_parse_as_object()
                    label = sprite_glyph(sprite)
                    colour = renderer.m_Color
                    heading = read_tween(placement,colour.a,tween,(colour.r,colour.g,colour.b))
                elif ptr.type.name == "TextMesh":
                    mesh = ptr.deref_parse_as_object()
                    renderer = next(item.deref_parse_as_object() for item in components if item.type.name == "MeshRenderer")
                    digits_order = renderer.m_SortingOrder
                    digits = extract_bitmap_glyphs(mesh, renderer, "0123456789")
                    if len(digits) != 10:
                        raise ValueError("连击图集缺少十进制数字。")
                    colour = mesh.m_Color
                    number = read_tween(placement,colour.a,tween,(colour.r,colour.g,colour.b))
    if not (group and number and heading and label and digits):
        raise ValueError("连击预制体缺少标签、数字或动画绑定。")
    fade = heading.curves.get("m_colorA")
    rise = max(fade,key=lambda key:key["value"])["time"]/heading.speed if fade else 0
    return ComboSkin(group_transform.m_LocalPosition.x, group_transform.m_LocalPosition.y,
                     group_transform.m_LocalScale.x, group_transform.m_LocalScale.y,
                     group["m_duration"], group["m_speed"], label, heading, digits, number,label_order,digits_order,rise)


def transform(components):
    return next(ptr.deref_parse_as_object() for ptr in components if ptr.type.name in ("Transform", "RectTransform"))


def sprite_glyph(sprite):
    image = sprite.image.convert("RGBA")
    width, height = round(sprite.m_Rect.width), round(sprite.m_Rect.height)
    atlas = sprite.m_SpriteAtlas.deref_parse_as_object() if sprite.m_SpriteAtlas else None
    rd = next(data for key, data in atlas.m_RenderDataMap if key == sprite.m_RenderDataKey) if atlas else sprite.m_RD
    offset = rd.textureRectOffset
    unit = sprite.m_PixelsToUnits
    x = offset.x - sprite.m_Pivot.x*width
    top = offset.y + image.height - sprite.m_Pivot.y*height
    return Glyph(image, x/unit, top/unit, image.width/unit, image.height/unit, 0)


def extract_bitmap_glyphs(mesh, renderer, characters):
    font = mesh.m_Font.deref_parse_as_dict()
    material = renderer.m_Materials[0].deref_parse_as_object()
    texture_slot = dict(material.m_SavedProperties.m_TexEnvs)["_MainTex"]
    atlas = texture_slot.m_Texture.deref_parse_as_object().image.convert("RGBA")
    scale = mesh.m_CharacterSize * font["m_PixelScale"]
    middle = mesh.m_Anchor in (3,4,5)
    anchor_y = -(font["m_Ascent"] + (font["m_Descent"] if middle else font["m_Ascent"]))/2
    digits = {}
    requested = {ord(char):char for char in characters}
    for character in font["m_CharacterRects"]:
        char = requested.get(character["index"])
        if char is None:
            continue
        uv = character["uv"]
        left = round(uv["x"]*atlas.width)
        top = round((1-uv["y"]-uv["height"])*atlas.height)
        right = round((uv["x"]+uv["width"])*atlas.width)
        bottom = round((1-uv["y"])*atlas.height)
        bitmap = atlas.crop((left, top, right, bottom))
        if character["flipped"]:
            bitmap = bitmap.transpose(Image.Transpose.TRANSVERSE)
        rect = character["vert"]
        digits[char] = Glyph(bitmap, rect["x"]*scale, (rect["y"]+anchor_y)*scale,
                             rect["width"]*scale, abs(rect["height"])*scale,
                             character["advance"]*font["m_Tracking"]*scale)
    return digits
