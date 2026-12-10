"""Read the resume countdown and result intro from the game's NGUI assets."""

from dataclasses import dataclass
from struct import error as StructError, unpack_from
from typing import TYPE_CHECKING

from lz4.block import LZ4BlockError
from PIL import Image
from UnityPy import Environment

from bundle import Archive
from converter import dereference
from key_guide import extract_key_guide
from result_rank import read_result_ranks
from unity_curves import sample

if TYPE_CHECKING:
    from key_guide import KeyGuide
    from result_rank import ResultRanks


@dataclass(frozen=True)
class PauseCountdown:
    sprites: dict[str, Image.Image]
    curves: dict
    duration: float

    def frame(self, time):
        number = None
        for index in (3,2,1):
            name = f"Continue_{index}"
            if sample(self.curves[name,"m_IsActive"],time,step=True):
                size = tuple(sample(self.curves[name,dimension],time) for dimension in ("width","height"))
                number = self.sprites[name.casefold()],size
                break
        ring = sample(self.curves["Continue_ring","fillAmount"],time)
        background = sample(self.curves["Continue_bg","fillAmount"],time)
        return number,ring,background


@dataclass(frozen=True)
class ClearIntro:
    sprites: dict[str, Image.Image]
    curves: dict
    duration: float
    ranks: "ResultRanks | None" = None

    @property
    def has_result_ring(self):
        return {"result_ranking_bg","result_ranking_circle_yellow","result_ranking_circle_purple"} <= self.sprites.keys()

    def frame(self, time):
        title = sample(self.curves["StageClear","fillAmount"],time)
        invert = sample(self.curves["StageClear","mInvert"],time,step=True)
        covers = tuple(tuple(sample(self.curves[name,f"m_{side}FillAmount"],time) for side in ("left","right"))
                       for name in ("StageCover1","StageCover2"))
        return title,invert,covers


@dataclass(frozen=True)
class StageOpening:
    off_background: Image.Image | None
    sprites: dict[str, Image.Image]
    reveal_keys: tuple
    key_guide: "KeyGuide | None" = None

    @property
    def duration(self):
        return self.reveal_keys[-1]["time"] if self.reveal_keys else 0

    def reveal(self, time):
        return max(0,min(1,sample(self.reveal_keys,time))) if self.reveal_keys else 1


def read_atlas(file, material_name, needed, optional=(), *, max_size=None):
    material = next((reader for reader in file.objects.values()
                     if reader.type.name=="Material" and reader.peek_name()==material_name),None)
    if not material:
        return None
    markers = tuple(sprite.encode("utf-8") for sprite in needed)
    for reader in file.objects.values():
        if reader.type.name!="MonoBehaviour" or reader.byte_size<48:
            continue
        raw = reader.get_raw_data()
        if not all(marker in raw for marker in markers):
            continue
        header = reader.parse_as_dict(check_read=False)
        script = dereference(file,header.get("m_Script"))
        if not script or script.deref_parse_as_object().m_ClassName not in ("UIAtlas","NGUIAtlas"):
            continue
        # NGUI serializes one Material pointer followed by its UISpriteData list.
        pos = 32+((len(header["m_Name"].encode("utf-8"))+3)&~3)
        material_file,material_id,count = unpack_from("<iqi",raw,pos)
        if material_file!=0 or material_id!=material.path_id or not 0<count<=(len(raw)-pos-16)//52:
            continue
        texture = dict(material.parse_as_object().m_SavedProperties.m_TexEnvs)["_MainTex"].m_Texture
        atlas = texture.deref_parse_as_object().image.convert("RGBA")
        pos += 16
        sprites = {}
        for _ in range(count):
            length, = unpack_from("<I",raw,pos)
            if length>len(raw)-pos-4:
                return None
            name = raw[pos+4:pos+4+length].decode("utf-8")
            pos += 4+((length+3)&~3)
            x,y,w,h,_,_,_,_,left,right,top,bottom = unpack_from("<12i",raw,pos)
            pos += 48
            if name in needed or name in optional:
                if min(x,y,left,top,right,bottom)<0 or w<=0 or h<=0 or x+w>atlas.width or y+h>atlas.height:
                    return None
                sprite = Image.new("RGBA",(w+left+right,h+top+bottom))
                sprite.alpha_composite(atlas.crop((x,y,x+w,y+h)),(left,top))
                if max_size:
                    sprite.thumbnail((max_size,max_size),Image.Resampling.LANCZOS)
                sprites[name] = sprite
        if needed<=sprites.keys():
            return sprites
    return None


def load_interludes(path):
    try:
        archive = Archive(path)
    except (OSError,ValueError,LZ4BlockError):
        return None,None,None
    try:
        file = next((item for item in archive.attach(Environment()) if item.name=="resources.assets"),None)
        if not file:
            return None,None,None
        return read_interlude(file,pause=True),read_interlude(file,pause=False),read_opening(file)
    except (OSError,ValueError,IndexError,StructError,LZ4BlockError):
        return None,None,None
    finally:
        archive.close()


def read_opening(file):
    try:
        art = next((reader for reader in file.objects.values()
                    if reader.type.name=="Sprite" and reader.peek_name()=="bga_off_bg"),None)
        background = art.parse_as_object().image.convert("RGBA") if art else None
        names = {"result_slide_bg","eyecatch_shine_new","square_2"}
        sprites = read_atlas(file,"Outgame_1",names) or {}
        clip = next((reader for reader in file.objects.values()
                     if reader.type.name=="AnimationClip" and reader.peek_name()=="eyecatch_in"),None)
        curves = clip.parse_as_dict()["m_FloatCurves"] if clip else ()
        keys = next((tuple(track["curve"]["m_Curve"]) for track in curves if track["attribute"]=="fillAmount"),())
        return StageOpening(background,sprites,keys,read_optional(file,extract_key_guide))
    except (OSError,ValueError,KeyError,IndexError,StructError,LZ4BlockError):
        return None


def read_optional(file, extract):
    try:
        return extract(file)
    except (OSError,ValueError,KeyError,IndexError,StopIteration,StructError,LZ4BlockError):
        return None


def read_interlude(file, *, pause):
    clip_name = "PausePopupCountdown" if pause else "StageClearAnim"
    try:
        clip = next((item for item in file.objects.values()
                     if item.type.name=="AnimationClip" and item.peek_name()==clip_name),None)
        if not clip:
            return None
        raw = clip.parse_as_dict()
        curves = {
            (track["path"].rsplit("/",1)[-1],track["attribute"]): track["curve"]["m_Curve"]
            for track in raw["m_FloatCurves"] if track["curve"]["m_Curve"]
        }
        if pause:
            material = "Pause"
            names = {"continue_1","continue_2","continue_3","continue_bg","continue_ring"}
            optional = ()
            needed = {("Continue_ring","fillAmount"),("Continue_bg","fillAmount")}
            needed.update((f"Continue_{i}",field) for i in (1,2,3) for field in ("m_IsActive","width","height"))
        else:
            material = "Outgame_1"
            names = {"stageclear_title","result_001"}
            optional = {"result_ranking_bg","result_ranking_circle_yellow","result_ranking_circle_purple",
                        "result_icn_perfect_shadow"}
            needed = {("StageClear","fillAmount"),("StageClear","mInvert")}
            needed.update((f"StageCover{i}",f"m_{side}FillAmount") for i in (1,2) for side in ("left","right"))
        if not needed<=curves.keys() or not (sprites := read_atlas(file,material,names,optional)):
            return None
        length = max(curves[key][-1]["time"] for key in needed)
        if pause:
            return PauseCountdown(sprites,curves,length)
        return ClearIntro(sprites,curves,length,read_optional(file,read_result_ranks))
    except (OSError,ValueError,KeyError,IndexError,StructError,LZ4BlockError):
        return None
