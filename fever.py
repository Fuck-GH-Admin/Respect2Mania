"""Load the shared Steam Fever artwork and its original display curves."""

from dataclasses import dataclass, replace
from functools import cache
from math import ceil

from PIL import Image

from converter import dereference, scripts, walk
from source_preview import (
    HitEffect, Sprite, Texture, compose, hud_background_order, material_additive, read_hit_effect,
    read_texture, shift_layer_y, stage_matrices,
)
from unity_curves import VisualTween, read_tween


FEVER_POSITION_RANGE = (-5, 9)
FEVER_POSITION_STEP = 40
FEVER_SCROLL_SPEEDS = (1.0, 1.3, 1.6, 1.9)


@dataclass(frozen=True)
class FeverPart:
    parent: tuple
    sprite: Sprite
    tween: VisualTween
    palette: tuple[Texture, ...]
    duration: float
    looping: bool

    def layer(self, elapsed, color=0, fraction=1):
        phase = elapsed/self.duration if self.duration else 0
        if self.looping:
            phase %= 1
        x,y,sx,sy,alpha = self.tween.pose(phase)
        if alpha < 1/255 or sx <= 0 or sy <= 0 or fraction <= 0:
            return None
        matrix = compose(self.parent,(sx*fraction,0,0,sy,x,y))
        sprite = replace(self.sprite,texture=self.palette[color]) if self.palette else self.sprite
        return sprite.layer(matrix,elapsed,alpha)


@dataclass(frozen=True)
class FeverHud:
    backing: FeverPart
    fill: FeverPart
    hit: tuple[FeverPart, ...]
    ambient: tuple[FeverPart, ...]
    smoke: tuple[HitEffect, ...]
    fire: tuple[HitEffect, ...]
    energy: HitEffect
    pulse_duration: float

    def layers(self, level=0, elapsed=0, progress=0, *, position=0, display="front"):
        tier = min(5,level)
        if display != "off":
            offset = position*FEVER_POSITION_STEP
            for layer in self.gauge_layers(tier,elapsed,progress):
                if display == "back":
                    layer = replace(layer,order=hud_background_order(layer.order))
                yield shift_layer_y(layer,offset)
        if tier:
            color = max(0,tier-2)
            ambient_time = elapsed*FEVER_SCROLL_SPEEDS[color]
            for part in self.ambient:
                if layer := part.layer(ambient_time,color):
                    yield layer
            for effect in self.smoke:
                if layer := effect.layer(elapsed):
                    yield layer
            if tier >= 4:
                for effect in self.fire:
                    if layer := effect.layer(elapsed):
                        yield layer
            if tier == 5 and display != "off" and (layer := self.energy.layer(elapsed)):
                yield layer

    def gauge_layers(self, tier, elapsed, progress):
        yield self.backing.layer(0)
        if layer := self.fill.layer(0,max(0,tier-1),progress):
            yield layer
        if tier and elapsed < self.pulse_duration:
            for part in self.hit:
                color = tier-1 if len(part.palette) == 5 else tier-2
                if layer := part.layer(elapsed,color):
                    yield layer


def tiled_texture(texture, height):
    tile = texture.image
    target = ceil(height*texture.units)
    if tile.height >= target:
        return texture
    image = Image.new("RGBA",(tile.width,target))
    offset = (target % tile.height)//2 - tile.height
    for y in range(offset,target,tile.height):
        image.paste(tile,(0,y))
    return replace(texture,image=image)


def extract_fever_hud(root):
    matrices,transforms = stage_matrices(root)
    controllers = {name: pointer for _,components in walk(root) for name,pointer in scripts(components)
                   if name in ("SteamGearFeverEffectController","SteamGearFeverGaugeController")}
    effect = controllers["SteamGearFeverEffectController"]
    gauge = controllers["SteamGearFeverGaugeController"]
    effect_data, gauge_data = effect.deref_parse_as_dict(), gauge.deref_parse_as_dict()
    effect_file, gauge_file = effect.deref().assets_file, gauge.deref().assets_file
    textures = cache(read_texture)

    def part(ref, tween=None, palette=()):
        renderer = ref.deref_parse_as_object()
        transform,parent = transforms[renderer.m_GameObject.m_PathID]
        flip = bool(renderer.m_FlipX),bool(renderer.m_FlipY)
        texture = textures(renderer.m_Sprite,*flip)
        width,height = (renderer.m_Size.x,renderer.m_Size.y) if renderer.m_DrawMode else (
            texture.image.width/texture.units,texture.image.height/texture.units)
        variants = tuple(textures(value,*flip) for value in palette)
        if renderer.m_DrawMode == 2 and height > texture.image.height/texture.units:
            texture = tiled_texture(texture,height)
            variants = tuple(tiled_texture(item,height) for item in variants)
        color = renderer.m_Color
        sprite = Sprite(texture,renderer.m_SortingOrder,width,height,color.a,(),0,False,
                        material_additive(next(iter(renderer.m_Materials),None)),
                        tint=tuple(round(255*getattr(color,ch)) for ch in "rgb"))
        duration = tween["m_duration"]/tween["m_speed"] if tween else 0
        fields = {**(tween or {}),"m_duration":1,"m_speed":1}
        return FeverPart(parent,sprite,read_tween(transform,color.a,fields),variants,duration,
                         bool(fields.get("m_isLooping")))

    gauge_palettes = {field: tuple(dereference(gauge_file,value) for value in gauge_data[field])
                      for field in ("m_numSprites","m_ringSprites","m_barSprites")}
    hit_palettes = {gauge_data[field]["m_PathID"]:gauge_palettes[palette] for field,palette in (
        ("m_hitNumSprite","m_numSprites"),("m_hitRingOuterSprite","m_ringSprites"),
        ("m_hitRingInnerSprite","m_ringSprites"),("m_hitBar","m_barSprites"))}
    hit = []
    for value in gauge_data["m_hitTweens"]:
        tween = dereference(gauge_file,value).deref_parse_as_dict()
        renderer = dereference(gauge_file,tween["m_cachedTarget"])
        hit.append(part(renderer,tween,hit_palettes.get(renderer.m_PathID,())))

    effect_palettes = {effect_data[field]["m_PathID"]:tuple(dereference(effect_file,value) for value in effect_data[palette])
                       for field,palette in (("m_gearBgSprite","m_gearBgFeverSprites"),
                                             ("m_gearLeftSideSprite","m_gearSideFeverSprites"),
                                             ("m_gearRightSideSprite","m_gearSideFeverSprites"))}
    ambient = []
    for value in effect_data["m_gearTweens"]:
        tween = dereference(effect_file,value).deref_parse_as_dict()
        renderer = dereference(effect_file,tween["m_cachedTarget"])
        ambient.append(part(renderer,tween,effect_palettes[renderer.m_PathID]))

    backing = next(ref for path,items in walk(root) if path[-2:]==("Fever","BG")
                   for ref in items if ref.type.name=="SpriteRenderer")
    fill = dereference(gauge_file,gauge_data["m_normalBar"])

    def read_effect(field):
        animator = dereference(effect_file,effect_data[field])
        owner,effect = read_hit_effect(animator,textures,material_additive)
        return replace(effect,matrix=matrices[owner])

    smoke = tuple(read_effect(field) for field in ("m_smokeLeftAnim","m_smokeRightAnim"))
    fire = tuple(read_effect(field) for field in ("m_fireLeftAnim","m_fireRightAnim"))
    duration = max(p.duration for p in hit)
    return FeverHud(part(backing),part(fill,palette=gauge_palettes["m_barSprites"]),
                    tuple(hit),tuple(ambient),smoke,fire,read_effect("m_energyAnim"),duration)
