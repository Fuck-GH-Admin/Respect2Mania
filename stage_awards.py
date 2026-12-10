"""Sample the original on-gear MAX COMBO and PERFECT PLAY effects."""

from collections import defaultdict
from dataclasses import dataclass, replace
from math import cos, degrees, radians, sin

from converter import scripts, walk
from source_preview import Sprite, SpriteMask, compose, material_additive, read_mask, read_texture, rotation_z, stage_matrices
from unity_curves import VisualTween, read_tween


@dataclass(frozen=True)
class AwardPose:
    parent: tuple
    rotation: float
    tween: VisualTween

    def matrix(self, time):
        x,y,sx,sy,_ = self.tween.pose(time)
        elapsed = min(time*self.tween.speed,self.tween.duration)
        angle = radians(self.tween.value("m_rotationZ",self.rotation,elapsed))
        c,s = cos(angle),sin(angle)
        return compose(self.parent,(c*sx,-s*sy,s*sx,c*sy,x,y))


@dataclass(frozen=True)
class AwardPart:
    sprite: Sprite
    pose: AwardPose
    masks: tuple[tuple[SpriteMask,AwardPose], ...]

    def layer(self, time):
        tween = self.pose.tween
        alpha = tween.opacity(time)
        if not alpha:
            return None
        elapsed = min(time*tween.speed,tween.duration)
        size = {f"m_Size.{axis}":tween.value(f"m_size{axis.upper()}",base,elapsed)
                for axis,base in zip("xy",(self.sprite.width,self.sprite.height))}
        if min(size.values()) <= 1e-3:
            return None
        masks = tuple(mask.place(pose.matrix(time)) for mask,pose in self.masks)
        return replace(self.sprite.layer(self.pose.matrix(time),time,alpha,pose=size),
                       masks=masks,tint=tween.tint(time))


@dataclass(frozen=True)
class StageAward:
    parts: tuple[AwardPart, ...]
    duration: float

    def layers(self, time):
        if not 0 <= time < self.duration:
            return ()
        return tuple(layer for part in self.parts if (layer := part.layer(time)) is not None)


def extract_stage_award(root):
    _,transforms = stage_matrices(root)
    masks = defaultdict(list)
    renderers = []
    duration = 0
    for _,items in walk(root):
        graphics = next((item for item in items if item.type.name in ("SpriteRenderer","SpriteMask")),None)
        if not graphics:
            continue
        graphic = graphics.deref_parse_as_object()
        if not graphic.m_Enabled or not graphic.m_GameObject.deref_parse_as_object().m_IsActive:
            continue
        tr,parent = transforms[graphic.m_GameObject.m_PathID]
        bindings = dict(scripts(items))
        tween_ptr = bindings.get("cvy") or bindings.get("cus")
        is_mask = graphics.type.name == "SpriteMask"
        color = (1,1,1,1) if is_mask else tuple(getattr(graphic.m_Color,axis) for axis in "rgba")
        raw = tween_ptr.deref_parse_as_dict() if tween_ptr else {"m_speed":1,"m_duration":1}
        tween = read_tween(tr,color[3],raw,color[:3])
        if tween_ptr:
            # These prefabs store tween keys on a normalized 0–1 time axis.
            duration = max(duration,tween.duration/tween.speed)
            tween = replace(tween,speed=tween.speed/tween.duration,duration=1)
        pose = AwardPose(parent,degrees(rotation_z(tr.m_LocalRotation)),tween)
        if is_mask:
            helper = bindings.get("SpriteMaskSortingLayerHelper")
            if helper and (mask := read_mask(graphics)):
                for target in helper.deref_parse_as_dict()["m_targetSprites"]:
                    masks[target["m_PathID"]].append((mask,pose))
        elif graphic.m_Sprite:
            texture = read_texture(graphic.m_Sprite,graphic.m_FlipX,graphic.m_FlipY)
            width,height = ((graphic.m_Size.x,graphic.m_Size.y) if graphic.m_DrawMode else
                            (texture.image.width/texture.units,texture.image.height/texture.units))
            sprite = Sprite(texture,graphic.m_SortingOrder,width,height,color[3],(),0,False,
                            material_additive(next(iter(graphic.m_Materials),None)),graphic.m_MaskInteraction,
                            draw_mode=graphic.m_DrawMode)
            renderers.append((graphics.m_PathID,sprite,pose))
    parts = tuple(AwardPart(sprite,pose,tuple(masks[path_id])) for path_id,sprite,pose in renderers
                  if sprite.mask_mode != 1 or masks[path_id])
    return StageAward(parts,duration)
