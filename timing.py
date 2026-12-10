"""Decode the shared FAST / SLOW indicator used by Season 21 and later."""

from dataclasses import dataclass, replace
from functools import cache
from math import ceil

from PIL import Image

from converter import dereference, scripts, walk
from source_preview import IDENTITY, WHITE, Layer, Sprite, hud_background_order, material_additive, read_texture, stage_matrices
from unity_curves import VisualTween, read_tween

DEFAULT_TIMING_HEIGHT = 80
TIMING_POSITION_RANGE = (-6,8)
TIMING_POSITION_STEP = 40


@dataclass(frozen=True)
class TimingTier:
    width: float
    count: int
    better_grade: int
    better_count: int
    worse_count: int


@dataclass(frozen=True)
class TimingScale:
    tier: int
    width: float
    spacing: float


def timing_scale(tiers, samples, time, duration):
    tier = better = worse = 0
    old_width = tiers[0].width
    old_spacing = old_width/tiers[0].count
    changed = -duration

    def dimensions(at):
        current = tiers[tier]
        phase = min(1,max(0,(at-changed)/duration))
        return (old_width+(current.width-old_width)*phase,
                old_spacing+(current.width/current.count-old_spacing)*phase)

    for event in samples:
        if event.time > time:
            break
        current = tiers[tier]
        minimum = max(1,100-current.count*10)
        better = better+1 if current.better_count and event.grade >= current.better_grade else 0
        worse = worse+1 if current.worse_count and event.grade <= minimum else 0
        direction = 0
        if current.better_count and better >= current.better_count:
            direction = 1
        elif current.worse_count and worse >= current.worse_count:
            direction = -1
        if direction and 0 <= tier+direction < len(tiers):
            old_width,old_spacing = dimensions(event.time)
            tier += direction
            changed = event.time
            better = worse = 0
    return TimingScale(tier,*dimensions(time))


@dataclass(frozen=True)
class MeterPulse:
    sprite: Sprite
    tween: VisualTween
    duration: float

    def layer(self, age, x, y, tint=None):
        if not 0 <= age < self.duration:
            return None
        px,py,sx,sy,alpha = self.tween.pose(age/self.duration)
        layer = self.sprite.layer((sx,0,0,sy,px+x,py+y),age,alpha)
        return replace(layer,tint=tint) if tint is not None else layer


@dataclass(frozen=True)
class MeterTick:
    index: int
    plain: Layer
    labelled: Layer
    text: Layer


def translate(layer, dx, dy):
    return replace(layer,matrix=(*layer.matrix[:4],layer.matrix[4]+dx,layer.matrix[5]+dy))


@dataclass(frozen=True)
class TimingHud:
    tiers: dict[str, tuple[TimingTier,...]]
    duration: float
    maximum_marks: int
    center: Layer
    area: Layer
    arrows: tuple[Layer,Layer]
    ticks: tuple[MeterTick,...]
    marks: tuple[MeterPulse,MeterPulse]
    fast: MeterPulse
    slow: MeterPulse
    colors: tuple

    def layers(self, samples, time, style, setting, y=DEFAULT_TIMING_HEIGHT):
        if style == "off":
            return ()
        front = not style.endswith("_back")
        style = style.removesuffix("_back")
        tiers = self.tiers[setting]
        scale = timing_scale(tiers,samples,time,self.duration)
        count = tiers[scale.tier].count
        labels = {tier.count for tier in tiers}
        layers = []
        recent = [hit for hit in samples if hit.time <= time and hit.offset is not None][-self.maximum_marks:]
        if style in ("indicator","both"):
            layers.extend((translate(self.center,0,y),
                           translate(replace(self.area,x=-scale.spacing,width=2*scale.spacing),0,y)))
            layers.extend(translate(arrow,sign*(scale.width-160),y) for arrow,sign in zip(self.arrows,(-1,1)))
            for tick in self.ticks:
                distance = abs(tick.index)
                if distance <= count:
                    labelled = distance in labels
                    dx = scale.spacing*tick.index-tick.plain.matrix[4]
                    layers.append(translate(tick.labelled if labelled else tick.plain,dx,y))
                    if labelled:
                        layers.append(translate(tick.text,dx,y))
            for hit in recent:
                perfect = hit.grade == 100
                distance = min(10,(100-hit.grade)//10)
                shade = min(5, distance) if hit.grade > 10 else 6
                tint = None if perfect else self.colors[shade]
                x = min(scale.width,max(-scale.width,hit.offset*scale.spacing))
                if layer := self.marks[0 if perfect else 1].layer(time-hit.time,x,y,tint):
                    layers.append(layer)
        if style in ("text","both"):
            y_shift = 26 if style == "text" else 0
            for direction, text in ((-1,self.fast),(1,self.slow)):
                hit = next((hit for hit in reversed(samples) if hit.grade < 100 and hit.offset
                            and hit.offset*direction > 0 and hit.time <= time),None)
                if hit and (layer := text.layer(time-hit.time,0,y+y_shift)):
                    layers.append(layer)
        if front:
            return layers
        return [replace(layer,order=hud_background_order(layer.order)) for layer in layers]


def extract_timing_hud(root):
    tree = dict(walk(root))
    path = next(iter(tree))
    control = next(ref for name,ref in scripts(tree[path]) if name=="GearRateIndicatorController")
    data = control.deref_parse_as_dict()
    matrices,transforms = stage_matrices(root)
    textures = cache(read_texture)

    def art(*parts):
        entries = tree[(*path,*parts)]
        ref = next(item for item in entries if item.type.name=="SpriteRenderer")
        obj = ref.deref_parse_as_object()
        tex = textures(obj.m_Sprite,bool(obj.m_FlipX),bool(obj.m_FlipY))
        size = (obj.m_Size.x,obj.m_Size.y) if obj.m_DrawMode else (tex.image.width/tex.units,tex.image.height/tex.units)
        tint = tuple(round(255*getattr(obj.m_Color,ch)) for ch in "rgb")
        sprite = Sprite(tex,obj.m_SortingOrder,*size,obj.m_Color.a,(),0,False,
                        material_additive(next(iter(obj.m_Materials),None)),draw_mode=obj.m_DrawMode,tint=tint)
        owner = obj.m_GameObject.m_PathID
        return sprite,matrices[owner],transforms[owner][0],entries

    def static(*parts):
        sprite,matrix,_,_ = art(*parts)
        return sprite.layer(matrix,0)

    def pulse(*parts):
        sprite,matrix,tr,entries = art(*parts)
        ptr = next(ref for name,ref in scripts(entries) if name=="cvy")
        fields = ptr.deref_parse_as_dict()
        duration = fields["m_duration"]/fields["m_speed"]
        tween = read_tween(tr,sprite.alpha,{**fields,"m_duration":1,"m_speed":1})
        tween = replace(tween,x=matrix[4],y=matrix[5])
        return MeterPulse(sprite,tween,duration)

    @cache
    def font(ref):
        data = ref.deref_parse_as_dict()
        local = ref.deref().assets_file
        image = dereference(local,data["m_AtlasTextures"][0]).deref_parse_as_object().image
        atlas = image.getchannel("A") if "A" in image.mode else image.convert("L")
        glyphs = {entry["m_Index"]:entry for entry in data["m_GlyphTable"]}
        symbols = {chr(entry["m_Unicode"]):glyphs[entry["m_GlyphIndex"]] for entry in data["m_CharacterTable"]}
        face = data["m_FaceInfo"]
        return atlas,face,symbols

    def label(parts, line):
        refs = tree[(*path,*parts,"RateNumPro")]
        ptr = next(ref for name,ref in scripts(refs) if name=="TextMeshPro")
        d = ptr.deref_parse_as_dict()
        atlas,face,glyphs = font(dereference(ptr.deref().assets_file,d["m_fontAsset"]))
        text = d["m_text"]
        data = [glyphs[char] for char in text]
        metrics = [item["m_Metrics"] for item in data]
        width = sum(item["m_HorizontalAdvance"] for item in metrics)
        height = face["m_AscentLine"]-face["m_DescentLine"]
        image = Image.new("RGBA",(ceil(width),ceil(height)))
        x = 0
        for item,measure in zip(data,metrics):
            source = item["m_GlyphRect"]
            left,top = source["m_X"],atlas.height-source["m_Y"]-source["m_Height"]
            glyph = atlas.crop((left,top,left+source["m_Width"],top+source["m_Height"]))
            alpha = glyph.point(lambda value: max(0,min(255,4*(value-96))))
            rendered = Image.new("RGBA",glyph.size,WHITE)
            rendered.putalpha(alpha)
            image.alpha_composite(rendered,(round(x+measure["m_HorizontalBearingX"]),
                                            round(face["m_AscentLine"]-measure["m_HorizontalBearingY"])))
            x += measure["m_HorizontalAdvance"]
        size = d["m_fontSize"]/face["m_PointSize"]
        color = d["m_fontColor"]
        tr = next(ref.deref_parse_as_object() for ref in refs if ref.type.name=="RectTransform")
        matrix = (*IDENTITY[:4],line.matrix[4],tr.m_AnchoredPosition.y)
        return Layer(line.order,matrix,image,-width*size/2,height*size/2,width*size,height*size,
                     color["a"],tint=tuple(round(255*color[ch]) for ch in "rgb"))

    ticks = []
    for index,rating in enumerate(("90","80","70","60","50","40","30","20","10","01"),1):
        for side,sign in (("L",-1),("R",1)):
            name = ("Meter","ScaleLines",f"Line {rating}{side}")
            plain = static(*name,"Line")
            line = static(*name,"LineWithLabel")
            ticks.append(MeterTick(index*sign,plain,line,label((*name,"LineWithLabel"),line)))
    tiers = {}
    for setting,key in (("NORMAL","m_scaleLevelUpInfos"),("HARD","m_hardJudgScaleLevelUpInfos"),
                        ("MAX","m_maxJudgScaleLevelUpInfos")):
        tiers[setting] = tuple(TimingTier(row["m_width"],round(row["m_scaleCount"]),
                                          100-10*row["m_levelUpJudgement"],row["m_levelUpCount"],
                                          row["m_levelDownCount"]) for row in data[key])
    return TimingHud(tiers,data["sacleChageDuration"],data["m_markPoolSize"],
                     static("Meter","LineCenter"),static("Meter","ScaleLines","Area100"),
                     (static("Meter","ArrowLeft"),static("Meter","ArrowRight")),tuple(ticks),
                     tuple(pulse("Meter","Pool","GuideMark",name) for name in ("Max","Normal")),
                     pulse("FS","Fast"),pulse("FS","Slow"),
                     tuple(tuple(round(255*color[ch]) for ch in "rgb") for color in data["m_guideColor"]))
