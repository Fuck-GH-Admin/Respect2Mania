"""Lay out the scoreboard and RATE text from their native Gear font assets."""

from dataclasses import dataclass
from functools import cache

from combo import Glyph, extract_bitmap_glyphs
from converter import dereference, walk
from source_preview import Layer


@dataclass(frozen=True)
class GearText:
    key: str
    glyphs: dict[str, Glyph]
    order: int
    tint: tuple[int, int, int]
    alpha: float
    anchor_x: float
    horizontal: int
    baseline: float
    spacing: float = 0
    label: str = ""

    def layers(self, matrix, values, opacity=1):
        alpha = self.alpha*max(0,min(1,opacity))
        if not alpha:
            return
        text = self.label or values[self.key]
        glyphs = [self.glyphs[char] for char in text if char in self.glyphs]
        if not glyphs:
            return
        width = sum(glyph.advance for glyph in glyphs) + self.spacing*(len(glyphs)-1)
        x = self.anchor_x - self.horizontal*width/2
        for glyph in glyphs:
            yield Layer(self.order,matrix,glyph.image,x+glyph.x,self.baseline+glyph.top,
                        glyph.width,glyph.height,alpha,tint=self.tint)
            x += glyph.advance+self.spacing


def tmp_glyphs(font, file, characters):
    glyph_table = {entry["m_Index"]: entry for entry in font["m_GlyphTable"]}
    atlases = tuple(dereference(file,ref).deref_parse_as_object().image.convert("RGBA")
                    for ref in font["m_AtlasTextures"] if ref["m_PathID"])
    glyphs = {}
    for char in font["m_CharacterTable"]:
        glyph = chr(char["m_Unicode"])
        if glyph not in characters:
            continue
        raw = glyph_table[char["m_GlyphIndex"]]
        atlas = atlases[raw["m_AtlasIndex"]]
        rect = raw["m_GlyphRect"]
        measure = raw["m_Metrics"]
        left,top = rect["m_X"],atlas.height-rect["m_Y"]-rect["m_Height"]
        image = atlas.crop((left,top,left+rect["m_Width"],top+rect["m_Height"]))
        glyphs[glyph] = Glyph(image,measure["m_HorizontalBearingX"],measure["m_HorizontalBearingY"],
                              measure["m_Width"],measure["m_Height"],measure["m_HorizontalAdvance"])
    return glyphs


def extract_gear_text(root, controller, file):
    by_owner = {}
    for _,components in walk(root):
        transform = next((ref for ref in components if ref.type.name in ("Transform","RectTransform")), None)
        if transform:
            by_owner[transform.deref_parse_as_object().m_GameObject.m_PathID] = transform,components

    @cache
    def read_font(ptr, characters):
        font = ptr.deref_parse_as_dict()
        return font["m_FaceInfo"],tmp_glyphs(font,ptr.deref().assets_file,characters)

    def renderer_for(owner):
        transform,refs = by_owner[owner]
        renderer = next(ref.deref_parse_as_object() for ref in refs if ref.type.name=="MeshRenderer")
        return transform.deref_parse_as_object(),renderer

    result = {}
    for key,characters in (("score","0123456789"),("rate","0123456789.%")):
        field = "m_scoreTextPro" if key=="score" else "m_rateGuideTextPro"
        ptr = dereference(file,controller.get(field))
        if not ptr:
            continue
        data = ptr.deref_parse_as_dict()
        if not data["m_Enabled"]:
            continue
        owner = data["m_GameObject"]["m_PathID"]
        tr,renderer = renderer_for(owner)
        font = dereference(ptr.deref().assets_file,data["m_fontAsset"])
        if not font or not renderer.m_Enabled:
            continue
        face,glyphs = read_font(font,characters)
        scale = data["m_fontSize"]/face["m_PointSize"]
        glyphs = {char:Glyph(glyph.image,glyph.x*scale,glyph.top*scale,
                            glyph.width*scale,glyph.height*scale,glyph.advance*scale)
                  for char,glyph in glyphs.items()}
        m = data["m_margin"]
        horizontal = {1:0,2:1,4:2}.get(data["m_HorizontalAlignment"],1)
        left = -tr.m_SizeDelta.x*tr.m_Pivot.x+m["x"]
        right = tr.m_SizeDelta.x*(1-tr.m_Pivot.x)-m["z"]
        bottom = -tr.m_SizeDelta.y*tr.m_Pivot.y+m["w"]
        top = tr.m_SizeDelta.y*(1-tr.m_Pivot.y)-m["y"]
        vertical = data["m_VerticalAlignment"]
        if vertical==256:
            baseline = top-face["m_AscentLine"]*scale
        elif vertical==1024:
            baseline = bottom-face["m_DescentLine"]*scale
        else:
            baseline = (top+bottom-(face["m_AscentLine"]+face["m_DescentLine"])*scale)/2
        color = data["m_fontColor"]
        result[owner] = GearText(key,glyphs,renderer.m_SortingOrder,
                                 tuple(round(255*color[ch]) for ch in "rgb"),color["a"],
                                 left+(right-left)*horizontal/2,horizontal,baseline,
                                 data["m_characterSpacing"]*data["m_fontSize"]*.01)

    guide = dereference(file,controller.get("m_rateGuide"))
    if guide:
        for _,components in walk(guide):
            for ref in components:
                if ref.type.name != "TextMesh":
                    continue
                mesh = ref.deref_parse_as_object()
                if mesh.m_Text.strip().casefold() != "rate" or not mesh.m_Font:
                    continue
                owner = mesh.m_GameObject.m_PathID
                _,renderer = renderer_for(owner)
                color = mesh.m_Color
                glyphs = extract_bitmap_glyphs(mesh,renderer,mesh.m_Text)
                result[owner] = GearText("rate",glyphs,renderer.m_SortingOrder,
                                         tuple(round(255*getattr(color,ch)) for ch in "rgb"),color.a,
                                         0,mesh.m_Anchor%3,0,label=mesh.m_Text)
    return result
