"""Stage geometry sampled from the installed Unity prefabs."""

from collections import defaultdict
from dataclasses import dataclass, field, replace
from functools import cache
from math import atan2, cos, radians, sin
from random import Random, randrange
from typing import TYPE_CHECKING

from PIL import Image, ImageOps

from converter import DECORATION_SLOTS, NOTE_FIELDS, SIDE_TRACKS, TRACKS, dereference, scripts, walk
from decorations import source_decoration_slot
from gear_health import HP_DAMAGE, HP_FULL, HP_INIT, HP_RECOVER, HealthGauge
from muse_dash import ATTACK, RUN, MuseDash, read_shared_button
from unity_curves import VisualTween, read_tween, sample

if TYPE_CHECKING:
    from background import BackgroundSample
    from countdown import ClearIntro, PauseCountdown, StageOpening
    from fever import FeverHud
    from gear_fog import FogEmitter
    from gear_text import GearText
    from stage_awards import StageAward
    from stage_failure import StageFailure
    from timing import TimingHud


IDENTITY = (1, 0, 0, 1, 0, 0)
STAGE_WIDTH, STAGE_HEIGHT = 1920, 1080
HIT_Y = -214
NOTE_POOL_Y = -216
NOTE_ANIMATION_CYCLES_PER_MEASURE = 2
WHITE = (255,255,255)
SIDE_NOTE_GREEN = (0,255,234)
TRIGGER_TRACKS = (10,11)
TRIGGER_COLOR_SUFFIXES = {"red":"r", "green":"g", "blue":"b", "yellow":"y", "custom":"w"}
# The official 540p HUD preview moves the panel down 120 px at setting -4.
SIDE_PANEL_STEP = 60
JUDGEMENT_POSITION_RANGE = (-2, 12)
JUDGEMENT_POSITION_STEP = 40
ARM_STATES = {"m_btnDefault": "idle", "m_btnPressAnim": "press", "m_keyPressBarAnim": "press"}
JUDGEMENT_RESULTS = ("max",*(f"max{value}" for value in range(90,0,-10)),"max1","break")


def compose(a, b):
    ax, ay, bx, by, x, y = a
    ux, uy, vx, vy, u, v = b
    return (ax*ux+ay*vx, ax*uy+ay*vy, bx*ux+by*vx, bx*uy+by*vy, ax*u+ay*v+x, bx*u+by*v+y)


def rotation_z(value):
    x, y, z, w = (value[axis] if isinstance(value, dict) else getattr(value, axis) for axis in "xyzw")
    return atan2(2*(w*z+x*y), 1-2*(y*y+z*z))


def tiles(src, dst, before, after, units):
    fixed = (before+after)/units
    shrink = min(1, dst/fixed) if fixed else 1
    a, b = round(before), round(src-after)
    c, d = before/units*shrink, dst-after/units*shrink
    if isinstance(dst,int):
        c,d = round(c),round(d)
    return zip((0,a,b),(a,b,src),(0,c,d),(c,d,dst))


def slice_rects(image, width, height, border, units):
    left,bottom,right,top = border
    for x0,x1,u0,u1 in tiles(image.width,width,left,right,units):
        for y0,y1,v0,v1 in tiles(image.height,height,top,bottom,units):
            if u0 < u1 and v0 < v1:
                # Narrow source slices can round to a single shared pixel.
                x1 = min(image.width,max(x0+1,x1))
                y1 = min(image.height,max(y0+1,y1))
                x0,y0 = min(x0,x1-1),min(y0,y1-1)
                yield (x0,y0,x1-x0,y1-y0),(u0,v0,u1-u0,v1-v0)


@dataclass(frozen=True)
class Texture:
    image: Image.Image
    pivot_x: float
    pivot_y: float
    units: float
    border: tuple


@dataclass(frozen=True)
class Layer:
    order: int
    matrix: tuple
    image: Image.Image
    x: float
    top: float
    width: float
    height: float
    alpha: float
    additive: bool = False
    mask_mode: int = 0
    masks: tuple = ()
    slices: tuple | None = None
    tint: tuple[int,int,int] = WHITE
    clip_bottom: float | None = None
    cross_amount: float | None = None
    source_rect: tuple[float,float,float,float] | None = None


def hud_background_order(order):
    return 100+order%100 if order >= 200 else order


def shift_layer_y(layer, offset):
    return replace(layer,matrix=(*layer.matrix[:5],layer.matrix[5]+offset)) if offset else layer


def read_texture(ref, flip_x, flip_y):
    sprite = ref.deref_parse_as_object()
    image = sprite.image.convert("RGBA")
    size = round(sprite.m_Rect.width), round(sprite.m_Rect.height)
    if image.size != size:
        atlas = sprite.m_SpriteAtlas.deref_parse_as_object() if sprite.m_SpriteAtlas else None
        render = next(data for key,data in atlas.m_RenderDataMap if key==sprite.m_RenderDataKey) if atlas else sprite.m_RD
        origin = render.textureRectOffset
        restored = Image.new("RGBA", size)
        restored.alpha_composite(image, (round(origin.x), size[1]-image.height-round(origin.y)))
        image = restored
    x,y = sprite.m_Pivot.x,sprite.m_Pivot.y
    border = sprite.m_Border
    left,bottom,right,top = border.x,border.y,border.z,border.w
    if flip_x:
        image = ImageOps.mirror(image)
        x,left,right = 1-x,right,left
    if flip_y:
        image = ImageOps.flip(image)
        y,bottom,top = 1-y,top,bottom
    return Texture(image, x, y, sprite.m_PixelsToUnits, (left,bottom,right,top))


@dataclass(frozen=True)
class BeatOpacity:
    rate: float
    mode: int
    initial: float

    def sample(self, measure):
        if measure is None:
            return self.initial
        phase = measure * self.rate % 1
        if self.mode == 0:
            return phase
        if self.mode == 1:
            return 1 - phase
        distance = abs(2 * phase - 1)
        return 1 - distance if self.mode == 2 else distance


@dataclass(frozen=True)
class Sprite:
    texture: Texture
    order: int
    width: float
    height: float
    alpha: float
    frames: tuple
    fps: float
    loop: bool
    additive: bool
    mask_mode: int = 0
    tail_minimum: float | None = None
    frame_trigger: tuple[str, int | str] | None = None
    draw_mode: int = 0
    beats_per_measure: float = 0
    frames_automatic: bool = True
    tint: tuple[int,int,int] = WHITE
    palette: dict[str, Texture] | None = None
    speed_digits: tuple[Texture, ...] = ()
    speed_divisor: int = 1
    gear_backdrop: str | None = None
    decoration_slot: str | None = None
    beat_opacity: BeatOpacity | None = None
    health_fill: bool = False
    fog_icon: bool = False

    def layer(self, matrix, time, alpha=None, *, tail_span=None, events=None, pose=None,
              measure=None, note_color=None, height_scale=1, speed_tenths=10, settled=False):
        texture = self.texture
        frame_time = time
        if self.frame_trigger is not None:
            frame_time = (events or {}).get(self.frame_trigger)
        if self.beats_per_measure and self.frames and measure is not None and (
            self.frame_trigger is None or frame_time is None
        ):
            phase = measure*self.beats_per_measure % 1
            texture = self.frames[int(phase*len(self.frames))%len(self.frames)]
            frame_time = None
        elif self.beats_per_measure and self.frame_trigger is None and not self.frames_automatic:
            frame_time = None
        if self.frames and frame_time is not None:
            one_shot = settled and self.frame_trigger is None and not self.loop
            index = len(self.frames)-1 if one_shot else int(max(0,frame_time)*self.fps)
            if self.loop:
                texture = self.frames[index%len(self.frames)]
            elif index < len(self.frames) or not (self.frame_trigger and self.frame_trigger[0] == "judgement"):
                texture = self.frames[min(index,len(self.frames)-1)]
        color = "custom" if isinstance(note_color,tuple) else note_color
        if self.palette and color:
            texture = self.palette.get(color,texture)
        width,height = self.width,self.height
        if self.speed_digits:
            digit = (speed_tenths // self.speed_divisor) % 10
            texture = self.speed_digits[digit]
            if not self.draw_mode:
                width,height = texture.image.width/texture.units,texture.image.height/texture.units
        if pose and self.draw_mode:
            width,height = pose.get("m_Size.x",width),pose.get("m_Size.y",height)
        if self.tail_minimum is not None and tail_span is not None:
            height = max(self.tail_minimum,tail_span)
        height *= height_scale
        slices = (texture.border,texture.units) if self.draw_mode == 1 or self.tail_minimum is not None else None
        tint = self.tint
        if pose:
            tint = tuple(round(255*max(0,min(1,pose.get(f"m_Color.{channel}",base/255))))
                         for channel,base in zip("rgb",tint))
        if isinstance(note_color,tuple):
            tint = tuple(round(channel*value/255) for channel,value in zip(tint,note_color))
        opacity = self.alpha if alpha is None else max(0,min(1,alpha))
        if pose and "material._Alpha" in pose:
            opacity *= max(0,min(1,pose["material._Alpha"]))
        return Layer(self.order,matrix,texture.image,-texture.pivot_x*width,
                     (1-texture.pivot_y)*height,width,height,
                     opacity,self.additive,self.mask_mode,
                     slices=slices,tint=tint,cross_amount=pose.get("cross_amount") if pose else None)


@dataclass(frozen=True)
class SpriteMask:
    texture: Texture
    back: int | None
    front: int | None

    def accepts(self, order):
        return self.back is None or self.back < order <= self.front

    def place(self, matrix):
        t = self.texture
        width,height = t.image.width/t.units,t.image.height/t.units
        return Layer(0,matrix,t.image,-t.pivot_x*width,(1-t.pivot_y)*height,width,height,1)


def masked_layers(layers,masks):
    for layer in layers:
        if layer.mask_mode:
            applied = tuple(mask for spec,mask in masks if spec.accepts(layer.order))
            if layer.mask_mode == 1 and not applied:
                continue
            yield replace(layer,masks=applied)
        else:
            yield layer


def read_mask(ptr):
    data = ptr.deref_parse_as_dict()
    if not data["m_Enabled"] or not (ref := dereference(ptr.deref().assets_file,data["m_Sprite"])):
        return None
    texture = read_texture(ref,False,False)
    alpha = texture.image.getchannel("A").point(lambda value: 255 if value > data["m_MaskAlphaCutoff"]*255 else 0)
    image = Image.new("RGBA",texture.image.size,"white")
    image.putalpha(alpha)
    back,front = (data["m_BackSortingOrder"],data["m_FrontSortingOrder"]) if data["m_IsCustomRangeActive"] else (None,None)
    return SpriteMask(replace(texture,image=image),back,front)


def material_additive(ref):
    material = ref.deref_parse_as_object() if ref else None
    if not material or not material.m_Shader:
        return False
    shader = material.m_Shader.deref_parse_as_object()
    name = getattr(getattr(shader, "m_ParsedForm", None), "m_Name", None) or getattr(shader, "m_Name", "")
    return "Additive" in name or name == "Steam/SteamGearScreen"


@dataclass
class Node:
    path: tuple
    parent: int | None
    x: float
    y: float
    sx: float
    sy: float
    rotation: float
    active: bool
    art: tuple[Sprite, ...]
    masks: tuple[SpriteMask, ...]
    key_state: tuple[int, str] | None = None
    key_channel: int | None = None
    event_gate: tuple[str, int] | None = None
    warning_part: str | None = None
    key_beam: bool = False
    text: "GearText | None" = None
    text_opacity: float = 1

    def matrix(self, pose):
        position, scale = pose.get("position"), pose.get("scale")
        x,y = (position["x"],position["y"]) if position else (self.x,self.y)
        sx,sy = (scale["x"],scale["y"]) if scale else (self.sx,self.sy)
        rotation = rotation_z(pose["rotation"]) if "rotation" in pose else self.rotation
        if "euler" in pose:
            rotation = radians(pose["euler"]["z"])
        c,s = cos(rotation),sin(rotation)
        return sx*c,-sy*s,sx*s,sy*c,x,y


@dataclass(frozen=True)
class Clip:
    tracks: tuple
    duration: float
    loop: bool
    trigger: tuple[str, int | str] | None = None
    channel: int | None = None
    beats_per_measure: float = 0
    automatic: bool = True
    rest_at_end: bool = False
    ping_pong: bool = False
    playback_rate: float = 1

    def apply(self, state, elapsed, *, resting=False):
        elapsed *= self.playback_rate
        time = elapsed%self.duration if self.loop and self.duration else elapsed
        if self.ping_pong and self.duration:
            time = self.duration-abs(elapsed%(2*self.duration)-self.duration)
        for node, name, keys in self.tracks:
            value = sample(keys,time,step=name=="m_IsActive")
            state[node][name] = value
            if name == "m_alpha" and not resting and (self.loop or self.ping_pong or elapsed <= self.duration):
                state[node]["playing_alpha"] = value


@dataclass(frozen=True)
class Scene:
    nodes: tuple[Node, ...]
    clips: tuple[Clip, ...]
    fermion_hits: "FermionHits | None" = None
    muse_dash: MuseDash | None = None
    health_gauge: HealthGauge | None = None
    fog: "FogEmitter | None" = None

    def has_trigger(self, name):
        return any(clip.trigger and clip.trigger[0] == name for clip in self.clips) or any(
            sprite.frame_trigger and sprite.frame_trigger[0] == name
            for node in self.nodes for sprite in node.art
        )

    def layers(self, time=0, pressed=None, held_time=0, origin=IDENTITY, *,
               released=None, release_time=0, fever=None, judgement=None,
               fever_level=None, keys=None, tail_span=None, measure=None,
               side_warnings=None, side_alarm="full", side_panel_position=0, note_color=None,
               key_beam=1, scroll_speed=1.0, hud_values=None, gear_transparency=None, decoration_slots=None,
               key_intervals=(), health_changes=(), fog_time=None, settled=False):
        state = defaultdict(dict)
        if keys is None:
            keys = {}
            if released is not None:
                keys[released] = ("release",release_time)
            if pressed is not None:
                keys[pressed] = ("press",held_time)
        button_clips = {}
        for clip in self.clips:
            if clip.trigger and clip.trigger[0] in ("press","hold","release"):
                phase,track = clip.trigger
                button_clips.setdefault((track,clip.channel),{})[phase] = clip.duration
        events, key_events, releasing = {}, {}, set()
        active_keys = {track for track,(phase,_) in keys.items() if phase == "press"}
        for group,lengths in button_clips.items():
            track,_ = group
            if track not in keys:
                continue
            phase,elapsed = keys[track]
            if phase == "release":
                if elapsed < lengths.get("release",0):
                    key_events[group] = phase,elapsed
                    releasing.add(group)
            else:
                length = lengths.get("press",0)
                if "hold" in lengths and elapsed >= length:
                    key_events[group] = "hold",elapsed-length
                else:
                    key_events[group] = "press",elapsed
        if fever:
            active, elapsed = fever
            events[("fever" if active else "fever_end",0)] = elapsed
            if active and fever_level:
                level, level_age = fever_level
                events["fever_level",level] = level_age
        if judgement:
            result, elapsed = judgement
            events["judgement",0] = elapsed
            events["judgement","max" if result == "max100" else result] = elapsed
        if side_warnings and side_alarm != "off":
            for clip in self.clips:
                if clip.trigger and clip.trigger[0] == "side_warning":
                    elapsed = side_warnings.get(clip.trigger[1])
                    if elapsed is not None and 0 <= elapsed < clip.duration:
                        events[clip.trigger] = elapsed
        fill_width = None
        for clip in self.clips:
            if clip.rest_at_end:
                clip.apply(state,clip.duration,resting=True)
            elif clip.trigger is None:
                if clip.beats_per_measure and measure is not None:
                    phase = measure*clip.beats_per_measure % 1
                    clip.apply(state,phase*clip.duration)
                elif clip.automatic:
                    one_shot = settled and not (clip.loop or clip.ping_pong)
                    clip.apply(state,clip.duration if one_shot else time,resting=one_shot)
        if self.health_gauge:
            fill = self.health_gauge.apply(state,events,time,health_changes)
            fill_width = fill*self.health_gauge.width
        for clip in self.clips:
            if clip.trigger is None:
                continue
            phase,track = clip.trigger
            if (group := key_events.get((track,clip.channel))) is not None and group[0] == phase:
                clip.apply(state,group[1])
                continue
            if (elapsed := events.get(clip.trigger)) is None:
                continue
            if clip.trigger[0] != "judgement" or elapsed <= clip.duration:
                clip.apply(state,elapsed)
        if self.muse_dash:
            self.muse_dash.apply(state,events,time,key_intervals,measure)
        worlds = []
        layers = []
        masks = []
        speed_tenths = round(scroll_speed*10)
        fog = self.fog if fog_time is not None and (decoration_slots is None or None in decoration_slots) else None
        fog_origin = None
        backdrop_opacity = {}
        if gear_transparency is not None:
            transparency = min(1,max(0,gear_transparency))
            backdrop_opacity = {"background":min(1,2*(1-transparency)),"cover":max(0,1-2*transparency)}
        for index,node in enumerate(self.nodes):
            pose = state.get(index,{})
            parent = origin if node.parent is None else worlds[node.parent]
            active = pose.get("m_IsActive",node.active)
            if node.event_gate:
                active = active and node.event_gate in events
            if node.warning_part:
                active = active and side_alarm in ("full",node.warning_part)
            if node.key_state:
                track, arm = node.key_state
                active = ((track in active_keys or (track,node.key_channel) in releasing) and pose.get("m_IsActive",True)
                          if arm == "press" else (track not in active_keys and active))
            matrix = None
            if active and parent is not None and (not node.key_beam or key_beam):
                matrix = compose(parent,node.matrix(pose))
                if node.warning_part == "panel" and side_panel_position:
                    distance = SIDE_PANEL_STEP*side_panel_position
                    matrix = (*matrix[:4],matrix[4]+origin[1]*distance,matrix[5]+origin[3]*distance)
            worlds.append(matrix)
            if matrix is not None:
                if fog and node.path==fog.parent_path:
                    fog_origin = matrix
                masks.extend((mask,mask.place(matrix)) for mask in node.masks)
                for sprite in node.art:
                    if decoration_slots is not None and sprite.decoration_slot not in decoration_slots:
                        continue
                    if sprite.fog_icon and fog_time is None:
                        continue
                    if sprite.health_fill and not fill_width:
                        continue
                    alpha = pose.get("m_alpha")
                    if sprite.beat_opacity is not None:
                        if measure is not None:
                            alpha = pose.get("playing_alpha")
                        if alpha is None:
                            alpha = sprite.beat_opacity.sample(measure)
                    elif alpha is None:
                        alpha = pose.get("m_Color.a")
                    alpha = backdrop_opacity.get(sprite.gear_backdrop,alpha)
                    layer = sprite.layer(matrix,time,alpha,tail_span=tail_span,
                                         events=events,pose=pose,measure=measure,note_color=note_color,
                                         height_scale=key_beam if node.key_beam else 1,speed_tenths=speed_tenths,
                                         settled=settled)
                    if sprite.health_fill:
                        # Continuous tiling at or below one tile uses the leading part of the source sprite.
                        layer = replace(layer,width=fill_width,source_rect=(0,0,fill_width,layer.image.height))
                    if layer.alpha and layer.width > 0 and layer.height > 0:
                        layers.append(layer)
                if hud_values and node.text and (decoration_slots is None or None in decoration_slots):
                    layers.extend(node.text.layers(matrix,hud_values,pose.get("alpha",node.text_opacity)))
        if self.fermion_hits and key_intervals and (decoration_slots is None or None in decoration_slots):
            presses = ((start,track) for track,start,_ in key_intervals)
            layers.extend(self.fermion_hits.layers(time,presses,origin))
        if fog_origin is not None:
            layers.extend(fog.layers(fog_time,fog_origin))
        return list(masked_layers(layers,masks))


def decode_scene(root, omit=(), arms=None, routes=None, tail=None, sprite_routes=None, clip_sets=None,
                 beat_rates=None, event_gates=None, warning_parts=None, moving_note=False, palette=None,
                 beam_roots=(), active_roots=(), speed_fields=None, omit_renderers=(), text_fields=None,
                 gear_backdrop=None, sprite_overrides=None, beat_opacities=None, health_bar=None,
                 fog_icon_renderer=None):
    arms = arms or {}
    routes = routes or {}
    sprite_routes = sprite_routes or {}
    clip_sets = clip_sets or {}
    beat_rates = beat_rates or {}
    beat_opacities = beat_opacities or {}
    event_gates = event_gates or {}
    warning_parts = warning_parts or {}
    speed_fields = speed_fields or {}
    text_fields = text_fields or {}
    gear_backdrop = gear_backdrop or {}
    sprite_overrides = sprite_overrides or {}
    lookup, path_lookup, selected = {}, {}, []
    color_nodes = set()
    text_alpha_nodes = set()
    textures = cache(read_texture)
    blends = cache(material_additive)
    hidden = set(omit)
    tail_id,tail_minimum = tail if tail else (None,None)
    for path, components in walk(root):
        ptr = next((p for p in components if p.type.name in ("Transform","RectTransform")),None)
        if ptr is None:
            continue
        tr = ptr.deref_parse_as_object()
        go = tr.m_GameObject
        parent = lookup.get(tr.m_Father.m_PathID)
        if go.m_PathID in hidden or (selected and parent is None):
            continue
        index = len(selected)
        lookup[ptr.m_PathID] = index
        path_lookup.setdefault(path,index)
        text = text_fields.get(go.m_PathID)
        text_opacity = 1
        animators = {}
        for cls, animator in scripts(components):
            if cls == "SpriteAnimator":
                data = animator.deref_parse_as_dict()
                trigger = sprite_routes.get(animator.m_PathID)
                beat = beat_rates.get(animator.m_PathID,0)
                if (beat or ((data.get("m_playAutomatically") or trigger) and data["m_fps"] > 0)) and data.get("m_sprites"):
                    animators[data["m_targetSprite"]["m_PathID"]] = (animator.deref().assets_file,data,trigger,beat)
            elif cls == "cvq" and animator.deref_parse_as_dict()["m_Enabled"]:
                color_nodes.add(index)
            elif cls == "csx" and text:
                data = animator.deref_parse_as_dict()
                if data["m_Enabled"]:
                    text_alpha_nodes.add(index)
                    text_opacity = data["alpha"]
        beat_opacity = beat_opacities.get(go.m_PathID)
        beat_renderer = None
        if beat_opacity:
            beat_renderer = next((p.m_PathID for p in components if p.type.name == "SpriteRenderer"),None)
        sprites = []
        for p in components:
            if p.type.name != "SpriteRenderer" or p.m_PathID in omit_renderers:
                continue
            renderer = p.deref_parse_as_object()
            ref = sprite_overrides.get(p.m_PathID,renderer.m_Sprite)
            if not ref or not renderer.m_Enabled or renderer.m_SortingLayerID:
                continue
            rgb = tuple(round(255*min(1,max(0,getattr(renderer.m_Color,ch)))) for ch in "rgb")
            flip = bool(renderer.m_FlipX),bool(renderer.m_FlipY)
            texture = textures(ref,*flip)
            width,height = (renderer.m_Size.x,renderer.m_Size.y) if renderer.m_DrawMode else (
                texture.image.width/texture.units,texture.image.height/texture.units)
            minimum = tail_minimum if p.m_PathID == tail_id else None
            frames,fps,loop,trigger,beat,automatic = (),0,False,None,0,True
            if p.m_PathID in animators:
                file,data,trigger,beat = animators[p.m_PathID]
                refs = (dereference(file,ref) for ref in data["m_sprites"])
                frames = tuple(textures(ref,*flip) if ref else texture for ref in refs)
                fps,loop = data["m_fps"],bool(data["m_looping"])
                automatic = bool(data["m_playAutomatically"])
            material = next(iter(renderer.m_Materials),None)
            variants = palette(ref,*flip) if palette else None
            digits,divisor = speed_fields.get(p.m_PathID,((),1))
            digits = tuple(textures(ref,*flip) if ref else texture for ref in digits)
            sprites.append(Sprite(texture,renderer.m_SortingOrder,width,height,renderer.m_Color.a,frames,fps,loop,
                                  blends(material),renderer.m_MaskInteraction,minimum,trigger,renderer.m_DrawMode,
                                  beat,automatic,rgb,variants,digits,divisor,gear_backdrop=gear_backdrop.get(p.m_PathID),
                                  beat_opacity=beat_opacity if p.m_PathID==beat_renderer else None,
                                  health_fill=p.m_PathID==health_bar,fog_icon=p.m_PathID==fog_icon_renderer))
        masks = tuple(mask for p in components if p.type.name == "SpriteMask" and (mask := read_mask(p)))
        arm, channel = arms.get(go.m_PathID,(None,None))
        # The pool assigns the falling object's root Y while the renderer keeps its local offset.
        xy = tr.m_AnchoredPosition if text and ptr.type.name=="RectTransform" else tr.m_LocalPosition
        y = 0 if moving_note and parent is None else xy.y
        active = go.m_PathID in active_roots or bool(go.deref_parse_as_object().m_IsActive)
        node = Node(path,parent,xy.x,y,tr.m_LocalScale.x,tr.m_LocalScale.y,
                    rotation_z(tr.m_LocalRotation),active,tuple(sprites),masks,
                    arm,channel,event_gates.get(go.m_PathID),warning_parts.get(go.m_PathID),
                    go.m_PathID in beam_roots,text,text_opacity)
        selected.append((node,components))
    clips = []
    for node,components in selected:
        for ptr in components:
            if ptr.type.name != "Animation":
                continue
            data = ptr.deref_parse_as_dict()
            route = routes.get(ptr.m_PathID)
            rate = beat_rates.get(ptr.m_PathID,0)
            if data["m_Enabled"] and ptr.m_PathID in clip_sets:
                for raw,trigger in clip_sets[ptr.m_PathID]:
                    if clip := decode_clip(raw,node.path,path_lookup,trigger,color_nodes=color_nodes,
                                           text_alpha_nodes=text_alpha_nodes):
                        clips.append(clip)
                continue
            if not data["m_Enabled"] or not (data["m_PlayAutomatically"] or route is not None or rate):
                continue
            for raw,trigger in animation_sources(ptr.deref().assets_file,data,route,bool(rate)):
                if clip := decode_clip(raw,node.path,path_lookup,trigger,ptr.m_PathID,color_nodes=color_nodes,
                                       text_alpha_nodes=text_alpha_nodes):
                    clips.append(replace(clip,beats_per_measure=rate,automatic=data["m_PlayAutomatically"]))
    return Scene(tuple(node for node,_ in selected),tuple(clips))


def animation_sources(file,data,route,allow_first=False):
    default = dereference(file,data["m_Animation"])
    if route is None or route[0] != "press":
        if not default and (route or allow_first) and data["m_Animations"]:
            default = dereference(file,data["m_Animations"][0])
        if default:
            yield default.deref_parse_as_dict(),route
        return
    clips = {}
    track = route[1]
    for value in data["m_Animations"]:
        if not (ref := dereference(file,value)):
            continue
        raw = ref.deref_parse_as_dict()
        name = raw["m_Name"].casefold()
        if name.endswith(("intro","in")):
            clips.setdefault("press",raw)
        elif name.endswith(("outro","out")):
            clips.setdefault("release",raw)
        elif name.endswith("loop"):
            clips.setdefault("hold",raw)
    if "press" not in clips and default:
        clips["press"] = default.deref_parse_as_dict()
    for state,raw in clips.items():
        yield raw,(state,track)


def decode_clip(data, root, nodes, trigger, channel=None, *, color_nodes=(), text_alpha_nodes=()):
    tracks = []
    for field,name in (("m_PositionCurves","position"),("m_ScaleCurves","scale"),
                       ("m_RotationCurves","rotation"),("m_EulerCurves","euler"),("m_FloatCurves","float")):
        for track in data.get(field,()):
            prop = track.get("attribute",name)
            path = root+tuple(filter(None,track["path"].split("/")))
            index = nodes.get(path)
            if index is None:
                continue
            if prop.startswith("m_color."):
                # cvq writes its animated colour to the attached renderer. Some
                # old clips retain the binding after that component was removed.
                if index not in color_nodes:
                    continue
                prop = prop.replace("m_color.","m_Color.",1)
            if prop=="alpha" and index not in text_alpha_nodes:
                continue
            if prop not in ("position","scale","rotation","euler","m_IsActive","m_alpha","alpha",
                            "m_Color.r","m_Color.g","m_Color.b","m_Color.a","m_Size.x","m_Size.y",
                            "material._Alpha","cross_amount"):
                continue
            keys = track.get("curve",track.get("m_Curve"))["m_Curve"]
            if keys:
                tracks.append((index,prop,keys))
    if tracks:
        loop = data.get("m_WrapMode")==2 or (trigger and trigger[0]=="hold")
        return Clip(tuple(tracks),max(keys[-1]["time"] for _,_,keys in tracks),bool(loop),trigger,channel,
                    rest_at_end=trigger==HP_INIT,ping_pong=not loop and data.get("m_WrapMode")==4)


def gear_speed_fields(controller,file):
    result = {}

    @cache
    def sprites_by_name(asset_file):
        entries = defaultdict(list)
        for obj in asset_file.objects.values():
            if obj.type.name=="Sprite" and (name := obj.peek_name()) and name.startswith("effect_speed_"):
                entries[name].append(obj)
        return entries

    def texture_sheet(sprite):
        return sprite.m_SpriteAtlas or sprite.m_RD.texture

    for field,prefix,divisor in (("m_speedIcon","effect_speed_",10),("m_speedIconD","effect_speed_p_",1)):
        if not (renderer := dereference(file,controller.get(field))):
            continue
        if not (sprite := renderer.deref_parse_as_object().m_Sprite):
            continue
        local = sprite.deref().assets_file
        candidates = sprites_by_name(local)
        sheet = texture_sheet(sprite.deref_parse_as_object())
        digits = []
        for digit in range(10):
            variant = next((obj for obj in candidates[f"{prefix}{digit}"]
                            if texture_sheet(obj.parse_as_object())==sheet),None)
            digits.append(dereference(local,{"m_FileID":0,"m_PathID":variant.path_id}) if variant else None)
        if any(digits):
            result[renderer.m_PathID] = tuple(digits),divisor
    return result


def assign_decoration_slots(scene):
    matrices = []
    controls = []
    nodes = []
    for node in scene.nodes:
        parent = node.parent
        matrix = compose(IDENTITY if parent is None else matrices[parent],node.matrix({}))
        is_control = bool(node.key_state or node.key_beam or node.event_gate or node.text
                          or (parent is not None and controls[parent]))
        matrices.append(matrix)
        controls.append(is_control)
        art = []
        for sprite in node.art:
            if is_control or sprite.gear_backdrop or sprite.speed_digits or sprite.fog_icon:
                art.append(sprite)
                continue
            a,b,c,d,x,y = matrix
            pivot_x,pivot_y = sprite.texture.pivot_x,sprite.texture.pivot_y
            u,v = (.5-pivot_x)*sprite.width,(.5-pivot_y)*sprite.height
            cx,cy = a*u+b*v+x,c*u+d*v+y
            half_width = (abs(a)*sprite.width+abs(b)*sprite.height)/2
            half_height = (abs(c)*sprite.width+abs(d)*sprite.height)/2
            bounds = (cx-half_width,cy-half_height,cx+half_width,cy+half_height)
            slot = source_decoration_slot(node.path,bounds)
            art.append(replace(sprite,decoration_slot=slot) if slot else sprite)
        nodes.append(replace(node,art=tuple(art)))
    return replace(scene,nodes=tuple(nodes))


def muse_dash_bindings(root, button_rows, sprite_routes):
    paths, controllers = {},[]
    for path,components in walk(root):
        for component in components:
            if component.type.name == "Transform":
                owner = component.deref_parse_as_object().m_GameObject.m_PathID
                paths[owner] = path
        controllers.extend((path,ptr) for name,ptr in scripts(components) if name=="SteamGearMDashFxFunction")
    if not controllers:
        return None
    animation, = {ref for _,ref in button_rows}
    button_path = paths[animation.deref_parse_as_object().m_GameObject.m_PathID]
    button = read_shared_button(animation,{"/".join(path[len(button_path):]) for path,_ in controllers},
                                tuple(track for track,_ in button_rows))
    characters = []
    for _,ptr in controllers:
        data = ptr.deref_parse_as_dict()
        file = ptr.deref().assets_file
        render_paths = []
        for index,ref in enumerate((data["m_spriteAnimDefault"],*data["m_spriteAnimators"])):
            sprite_animation = dereference(file,ref)
            source = sprite_animation.deref_parse_as_dict()
            render_paths.append(paths[source["m_GameObject"]["m_PathID"]])
            sprite_routes[sprite_animation.m_PathID] = ATTACK if index else RUN
        characters.append(tuple(render_paths))
    return button,tuple(characters)


def bind_muse_dash(scene, bindings):
    button,paths = bindings
    indices = {node.path:index for index,node in enumerate(scene.nodes)}
    characters = tuple(tuple(indices[path] for path in poses) for poses in paths if poses[0] in indices)
    nodes = list(scene.nodes)
    for run,*attacks in characters:
        slot = nodes[run].art[0].decoration_slot
        for index in attacks:
            node = nodes[index]
            nodes[index] = replace(node,art=tuple(replace(sprite,decoration_slot=slot) for sprite in node.art))
    return replace(scene,nodes=tuple(nodes),muse_dash=MuseDash(button,characters,randrange(2**31)))


def select_object_variant(objects, chosen, enabled):
    enabled.update((ref["m_PathID"],index==chosen) for index,ref in enumerate(objects) if ref["m_PathID"])


def select_gear_objects(controller, enabled, choose=randrange):
    data = controller.deref_parse_as_dict()
    if data["m_Enabled"]:
        for field in ("m_leftObjects","m_rightObjects"):
            objects = data[field]
            if objects:
                select_object_variant(objects,choose(len(objects)),enabled)


def select_frontline_objects(controller, enabled, choose=randrange):
    data = controller.deref_parse_as_dict()
    if not data["m_Enabled"]:
        return
    left,right = data["m_normalLeftObjects"],data["m_normalRightObjects"]
    damaged_left,damaged_right = data["m_damagedLeftObjects"],data["m_damagedRightObjects"]
    damaged = False
    if damaged_left and damaged_right:
        damaged = choose(10_000)>5000
        chosen = choose(len(damaged_left))
    else:
        chosen = choose(min(len(left),len(right)))
    select_object_variant(data["m_badgeObjects"],chosen,enabled)
    for group in (left,right):
        select_object_variant(group,chosen if not damaged else None,enabled)
    for group in (damaged_left,damaged_right):
        select_object_variant(group,chosen if damaged else None,enabled)


def song_sprite_overrides(controller, song_id, choose=randrange):
    data = controller.deref_parse_as_dict()
    rows = data["m_spriteInfos"]
    if not data["m_Enabled"] or not rows:
        return {}
    row = next((row for row in rows if row["m_songID"]==song_id),None)
    if row is None:
        row = rows[choose(len(rows))]
    file = controller.deref().assets_file
    return {target["m_PathID"]:dereference(file,ref) for target,ref in zip(data["m_targetRenderers"],row["m_sprites"])
            if target["m_PathID"]}


def transform_path(transform):
    path = []
    while transform:
        node = transform.deref_parse_as_object()
        path.append(node.m_GameObject.deref_parse_as_object().m_Name)
        transform = node.m_Father
    return tuple(reversed(path))


def transform_of(component):
    return next(row.component for row in component.m_GameObject.deref_parse_as_object().m_Component
                if row.component.type.name=="Transform")


@dataclass(frozen=True)
class HealthBinding:
    bar_id: int
    width: float
    minimum: float
    maximum: float
    curve: tuple
    thumb_path: tuple
    full_path: tuple
    origin: tuple[float,float]


def read_health_bar(pointer, data=None):
    file = pointer.deref().assets_file
    if data is None:
        data = pointer.deref_parse_as_dict()
    if not data["m_Enabled"] or not (progress := dereference(file,data["m_spriteProgressBar"])):
        return None
    return dereference(progress.deref().assets_file,progress.deref_parse_as_dict()["m_spriteBar"])


def read_gear_health(pointer, clip_sets):
    file = pointer.deref().assets_file
    data = pointer.deref_parse_as_dict()
    if not (bar := read_health_bar(pointer, data)):
        return None
    renderer = bar.deref_parse_as_object()
    size = renderer.m_Sprite.deref_parse_as_object().m_Rect
    origin = transform_of(renderer).deref_parse_as_object().m_LocalPosition
    thumb = transform_path(dereference(file,data["m_thumbTransform"]))
    full = ()
    for field,trigger in (("m_thumbAnimation",HP_RECOVER),("m_fullAnimation",HP_FULL),("m_hitAnimation",HP_DAMAGE)):
        if animation := dereference(file,data[field]):
            if trigger == HP_FULL:
                full = transform_path(transform_of(animation.deref_parse_as_object()))
            local = animation.deref().assets_file
            raws = (dereference(local,ref).deref_parse_as_dict() for ref in animation.deref_parse_as_dict()["m_Animations"]
                    if ref["m_PathID"])
            clip_sets[animation.m_PathID] = [(raw,HP_INIT if raw["m_Name"].casefold().endswith("init") else trigger)
                                             for raw in raws]
    tween = dereference(file,data["m_spriteProgressTween"]).deref_parse_as_dict()
    limits = data["m_range"]
    return HealthBinding(bar.m_PathID,size.width,limits["minValue"],limits["maxValue"],
                         tuple(tween["m_curve"]["m_Curve"]),thumb,full,(origin.x,origin.y))


def bind_gear_health(scene, source):
    indices = {node.path:index for index,node in enumerate(scene.nodes)}
    feedback = {clip.trigger:clip.duration for clip in scene.clips if clip.trigger in (HP_RECOVER,HP_DAMAGE)}
    gauge = HealthGauge(source.width,source.minimum,source.maximum,source.curve,
                        indices.get(source.thumb_path),indices.get(source.full_path),source.origin,feedback)
    return replace(scene,health_gauge=gauge)


def extract_source_gear(root,modes,*,song_id=None,portrait_choice=None):
    from gear_fog import extract_fog, fog_icon
    from gear_text import extract_gear_text

    mode, = modes
    choose = randrange if portrait_choice is None else Random(portrait_choice).randrange
    root_path, components = next(walk(root))
    controllers = {name:ptr for name,ptr in scripts(components)}
    controller = controllers["SteamGearButtonsController"].deref_parse_as_dict()
    omit, arms, clips, sprite_routes, clip_sets = set(),{},{},{},{}
    beat_rates = {}
    beat_opacities = {}
    event_gates = {}
    warning_parts = {}
    beam_roots = set()
    active_roots = set()
    file = root.deref().assets_file
    gear = controllers["SteamGearControllerV2"].deref_parse_as_dict()
    backdrop = {gear[field]["m_PathID"]:role for field,role in (("m_backgroundSprite","background"),
                                                            ("m_backgroundCover","cover"))
                if field in gear and gear[field]["m_PathID"]}
    health = read_gear_health(pointer,clip_sets) if (pointer := dereference(file,gear.get("m_hp"))) else None
    speed_fields = gear_speed_fields(gear,file)
    inactive_effectors = {gear[field]["m_PathID"] for field in ("m_faderIcon","m_chaosIcon","m_mixupIcon")
                          if gear.get(field) and gear[field]["m_PathID"]}
    fog = extract_fog(file,gear)
    fog_renderer = None
    if fog and (renderer := dereference(file,gear.get("m_faderIcon"))) and (icon := fog_icon(renderer)):
        fog_renderer = renderer.m_PathID
        inactive_effectors.discard(fog_renderer)
    for row in controller["m_buttonRoots"]:
        if ref := dereference(file,row["m_root"]):
            obj = ref.deref_parse_as_object()
            owner = obj.m_GameObject.m_PathID if ref.type.name in ("Transform","RectTransform") else ref.m_PathID
            (active_roots if row["m_keyMode"]==mode else omit).add(owner)
    if portraits := controllers.get("SteamGearFirsttKissExFunction"):
        data = portraits.deref_parse_as_dict()
        if data["m_Enabled"]:
            local = portraits.deref().assets_file
            for field in ("m_leftRenderers","m_rightRenderers"):
                # Start selects one portrait per side from buckets of 30, 30, 30 and 10.
                chosen = randrange(100)//30 if portrait_choice is None else portrait_choice
                for index,value in enumerate(data[field]):
                    if renderer := dereference(local,value):
                        owner = renderer.deref_parse_as_object().m_GameObject.m_PathID
                        (active_roots if index == chosen else omit).add(owner)
    fermion_hits = None
    if binding := controllers.get("SteamGearFermionExFunction"):
        fermion_hits,hidden = extract_fermion_hits(root,binding,mode)
        omit.update(hidden)
    button_rows = []
    for row in controller["m_trackButtons"]:
        if row["m_keyMode"] != mode:
            continue
        for field,state in ARM_STATES.items():
            if ref := dereference(file,row.get(field)):
                key = row["m_trackId"]
                obj = ref.deref_parse_as_object()
                animation = ref.m_PathID if state == "press" and ref.type.name == "Animation" else None
                owner = obj.m_GameObject.m_PathID if ref.type.name != "GameObject" else ref.m_PathID
                arms[owner] = (key,state),animation
                if field == "m_keyPressBarAnim":
                    beam_roots.add(owner)
                if animation is not None:
                    clips[animation] = "press",key
                    if field == "m_btnPressAnim":
                        button_rows.append((key,ref))
    if fever := controllers.get("SteamGearFeverSensingController"):
        data = fever.deref_parse_as_dict()
        local = fever.deref().assets_file
        for field,state in (("m_anim","fever"),("m_stopAnim","fever_end")):
            for value in data.get(field,()):
                if ref := dereference(local,value):
                    clips[ref.m_PathID] = state,0
        for value in data.get("m_spriteAnimators",()):
            if ref := dereference(local,value):
                sprite_routes[ref.m_PathID] = "fever",0
        for row in data.get("m_levelAnimSets",()):
            if ref := dereference(local,row["m_anim"]):
                clip_sets[ref.m_PathID] = [
                    (clip.deref_parse_as_dict(),("fever_level",value["m_feverLevel"]))
                    for value in row["m_sets"] if (clip := dereference(local,value["m_clip"]))
                ]
    if rhythm := controllers.get("SteamGearBeatSensingContoller"):
        data = rhythm.deref_parse_as_dict()
        local = rhythm.deref().assets_file
        for field,key in (("m_animations","Anim"),("m_spriteAnims","SpriteAnim")):
            for value in data.get(field,()):
                if value["BeatPerMeasure"] > 0 and (ref := dereference(local,value[key])):
                    beat_rates[ref.m_PathID] = value["BeatPerMeasure"]
        for value in data.get("m_animatedAlpha",()):
            rate,mode_id = value["BeatPerMeasure"],value["PlayMode"]
            if rate > 0 and mode_id in range(4) and (ref := dereference(local,value["SpriteRendererAnimatedAlpha"])):
                alpha = ref.deref_parse_as_dict()
                if alpha["m_Enabled"]:
                    beat_opacities[alpha["m_GameObject"]["m_PathID"]] = BeatOpacity(rate,mode_id,alpha["m_alpha"])
    if judgement := controllers.get("SteamGearJudgSensingController"):
        data = judgement.deref_parse_as_dict()
        local = judgement.deref().assets_file
        for value in data.get("m_animations",()):
            if ref := dereference(local,value):
                clips[ref.m_PathID] = "judgement",0
        for field,key,routes in (("m_typeAnims","Anim",clips),("m_typeSpriteAnims","SpriteAnim",sprite_routes)):
            for value in data.get(field,()):
                if ref := dereference(local,value[key]):
                    routes[ref.m_PathID] = "judgement",JUDGEMENT_RESULTS[value["Judg"]]
        for row in data.get("m_typeAnimSets",()):
            if ref := dereference(local,row["Anim"]):
                clip_sets[ref.m_PathID] = [
                    (clip.deref_parse_as_dict(),("judgement",JUDGEMENT_RESULTS[value["Judg"]]))
                    for value in row["Sets"] if (clip := dereference(local,value["Clip"]))
                ]
    guide_names = dict(zip(("AnalogGuideL","AnalogGuideR"),SIDE_TRACKS))
    selected_objects = {}
    sprite_overrides = {}
    for path, components in walk(root):
        attached_scripts = tuple(scripts(components))
        for name,ptr in attached_scripts:
            if name == "ys":
                select_gear_objects(ptr,selected_objects,choose)
            elif name == "SteamGirlsFrontierFxFunction":
                select_frontline_objects(ptr,selected_objects,choose)
            elif name == "SteamGearSongDetectSpriteRenderer":
                sprite_overrides.update(song_sprite_overrides(ptr,song_id,choose))
        if path[1:3] != ("FgPanel","AnalogGuide") or len(path) < 4 or path[3] not in guide_names:
            continue
        trigger = ("side_warning",guide_names[path[3]])
        for ptr in components:
            if ptr.type.name in ("Transform","RectTransform"):
                owner = ptr.deref_parse_as_object().m_GameObject.m_PathID
                if len(path) == 4:
                    event_gates[owner] = trigger
                elif len(path) == 5:
                    warning_parts[owner] = "light" if path[-1] == "bg_glow" else "panel"
            elif ptr.type.name == "Animation":
                clips[ptr.m_PathID] = trigger
        for name, ptr in attached_scripts:
            if name == "SpriteAnimator":
                sprite_routes[ptr.m_PathID] = trigger
    for owner,enabled in selected_objects.items():
        if enabled:
            active_roots.add(owner)
        else:
            active_roots.discard(owner)
            omit.add(owner)
    omit.difference_update(active_roots)
    muse_dash = muse_dash_bindings(root,button_rows,sprite_routes) if root_path==("GearMusedash",) else None
    if fog_renderer is not None:
        sprite_overrides[fog_renderer] = icon
    scene = decode_scene(root,omit,arms,clips,sprite_routes=sprite_routes,clip_sets=clip_sets,
                         beat_rates=beat_rates,event_gates=event_gates,warning_parts=warning_parts,
                         beam_roots=beam_roots,active_roots=active_roots,speed_fields=speed_fields,
                         omit_renderers=inactive_effectors,text_fields=extract_gear_text(root,gear,file),
                         gear_backdrop=backdrop,
                         beat_opacities=beat_opacities,sprite_overrides=sprite_overrides,
                         health_bar=health.bar_id if health else None,fog_icon_renderer=fog_renderer)
    if scene.nodes[0].path == ("GearVex2",):
        # The gameplay scene starts with the mini logo. The prefab still has
        # the enlarged Fever logo layers active before the first clip sample.
        scene = replace(scene,clips=tuple(replace(clip,rest_at_end=True)
                                         if clip.trigger==("fever",0) and not clip.loop else clip
                                         for clip in scene.clips))
    scene = assign_decoration_slots(replace(scene,fermion_hits=fermion_hits,fog=fog))
    if health:
        scene = bind_gear_health(scene,health)
    return bind_muse_dash(scene,muse_dash) if muse_dash else scene


@dataclass(frozen=True)
class SourceNote:
    track: int
    tap: Scene
    hold: Scene | None
    clip_bottom: float


def extract_source_notes(root,modes):
    mode, = modes
    _,root_components = next(walk(root))
    pool = next(ptr.deref_parse_as_dict() for name,ptr in scripts(root_components) if name=="SteamNotePoolV2")
    lower_edge = pool["m_noteRange"]["m_end"]
    source = next(ptr.deref_parse_as_dict() for _,components in walk(root)
                  for name,ptr in scripts(components) if name=="SteamNoteSource")
    keys = source[NOTE_FIELDS[min(mode,6)]]+source["m_lrSource"]
    rows = {row["TrackIndex"]: row for row in keys}
    file = root.deref().assets_file
    measure_line = None
    if line_pool := dereference(file,pool["m_measureLines"]):
        refs = line_pool.deref_parse_as_dict()["m_measureLines"]
        if refs:
            line = dereference(line_pool.deref().assets_file,refs[0])
            measure_line = decode_scene(line.deref_parse_as_object().m_GameObject,moving_note=True)

    @cache
    def trigger_sprites(file):
        return {name.casefold(): reader.path_id for reader in file.objects.values()
                if reader.type.name == "Sprite" and (name := reader.peek_name())}

    @cache
    def trigger_palette(ref, flip_x, flip_y):
        asset = ref.deref()
        name = asset.peek_name().casefold()
        if not name.startswith(("note_l1_","note_r1_")):
            return None
        prefix, _, _ = name.rpartition("_")
        sprites = trigger_sprites(asset.assets_file)
        return {
            color: read_texture(dereference(asset.assets_file,{"m_FileID":0,"m_PathID":sprites[variant]}),
                                flip_x,flip_y)
            for color,suffix in TRIGGER_COLOR_SUFFIXES.items() if (variant := f"{prefix}_{suffix}") in sprites
        }

    result = []

    def note_frame_rates(controller, data, fields):
        local = controller.deref().assets_file
        return {animator.m_PathID: NOTE_ANIMATION_CYCLES_PER_MEASURE for field in fields
                if (animator := dereference(local,data.get(field)))}

    for track in (*TRACKS[mode],*SIDE_TRACKS):
        if row := rows.get(track):
            tap = dereference(file,row["TrackSingleNoteSource"])
            hold = dereference(file,row["TrackLongNoteSource"])
            if tap:
                palette = trigger_palette if track in TRIGGER_TRACKS else None
                tap_data = tap.deref_parse_as_dict()
                tap_beats = note_frame_rates(tap,tap_data,("m_spriteAnimator",))
                tap_scene = decode_scene(tap.deref_parse_as_object().m_GameObject,moving_note=True,
                                         palette=palette,beat_rates=tap_beats)
                hold_scene = None
                if hold:
                    data = hold.deref_parse_as_dict()
                    tail = (data["m_tail"]["m_PathID"],data["m_tailMinSize"])
                    hold_beats = note_frame_rates(hold,data,("m_headSpriteAnimator","m_tailSpriteAnimator"))
                    hold_scene = decode_scene(hold.deref_parse_as_object().m_GameObject,tail=tail,
                                              moving_note=True,palette=palette,beat_rates=hold_beats)
                result.append(SourceNote(track,tap_scene,hold_scene,lower_edge))
    return tuple(result),measure_line


def sprite_leaf(transform):
    return (transform.m_LocalScale.x,0,0,transform.m_LocalScale.y,
            transform.m_LocalPosition.x,transform.m_LocalPosition.y)


@dataclass(frozen=True)
class JudgementPart:
    root: tuple
    sprite: Sprite
    animation: VisualTween

    def layer(self, time):
        if not 0 <= time*self.animation.speed < self.animation.duration:
            return None
        x,y,sx,sy,alpha = self.animation.pose(time)
        layer = self.sprite.layer(compose(self.root,(sx,0,0,sy,x,y)),time,alpha)
        return replace(layer,tint=self.animation.tint(time))


@dataclass(frozen=True)
class Judgement:
    parts: tuple[JudgementPart, ...]
    masks: tuple
    speed: float
    duration: float

    def layers(self,time,*,position=0,display="front"):
        elapsed = time*self.speed
        if display == "off" or not 0 <= elapsed < self.duration:
            return ()
        offset = position*JUDGEMENT_POSITION_STEP
        masks = []
        for mask,shape,orders in self.masks:
            if orders:
                if display == "back":
                    orders = tuple(map(hud_background_order,orders))
                mask = replace(mask,back=min(orders)-1,front=max(orders))
            masks.append((mask,shift_layer_y(shape,offset)))
        layers = []
        for part in self.parts:
            if (layer := part.layer(elapsed)) is not None and layer.alpha:
                if display == "back":
                    layer = replace(layer,order=hud_background_order(layer.order))
                layers.append(shift_layer_y(layer,offset))
        return tuple(masked_layers(layers,masks))


def tween_leaves(pointer, depth=0):
    if depth >= 10:
        raise ValueError("判定动画的组引用过深。")
    tween = pointer.deref_parse_as_dict()
    file = pointer.deref().assets_file
    if "m_subTweener" in tween:
        for value in tween["m_subTweener"]:
            if ref := dereference(file,value):
                for child,scale in tween_leaves(ref,depth+1):
                    yield child,scale*tween["m_speed"]
    else:
        yield pointer,1


def stage_matrices(root):
    matrices = {}
    transforms = {}
    for _,items in walk(root):
        ptr = next((item for item in items if item.type.name == "Transform"),None)
        if ptr:
            tr = ptr.deref_parse_as_object()
            parent = matrices.get(tr.m_Father.m_PathID,IDENTITY)
            matrix = compose(parent,sprite_leaf(tr))
            matrices[ptr.m_PathID] = matrices[tr.m_GameObject.m_PathID] = matrix
            transforms[tr.m_GameObject.m_PathID] = tr,parent
    return matrices,transforms


def extract_source_judgement(root,_modes):
    _, components = next(walk(root))
    bindings = next(ptr.deref_parse_as_dict() for name,ptr in scripts(components) if name == "SteamGearJudgmentController")
    file = root.deref().assets_file
    matrices,transforms = stage_matrices(root)
    result = {}
    for field, value in bindings.items():
        if field != "m_break" and not field.startswith("m_max"):
            continue
        if not (pointer := dereference(file,value)):
            continue
        entry = pointer.deref_parse_as_dict()
        local = pointer.deref().assets_file
        branch = dereference(local,entry["m_GameObject"])
        masks = []
        for _,items in walk(branch):
            targets = {}
            for name,ref in scripts(items):
                if name == "SpriteMaskSortingLayerHelper":
                    helper = ref.deref_parse_as_dict()
                    if helper["m_Enabled"]:
                        helper_file = ref.deref().assets_file
                        targets[helper["m_targetMask"]["m_PathID"]] = tuple(
                            renderer.deref_parse_as_object().m_SortingOrder for value in helper["m_targetSprites"]
                            if (renderer := dereference(helper_file,value)))
            for item in items:
                if item.type.name == "SpriteMask" and (mask := read_mask(item)):
                    owner = item.deref_parse_as_object().m_GameObject.m_PathID
                    masks.append((mask,mask.place(matrices[owner]),targets.get(item.m_PathID,())))
        parts = []
        for leaf,speed in tween_leaves(pointer):
            tween = leaf.deref_parse_as_dict()
            ref = dereference(leaf.deref().assets_file,tween["m_cachedTarget"])
            if not ref or ref.type.name != "SpriteRenderer":
                continue
            renderer = ref.deref_parse_as_object()
            if not renderer.m_Sprite:
                continue
            tr,parent = transforms[renderer.m_GameObject.m_PathID]
            texture = read_texture(renderer.m_Sprite,False,False)
            sprite = Sprite(texture,renderer.m_SortingOrder,texture.image.width/texture.units,texture.image.height/texture.units,
                            renderer.m_Color.a,(),0,False,material_additive(next(iter(renderer.m_Materials),None)),
                            renderer.m_MaskInteraction)
            color = renderer.m_Color
            animation = read_tween(tr,color.a,tween,(color.r,color.g,color.b))
            # The top-level group applies its speed when sampling these child tweens.
            relative_speed = speed/entry["m_speed"] if "m_subTweener" in entry else 1/entry["m_speed"]
            parts.append(JudgementPart(parent,sprite,replace(animation,speed=animation.speed*relative_speed)))
        result[field[2:]] = Judgement(tuple(parts),tuple(masks),entry["m_speed"],entry["m_duration"])
    return result


@dataclass(frozen=True)
class HitEffect:
    matrix: tuple
    frames: tuple[Texture, ...]
    fps: float
    order: int
    alpha: float
    additive: bool

    def layer(self, time, *, hold_last=False):
        index = int(time*self.fps)
        if hold_last:
            index = min(index,len(self.frames)-1)
        if not 0 <= index < len(self.frames):
            return None
        texture = self.frames[index]
        if texture is None:
            return None
        width,height = texture.image.width/texture.units,texture.image.height/texture.units
        return Layer(self.order,self.matrix,texture.image,-texture.pivot_x*width,
                     (1-texture.pivot_y)*height,width,height,self.alpha,self.additive)


def read_hit_effect(animation,textures,blends):
    data = animation.deref_parse_as_dict()
    local = animation.deref().assets_file
    renderer = dereference(local,data["m_targetSprite"]).deref_parse_as_object()
    flip = bool(renderer.m_FlipX),bool(renderer.m_FlipY)
    refs = (dereference(local,item) for item in data["m_sprites"])
    frames = tuple(textures(ref,*flip) if ref else None for ref in refs)
    effect = HitEffect(IDENTITY,frames,data["m_fps"],renderer.m_SortingOrder,renderer.m_Color.a,
                       blends(next(iter(renderer.m_Materials),None)))
    return renderer.m_GameObject.m_PathID,effect


@dataclass(frozen=True)
class FermionHits:
    pool: tuple[tuple[HitEffect, tuple], ...]
    tracks: tuple[int, ...]
    seed: int

    def layers(self,time,presses,origin):
        eligible = sorted((when,self.tracks.index(track)) for when,track in presses
                          if when <= time and track in self.tracks)
        first = max(0,len(eligible)-len(self.pool))
        for index in range(first,len(eligible)):
            when,_ = eligible[index]
            # The counter starts at zero and advances before choosing a sprite.
            effect,parent = self.pool[(index+1)%len(self.pool)]
            # These animators stop on the last sprite until their pool slot is reused.
            if layer := effect.layer(time-when,hold_last=True):
                generator = Random(self.seed+index)
                position = generator.uniform(-320,320),generator.uniform(-430,-280)
                matrix = compose(compose(origin,parent),(*layer.matrix[:4],*position))
                yield replace(layer,matrix=matrix)


def extract_fermion_hits(root,binding,mode):
    data = binding.deref_parse_as_dict()
    if not data["m_Enabled"]:
        return None,set()
    local = binding.deref().assets_file
    _,transforms = stage_matrices(root)
    textures = cache(read_texture)
    blends = cache(material_additive)
    pool,hidden = [],set()
    for ref in data["m_spriteAnims"]:
        if animation := dereference(local,ref):
            owner,effect = read_hit_effect(animation,textures,blends)
            tr,parent = transforms[owner]
            pool.append((replace(effect,matrix=sprite_leaf(tr)),parent))
            hidden.add(owner)
    tracks = (*TRIGGER_TRACKS,*TRACKS[6]) if mode == 8 else TRACKS[mode]
    return (FermionHits(tuple(pool),tracks,randrange(2**31)) if pool else None),hidden


def extract_source_coolbomb(root,modes):
    mode, = modes
    _, components = next(walk(root))
    controller = next(ptr.deref_parse_as_dict() for name,ptr in scripts(components) if name == "SteamCoolbombController")
    rows = controller[f"m_key{min(mode,6)}Coolbombs"]+controller["m_lrCoolbombs"]
    tracks = (*TRACKS[mode],*SIDE_TRACKS)
    file = root.deref().assets_file
    matrices,_ = stage_matrices(root)
    textures = cache(read_texture)
    blends = cache(material_additive)
    entries = {}
    for row in rows:
        track = row["TrackIndex"]
        if track not in tracks:
            continue
        for field,state in (("NormalSpriteAnim","normal"),("MaxSpriteAnim","max")):
            animation = dereference(file,row[field])
            if animation is None:
                continue
            owner,effect = read_hit_effect(animation,textures,blends)
            entries[track,state] = replace(effect,matrix=matrices[owner])
    return entries


@dataclass(frozen=True)
class SourcePresentation:
    gear: Scene | None
    notes: tuple[SourceNote, ...]
    judgements: dict[str, Judgement]
    effects: dict[tuple[int, str], HitEffect]
    fever_hud: "FeverHud | None" = None
    timing_hud: "TimingHud | None" = None
    measure_line: Scene | None = None
    countdown: "PauseCountdown | None" = None
    awards: "dict[str, StageAward] | None" = None
    clear_intro: "ClearIntro | None" = None
    opening: "StageOpening | None" = None
    background: "BackgroundSample | None" = None
    decorations: dict[str, Scene | None] = field(default_factory=dict)
    failure: "StageFailure | None" = None

    @property
    def button_notes(self):
        return tuple(note for note in self.notes if note.track not in SIDE_TRACKS)

    def gear_layers(self, *args, **options):
        if not self.decorations:
            return self.gear.layers(*args,**options) if self.gear else []
        main_slots = {None,*DECORATION_SLOTS}-self.decorations.keys()
        layers = self.gear.layers(*args,**options,decoration_slots=main_slots) if self.gear else []
        donors = {}
        for slot,scene in self.decorations.items():
            if scene is not None:
                donors.setdefault(id(scene),(scene,set()))[1].add(slot)
        for scene,slots in donors.values():
            layers.extend(scene.layers(*args,**options,decoration_slots=slots))
        return layers
