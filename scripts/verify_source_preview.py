"""Exercise source-preview decoding for every installed full-size skin component."""

import argparse
import json
import math
import os
from collections import Counter, defaultdict
from dataclasses import replace
from pathlib import Path

from PIL import Image

from converter import DECORATION_SLOTS, SOURCE_MODES, Converter, SIDE_TRACKS, TRACKS
from background import BackgroundVideo
from gear_health import HP_DAMAGE, HP_FULL, HP_RECOVER
from preview_demo import (
    DEMO_CLOCK, Cue, HoldEnding, SCROLL_UNITS_PER_SECOND, SCROLL_UNITS_PER_SPEED, SECONDS_PER_MEASURE,
    TimingInput, frame_at,
)
from result_rank import ACCENT_START
from source_preview import (
    IDENTITY, JUDGEMENT_RESULTS, NOTE_POOL_Y, SIDE_NOTE_GREEN, SIDE_PANEL_STEP, TRIGGER_COLOR_SUFFIXES,
    TRIGGER_TRACKS, SourcePresentation, compose, slice_rects,
)
from steam import manual_installation, steam_installation
from timing import DEFAULT_TIMING_HEIGHT, TIMING_POSITION_STEP, timing_scale


def visible_layer_count(layers):
    if not layers:
        raise ValueError("Scene has no visible sprite layers")
    for layer in layers:
        values = (*layer.matrix, layer.width, layer.height, layer.x, layer.top, layer.alpha)
        if not all(map(math.isfinite, values)) or layer.width <= 0 or layer.height <= 0:
            raise ValueError("Invalid sprite placement")
    return len(layers)


def layer_key(layer):
    return (id(layer.image),layer.order,layer.matrix,layer.x,layer.top,layer.width,layer.height,
            layer.alpha,layer.tint,layer.additive,layer.slices,layer.source_rect,
            tuple((id(mask.image),mask.matrix) for mask in layer.masks))


def background_hud_sample(layer,offset):
    def shift(matrix):
        return (*matrix[:5],matrix[5]+offset)

    order = layer.order if layer.order < 200 else 100+layer.order%100
    return replace(layer,order=order,matrix=shift(layer.matrix),
                   masks=tuple(replace(mask,matrix=shift(mask.matrix)) for mask in layer.masks))


def verify_health(scene):
    gauge = scene.health_gauge
    if gauge is None:
        raise ValueError("Missing the native Gear health binding")

    def fill(time, changes=()):
        layer, = (layer for layer in scene.layers(time,health_changes=changes) if layer.source_rect)
        return layer

    damaged = ((1,.25),)
    expected = gauge.fraction(.25)*gauge.width
    for time,width in ((1.015,(gauge.width*3+expected)/4),(1.04,expected)):
        full,layer = fill(time),fill(time,damaged)
        if (not math.isclose(layer.width,width) or layer.matrix!=full.matrix or layer.x!=full.x
                or full.width!=gauge.width or layer.image is not full.image
                or layer.source_rect!=(0,0,layer.width,full.image.height)):
            raise ValueError("Gear health resized the wrong sprite, moved its anchor or scaled the texture")
    if any(layer.source_rect for layer in scene.layers(1.04,health_changes=((1,0),))):
        raise ValueError("Gear health still displays its fill at zero")
    state,events = defaultdict(dict),{}
    gauge.apply(state,events,1.04,damaged)
    if gauge.thumb is not None:
        x,y = gauge.origin
        if state[gauge.thumb]["position"]!={"x":x,"y":y+expected}:
            raise ValueError("Gear health marker did not follow the displayed fill")
    if gauge.full is not None:
        if state[gauge.full]["m_IsActive"] or not any(clip.trigger==HP_FULL and clip.ping_pong for clip in scene.clips):
            raise ValueError("Gear health full animation is missing or remains visible below full")
        gauge.apply(state,events,2.06,(*damaged,(2,1)))
        if not state[gauge.full]["m_IsActive"] or not 0<events[HP_FULL]<.061:
            raise ValueError("Original full-health animation did not return on refilling the bar")
    for trigger,changes,time in ((HP_DAMAGE,damaged,1.1),(HP_RECOVER,(*damaged,(2,.5)),2.15)):
        clips = [clip for clip in scene.clips if clip.trigger==trigger]
        if not clips:
            continue
        feedback_pose,sampled = defaultdict(dict),{}
        gauge.apply(feedback_pose,sampled,time,changes)
        if trigger not in sampled:
            raise ValueError(f"Health gauge lost its native {trigger[0]} event")
        for clip in clips:
            clip.apply(feedback_pose,sampled[trigger])

        def active(index):
            while index is not None:
                node = scene.nodes[index]
                if not feedback_pose[index].get("m_IsActive",node.active):
                    return False
                index = node.parent
            return True

        # Some prefabs retain these clips on inactive objects or renderers with no sprite.
        art = {id(sprite.texture.image) for clip in clips for index,_,_ in clip.tracks
               if active(index) for sprite in scene.nodes[index].art}
        layers = [layer for layer in scene.layers(time,health_changes=changes) if id(layer.image) in art]
        if art and not any(layer.alpha>.1 for layer in layers):
            raise ValueError(f"Native health animation did not appear for {trigger[0]}")
    return {"width":gauge.width,"marker":gauge.thumb is not None,"full_animation":gauge.full is not None}


def verify_muse_dash(scene, mode):
    poses, = scene.muse_dash.characters
    run,*attacks = (scene.nodes[index].art[0] for index in poses)
    if len(attacks)!=4 or any(len(art.frames)!=23 or art.decoration_slot!="bottom" for art in attacks):
        raise ValueError("Muse Dash did not bind all original attack poses to the character's bottom decoration")
    if run.beats_per_measure!=1 or run.decoration_slot!="bottom":
        raise ValueError("Muse Dash is missing its original beat-synced run cycle")
    source_frames = {id(texture.image):(pose,index) for pose,art in enumerate((run,*attacks))
                     for index,texture in enumerate(art.frames)}

    def frame(tick, intervals, slots=None):
        layers = scene.layers(tick/60,measure=.5,key_intervals=intervals,decoration_slots=slots)
        return [source_frames[id(layer.image)] for layer in layers if id(layer.image) in source_frames]

    first,second,*_ = TRACKS[mode]
    hold = ((first,1,87/60),)
    idle = [(0,len(run.frames)//2)]
    if any(frame(tick,hold)!=idle for tick in (59,60,61,71,107)):
        raise ValueError("Muse Dash running pose has the wrong timing at key down, loop wrap or release end")
    (pose,first_frame), = frame(62,hold,{"bottom"})
    if pose==0 or first_frame!=0 or frame(66,hold)!=[(pose,4)] or frame(66,hold,{None}):
        raise ValueError("Muse Dash attack did not advance from its original frame zero in the bottom slot")
    (loop_pose,loop_frame), = frame(72,hold)
    (last_pose,last_frame), = frame(86,hold)
    if loop_pose==0 or loop_frame!=0 or frame(91,hold)!=[(last_pose,last_frame+5)]:
        raise ValueError("Muse Dash did not restart on loop enable or keep the same attack through key release")
    chord = ((first,1,1.1),(second,1,1.2))
    if frame(85,chord)[0][0]==0 or frame(86,chord)!=idle:
        raise ValueError("A second Muse Dash release restarted the same shared clip")
    if frame(66,((SIDE_TRACKS[0],1,1.3),))!=idle:
        raise ValueError("Muse Dash used a SIDE TRACK as a regular key")
    return {"character":scene.nodes[poses[0]].path[-2],"attack_clips":len(attacks)}


def verify_gear(converter, name, mode):
    scene = converter.extract("source_gear", name, (mode,))
    idle = visible_layer_count(scene.layers(.31))
    warnings = {clip.trigger[1]: clip.duration for clip in scene.clips
                if clip.trigger and clip.trigger[0] == "side_warning"}
    if set(warnings) != set(SIDE_TRACKS):
        raise ValueError("Missing left or right SIDE TRACK warning")
    idle_layers = scene.layers(.31)
    health = verify_health(scene)
    fog = scene.fog
    icons = [sprite.texture.image for node in scene.nodes for sprite in node.art if sprite.fog_icon]
    if fog is None or len(icons)>1:
        raise ValueError("Missing the native FOG emitter or found duplicate HUD icons")
    icon = next(iter(icons),None)
    blank = scene.layers(.31,fog_time=0)
    early = scene.layers(.31,fog_time=.08)
    steady = scene.layers(.31,fog_time=1.3)
    first = [layer for layer in early if layer.image is fog.image]
    particles = [layer for layer in steady if layer.image is fog.image]
    visible_layer_count(particles)
    if (any(layer.image is icon or layer.image is fog.image for layer in idle_layers)
            or bool(icons)!=any(layer.image is icon for layer in blank) or any(layer.image is fog.image for layer in blank)):
        raise ValueError("The FOG activation gate did not toggle the native icon and emitter")
    if (len(first)!=4 or len(particles)!=fog.births.limit or fog.order!=500 or fog.additive
            or len({layer.tint for layer in particles})<2
            or max(layer.matrix[5] for layer in particles)<=max(layer.matrix[5] for layer in first)
            or any(max(layer.width,layer.height)>fog.size_limit+1e-6 for layer in particles)):
        raise ValueError("FOG particle emission, placement, gradient or size differs from the source layout")
    parent, = (node for node in scene.nodes if node.path==fog.parent_path)
    expected = compose(scene.nodes[0].matrix({}),parent.matrix({}))
    if [layer.matrix for layer in particles] != [compose(expected,layer.matrix)
                                                 for layer in fog.layers(1.3,IDENTITY)]:
        raise ValueError("FOG particles did not inherit the GearPanel transform")
    if scene.layers(.31,fog_time=.08)!=early:
        raise ValueError("FOG changed its particles when rewinding to the same demo frame")
    mixed = SourcePresentation(scene,(),{}, {},decorations={"bottom":scene,"left":scene,"right":scene})
    if sum(layer.image is fog.image for layer in mixed.gear_layers(.31,fog_time=1.3))!=len(particles):
        raise ValueError("Mixing decorations changed or duplicated the base Gear fog emitter")
    backdrop = [sprite for node in scene.nodes for sprite in node.art if sprite.gear_backdrop]
    if sorted(sprite.gear_backdrop for sprite in backdrop) != ["background","cover"]:
        raise ValueError("Missing the original Gear background or cover renderer")
    backdrop_roles = {(id(sprite.texture.image),sprite.order):sprite.gear_backdrop for sprite in backdrop}
    fixed = [layer for layer in idle_layers if (id(layer.image),layer.order) not in backdrop_roles]
    for transparency,expected in ((0,{"background":1,"cover":1}),(.25,{"background":1,"cover":.5}),
                                  (.5,{"background":1}),(.75,{"background":.5}),(1,{})):
        layers = scene.layers(.31,gear_transparency=transparency)
        alpha = {backdrop_roles[key]:layer.alpha for layer in layers
                 if (key := (id(layer.image),layer.order)) in backdrop_roles}
        if alpha != expected or [layer for layer in layers if (id(layer.image),layer.order) not in backdrop_roles] != fixed:
            raise ValueError(f"Original Gear backdrop handoff failed at {transparency:.0%}")
    scores = [node.text for node in scene.nodes if node.text and node.text.key=="score"]
    rates = [node.text for node in scene.nodes if node.text and node.text.key=="rate" and not node.text.label]
    if len(scores)!=1 or len(rates)!=1:
        raise ValueError("Gear is missing its score or RATE text binding")
    for text,chars in ((scores[0],"0123456789"),(rates[0],"0123456789.%")):
        if not all(char in text.glyphs and text.glyphs[char].image.getchannel("A").getbbox() for char in chars):
            raise ValueError(f"Missing original glyph in {text.key}")
    hud = scene.layers(.31,hud_values={"score":"109553","rate":"96.50%"})
    visible_layer_count(hud)
    if len(hud) < len(idle_layers)+12:
        raise ValueError("Score or RATE did not render its font layers")
    core = {None}
    options = {"fever":(True,.32),"measure":.375,"keys":{TRACKS[mode][0]:("press",.20)},
               "hud_values":{"score":"109553","rate":"96.50%"}}
    unfiltered = scene.layers(.75,**options)
    parts = {slot:scene.layers(.75,decoration_slots={slot},**options) for slot in (None,*DECORATION_SLOTS)}
    if Counter(map(layer_key,unfiltered))!=Counter(layer_key(layer) for group in parts.values() for layer in group):
        raise ValueError("Decoration slots changed native Gear art or placement")
    if any((id(layer.image),layer.order) in backdrop_roles for slot in DECORATION_SLOTS for layer in parts[slot]):
        raise ValueError("The playfield backdrop moved into a decoration slot")
    glyphs = {id(glyph.image) for text in (*scores,*rates) for glyph in text.glyphs.values()}
    if any(id(layer.image) in glyphs for slot in DECORATION_SLOTS for layer in parts[slot]):
        raise ValueError("A decoration slot included the native scoreboard")
    if scene.layers(.75,decoration_slots=core,key_beam=0,**options)==parts[None]:
        raise ValueError("The native key beam moved out of the base Gear")
    if name in ("GearBus","GearCat","GearDeemo","GearChunithm","GearLms"):
        for slot,label in (("left","GearLeft"),("right","GearRight")):
            panels = [sprite for node in scene.nodes if node.path[-1]==label for sprite in node.art]
            if not panels or any(panel.decoration_slot!=slot for panel in panels):
                raise ValueError(f"Detected the wrong native {slot} panel")
    if name == "GearFirstkiss":
        for side in ("Left","Right"):
            portraits = [sprite for node in scene.nodes if node.path[-1].startswith(f"Bottom_{side}_")
                         for sprite in node.art]
            if len(portraits)!=1 or not any(layer.image is portraits[0].texture.image for layer in idle_layers):
                raise ValueError(f"Expected exactly one original First Kiss {side.lower()} portrait")
    fermion_pool = None
    if name == "GearFermion":
        fermion_pool = len(scene.fermion_hits.pool)
        if fermion_pool!=10 or any((len(effect.frames),effect.fps)!=(15,30)
                                  for effect,_ in scene.fermion_hits.pool):
            raise ValueError("Fermion did not retain its original ten 15-frame animations")
        track = TRACKS[mode][0]
        hits = [layer for layer in scene.layers(.1,key_intervals=((track,0,.16),))
                if layer.order==315 and layer.image.getbbox()]
        if len(hits)!=1 or not (-320<=hits[0].matrix[4]<=320 and -430<=hits[0].matrix[5]<=-280):
            raise ValueError("Fermion press did not spawn the original frame inside its native bounds")
        if scene.layers(.1,key_intervals=((SIDE_TRACKS[0],0,.16),))!=scene.layers(.1):
            raise ValueError("Fermion animated on a SIDE press")
        last, = scene.fermion_hits.layers(.51,((0,track),),IDENTITY)
        if last.image is not scene.fermion_hits.pool[1][0].frames[-1].image or last.matrix!=hits[0].matrix:
            raise ValueError("Fermion did not keep its original final frame in place until reuse")
        burst = tuple((index*.002,TRACKS[mode][index%mode]) for index in range(12))
        if len(tuple(scene.fermion_hits.layers(.12,burst,IDENTITY)))!=fermion_pool:
            raise ValueError("Fermion did not recycle its exhausted animation pool")
    muse_dash = verify_muse_dash(scene,mode) if name == "GearMusedash" else None
    score_fade = None
    if name in ("GearS15","GearS19","GearS20","GearVL5"):
        score_glyphs = {id(glyph.image) for glyph in scores[0].glyphs.values()}
        rate_glyphs = {id(glyph.image) for glyph in rates[0].glyphs.values()}
        values = {"score":"109553","rate":"96.50%"}
        early,hidden,restored = (scene.layers(t,fever=(True,t),hud_values=values) for t in (0,.35,1.7))
        if (not any(id(layer.image) in score_glyphs for layer in early)
                or any(id(layer.image) in score_glyphs for layer in hidden)
                or not any(id(layer.image) in score_glyphs for layer in restored)):
            raise ValueError("Score did not fade and return on the original Fever clip")
        if not any(id(layer.image) in rate_glyphs for layer in hidden):
            raise ValueError("The score fade also hid the independent RATE display")
        score_fade = True
    if name=="GearVex2":
        mini, = (sprite.texture.image for node in scene.nodes if node.path[-2:]==("FeverAni","Mini")
                 for sprite in node.art)
        intro_layers = scene.layers(.31,fever=(True,.4))
        settled_layers = scene.layers(.31,fever=(True,2.1))
        if not (any(layer.image is mini for layer in idle_layers)
                and all(layer.image is not mini for layer in intro_layers)
                and any(layer.image is mini for layer in settled_layers)):
            raise ValueError("EXTENSION 2 footer did not switch between the mini logo and the Fever logo")
    speed_icons = [sprite for node in scene.nodes for sprite in node.art if sprite.speed_digits]
    if speed_icons:
        at_68 = scene.layers(.31,scroll_speed=6.8)
        at_69 = scene.layers(.31,scroll_speed=6.9)
        if len(at_68)!=idle or len(at_69)!=idle:
            raise ValueError("Changing speed added or removed a Gear layer")
        for sprite in speed_icons:
            images = sprite.speed_digits
            if not any(image is sprite.texture for image in images):
                raise ValueError("Gear speed digits came from another sprite atlas")
            index = 6 if sprite.speed_divisor==10 else 8
            if not any(layer.image is images[index].image for layer in at_68):
                raise ValueError("Gear speed indicator does not show 6.8")
            if sprite.speed_divisor==1 and not any(layer.image is images[9].image for layer in at_69):
                raise ValueError("Gear speed indicator does not show 6.9")
    for track, duration in warnings.items():
        warning = {track: duration*.25}
        full = scene.layers(.31, side_warnings=warning)
        panel = scene.layers(.31, side_warnings=warning, side_alarm="panel")
        light = scene.layers(.31, side_warnings=warning, side_alarm="light")
        moved = scene.layers(.31, side_warnings=warning, side_panel_position=-4)
        ended = scene.layers(.31, side_warnings={track: duration+.01})
        if ended != idle_layers or scene.layers(.31, side_warnings=warning, side_alarm="off") != idle_layers:
            raise ValueError(f"SIDE TRACK warning did not play and end on track {track}")
        if not (len(full) == len(panel)+len(light)-idle and len(panel)>idle and len(light)>idle):
            raise ValueError(f"Cannot split the SIDE TRACK panel and light on track {track}")
        for original, shifted in zip(full,moved,strict=True):
            distance = original.matrix[-1]-shifted.matrix[-1]
            if distance and (original not in panel or not math.isclose(distance,4*SIDE_PANEL_STEP)):
                raise ValueError(f"SIDE TRACK position moved a separate effect on track {track}")
        if full == moved:
            raise ValueError(f"SIDE TRACK panel did not move on track {track}")
    state_layers = {track: visible_layer_count(scene.layers(.57, track, .10)) for track in TRACKS[mode]}
    for track in TRACKS[mode]:
        full = scene.layers(.57,track,.20)
        off = scene.layers(.57,track,.20,key_beam=0)
        for factor in (.5,.25):
            shortened = scene.layers(.57,track,.20,key_beam=factor)
            unchanged = []
            for original,actual in zip(full,shortened,strict=True):
                if original==actual:
                    unchanged.append(original)
                elif (replace(actual,height=original.height,top=original.top)!=original
                      or not math.isclose(actual.height,original.height*factor)
                      or not math.isclose(actual.top,original.top*factor)):
                    raise ValueError(f"Key beam height changed another layer on track {track}")
            if unchanged!=off or full==off:
                raise ValueError(f"Key beam cannot be turned off independently on track {track}")
    release_layers = {track: visible_layer_count(scene.layers(.72, released=track, release_time=.04)) for track in TRACKS[mode]}
    fever_layers = visible_layer_count(scene.layers(.95, fever=(True,.32)))
    fever_levels = sorted({clip.trigger[1] for clip in scene.clips if clip.trigger and clip.trigger[0] == "fever_level"})
    fever_end_clips = [clip for clip in scene.clips if clip.trigger == ("fever_end",0)]
    paused_layers = scene.layers(.95,fever=(False,0))
    visible_layer_count(paused_layers)
    if paused_layers != scene.layers(.95,fever=(False,0),fever_level=(2,.32)):
        raise ValueError("Fever pause applied a lingering multiplier animation")
    if fever_end_clips:
        visible_layer_count(scene.layers(.95,fever=(False,max(clip.duration for clip in fever_end_clips))))
    elif paused_layers != scene.layers(.95):
        raise ValueError("Fever pause supplied a pose without a native exit clip")
    if fever_levels:
        poses = {}
        for level in fever_levels:
            layers = scene.layers(.95,fever=(True,.32),fever_level=(level,.22))
            visible_layer_count(layers)
            poses[level] = tuple((id(layer.image),layer.alpha) for layer in layers)
        if len(set(poses.values())) != len(poses):
            raise ValueError("Distinct Fever levels produce identical poses")
    beat_clips = sum(bool(clip.beats_per_measure) for clip in scene.clips)
    beat_sprites = sum(bool(sprite.beats_per_measure) for node in scene.nodes for sprite in node.art)
    beat_opacities = {"/".join(node.path[1:]):sprite.beat_opacity
                      for node in scene.nodes for sprite in node.art if sprite.beat_opacity}
    if beat_clips or beat_sprites or beat_opacities:
        for measure in (0,.125,.375,.75,1.25,3.5,8.25):
            visible_layer_count(scene.layers(.95,measure=measure))
    if name in ("GearS21","GearDeemo","GearSoHappy"):
        expected = {
            "GearS21": [("light","R",2,(.25,.75)),("light","B",2,(.75,.25))],
            "GearDeemo": [("Gear","BottomShine",4,(.25,.75))],
            "GearSoHappy": [("Gear","BottomShine",4,(.75,.25))],
        }
        for parent,label,rate,profile in expected[name]:
            light, = (sprite for node in scene.nodes if node.path[-2:]==(parent,label)
                      for sprite in node.art if sprite.beat_opacity)
            for phase,opacity in zip((.25,.75),profile):
                layers = scene.layers(.31,measure=phase/rate)
                light_alpha = [layer.alpha for layer in layers
                               if layer.image is light.texture.image and layer.order==light.order]
                if light_alpha != [opacity]:
                    raise ValueError(f"Incorrect source beat opacity for {parent}/{label} at phase {phase}")
    if name == "GearOngeki":
        lights = {(id(sprite.texture.image),sprite.order) for node in scene.nodes for sprite in node.art
                  if sprite.beat_opacity}
        if len(lights)!=2:
            raise ValueError("Missing one of the original Ongeki side lamps")
        for age,expected in ((.5,1),(1.5,.75)):
            layers = scene.layers(.7,fever=(True,age),measure=.0625)
            values = [layer.alpha for layer in layers if (id(layer.image),layer.order) in lights]
            if len(values)!=2 or any(not math.isclose(value,expected) for value in values):
                raise ValueError(f"Wrong Ongeki lamp opacity {age} seconds after Fever starts")
    results = {}
    if scene.has_trigger("judgement"):
        def signature(layers):
            return [(layer.order,layer.matrix,id(layer.image),layer.alpha,layer.tint) for layer in layers]

        base = signature(scene.layers(.65))
        for result in JUDGEMENT_RESULTS:
            samples = (scene.layers(.65,judgement=(result,age)) for age in (.04,.15,.4))
            results[result] = sum(signature(layers) != base for layers in samples if visible_layer_count(layers))
        if not any(results.values()):
            raise ValueError("Gear judgement never changes a visible sprite")
    return {"idle_layers": idle, "pressed_layers": state_layers, "release_layers": release_layers,
            "key_beam_tracks": len(TRACKS[mode]),"native_speed_digits": len(speed_icons),
            "native_score_and_rate": True, "score_fades_in_fever": score_fade, "fermion_press_pool": fermion_pool,
            "muse_dash": muse_dash,
            "health": health, "fog_particles":len(particles), "fog_icon":bool(icons),
            "fever_layers": fever_layers, "decoration_layers": {slot:len(parts[slot]) for slot in DECORATION_SLOTS},
            "automatic_clips": sum(clip.trigger is None for clip in scene.clips),
            "judgement_changes": results, "fever_levels": fever_levels,
            "fever_end_clips": len(fever_end_clips), "beat_clips": beat_clips,
            "beat_sprites": beat_sprites, "beat_opacity": {
                path:{"rate": alpha.rate,"mode": alpha.mode,"initial": alpha.initial}
                for path,alpha in beat_opacities.items()
            }, "rgb_curves": sum(
                name in ("m_Color.r","m_Color.g","m_Color.b") for clip in scene.clips for _,name,_ in clip.tracks
            ), "fever_sprite_animators": sum(
                sprite.frame_trigger == ("fever",0) for node in scene.nodes for sprite in node.art
            )}


def verify_mixed_decorations(converter):
    slots = dict(zip(DECORATION_SLOTS,("GearD2","GearS19","GearBus"),strict=True))
    counts = {}
    for mode in SOURCE_MODES:
        base_gear = converter.extract("source_gear","GearVex2",(mode,))
        donors = {slot:converter.extract("source_gear",name,(mode,)) for slot,name in slots.items()}
        preview = SourcePresentation(base_gear,(),{},{},decorations=donors)
        options = {"fever":(True,.40),"measure":.24,"keys":{TRACKS[mode][0]:("press",.11)},
                   "hud_values":{"score":"109553","rate":"96.50%"}}
        base = base_gear.layers(.77,**options,decoration_slots={None})
        layers = [donors[slot].layers(.77,**options,decoration_slots={slot}) for slot in slots]
        if not all(layers) or preview.gear_layers(.77,**options)!=base+[layer for part in layers for layer in part]:
            raise ValueError(f"Mixed Gear lost or moved a donor layer in {mode}B")
        empty_bottom = replace(preview,decorations={**donors,"bottom":None})
        if empty_bottom.gear_layers(.77,**options)!=base+layers[0]+layers[1]:
            raise ValueError(f"Disabling the footer changed another slot in {mode}B")
        bus = donors["bottom"]
        idle = bus.layers(.77,measure=.24,decoration_slots={"bottom"})
        if idle==layers[-1] or not any(layer.height>210 for layer in layers[-1]):
            raise ValueError(f"Bus footer lost its original height or Fever motion in {mode}B")
        counts[mode] = list(map(len,layers))
    return {"slots":slots,"layers_by_mode":counts}


def verify_notes(converter, name, mode):
    notes,measure_line = converter.extract("source_notes", name, (mode,))
    if tuple(note.track for note in notes) != (*TRACKS[mode],*SIDE_TRACKS):
        raise ValueError(f"Track coverage is {tuple(note.track for note in notes)}")
    if measure_line is None:
        raise ValueError("Missing native measure-line pool")
    line, = measure_line.layers(origin=(1,0,0,1,0,NOTE_POOL_Y+120))
    visible_layer_count((line,))
    if line.width<=line.height or line.matrix[5]!=NOTE_POOL_Y+120 or not line.image.getchannel("A").getbbox():
        raise ValueError("Invalid measure-line sprite or anchor")
    animated = Counter()
    for note in notes:
        visible_layer_count(note.tap.layers(.15))
        if note.hold is None:
            raise ValueError(f"Missing hold for track {note.track}")
        if note.tap.nodes[0].y or note.hold.nodes[0].y:
            raise ValueError(f"Preview root Y would offset track {note.track} from the song timeline")
        visible_layer_count(note.hold.layers(.15))
        if note.track in SIDE_TRACKS:
            tinted = note.hold.layers(.15,note_color=SIDE_NOTE_GREEN)
            if not all(layer.tint == SIDE_NOTE_GREEN for layer in tinted):
                raise ValueError(f"Side color did not reach track {note.track}")
        if note.track in TRIGGER_TRACKS:
            for view in (note.tap,note.hold):
                sprites = [sprite for node in view.nodes for sprite in node.art if sprite.palette]
                if len(sprites) != 1 or sprites[0].palette.keys() != TRIGGER_COLOR_SUFFIXES.keys():
                    raise ValueError(f"Missing L/R palette sprites on track {note.track}")
                variants = [view.layers(.15,note_color=color)[0].image for color in TRIGGER_COLOR_SUFFIXES if color != "custom"]
                if len({image.tobytes() for image in variants}) != 4:
                    raise ValueError(f"L/R colors use duplicate sprites on track {note.track}")
                custom = view.layers(.15,note_color=(157,99,78))[0]
                if custom.image is not sprites[0].palette["custom"].image or custom.tint != (157,99,78):
                    raise ValueError(f"Custom L/R color did not use white artwork on track {note.track}")
        tail, = (sprite for node in note.hold.nodes for sprite in node.art if sprite.tail_minimum is not None)
        for view in (note.tap,note.hold):
            for node in view.nodes:
                for sprite in node.art:
                    if not sprite.frames:
                        continue
                    if sprite.beats_per_measure != 2:
                        raise ValueError(f"Note frames are not bound to the original half-measure clock on track {note.track}")
                    role = "tap" if view is note.tap else ("hold_tail" if sprite is tail else "hold_head")
                    animated[role] += 1
                    for measure,idx in ((0,0),(.375,3*len(sprite.frames)//4),(.5,0)):
                        layer = sprite.layer((1,0,0,1,0,0),1.8,measure=measure)
                        if layer.image is not sprite.frames[idx].image:
                            raise ValueError(f"Incorrect {role} frame at measure {measure} on track {note.track}")
        cue = Cue(note.track,1,2,"max",True)
        renders = []
        normal_samples = [(time,SCROLL_UNITS_PER_SECOND) for time in (.75,1,1.5,1.999)]
        speed_samples = ((1.5,SCROLL_UNITS_PER_SPEED),(1.5,9*SCROLL_UNITS_PER_SPEED))
        for time,rate in (*normal_samples,*speed_samples):
            head,span = cue.position(time,scroll_rate=rate)
            origin = (1,0,0,1,0,NOTE_POOL_Y+head)
            layers = note.hold.layers(time,origin=origin,tail_span=span,measure=time/SECONDS_PER_MEASURE)
            visible_layer_count(layers)
            body, = (layer for layer in layers if layer.slices is not None)
            if not math.isclose(body.height,max(tail.tail_minimum,span)):
                raise ValueError(f"Wrong tail size on track {note.track}")
            if not list(slice_rects(body.image,body.width,body.height,*body.slices)):
                raise ValueError(f"Empty tail slices on track {note.track}")
            renders.append(body)
        approaching,caught,held,ending,slow,fast = renders
        if not (approaching.matrix[5] > caught.matrix[5] == held.matrix[5] == ending.matrix[5]
                and approaching.height == caught.height > held.height > ending.height
                and all(body.width == caught.width for body in renders)
                and cue.position(cue.end) is None):
            raise ValueError(f"Hold cannot approach, pin, shrink and release on track {note.track}")
        if not (slow.matrix==held.matrix==fast.matrix and slow.height<held.height<fast.height):
            raise ValueError(f"Scroll speed shifted the anchor or width on track {note.track}")
        tempo_hold = Cue(note.track,3.12,4.3,"max",True)
        tempo_bodies = []
        for time,length in ((3.95,840),(4,756),(4.05,630)):
            head,span = tempo_hold.position(time,clock=DEMO_CLOCK)
            tick = DEMO_CLOCK.tick_at(time)
            layers = note.hold.layers(time,origin=(1,0,0,1,0,NOTE_POOL_Y+head),tail_span=span,
                                      measure=tick/DEMO_CLOCK.ticks_per_measure)
            body, = (layer for layer in layers if layer.slices is not None)
            if head or not math.isclose(body.height,max(tail.tail_minimum,length)):
                raise ValueError(f"Tempo change moved the held head or mistimed the original tail on track {note.track}")
            tempo_bodies.append(body)
        if any(body.matrix != tempo_bodies[0].matrix or body.width != tempo_bodies[0].width
               for body in tempo_bodies[1:]):
            raise ValueError(f"Tempo change altered the original held note transform on track {note.track}")
        interrupted = Cue(note.track,1,2,"max",True,HoldEnding(1.4,1.4,"break"))
        head,span = interrupted.position(1.55)
        exit_distance = NOTE_POOL_Y-note.clip_bottom
        release_tick = 134 # Round the ordinary 96 ticks per second at 1.4 seconds.
        units_per_tick = SCROLL_UNITS_PER_SECOND/96
        if (not math.isclose(head,(release_tick-1.55*96)*units_per_tick)
                or not math.isclose(head+span,(2-1.55)*SCROLL_UNITS_PER_SECOND)
                or interrupted.held_age(1.55) is not None or not math.isfinite(exit_distance) or exit_distance < 0):
            raise ValueError(f"Early release lost its original tail or rounded drop anchor on track {note.track}")
        if interrupted.position(2+exit_distance/SCROLL_UNITS_PER_SECOND+.002,drop_exit=exit_distance) is not None:
            raise ValueError(f"Released hold stays visible past the note pool on track {note.track}")
        origin = (1,0,0,1,0,NOTE_POOL_Y+head)
        visible_layer_count(note.hold.layers(1.55,origin=origin,tail_span=span,measure=1.55/SECONDS_PER_MEASURE))
        accepted = Cue(note.track,1,2,"max",True,HoldEnding(1.96,1.96,"max"))
        if accepted.position(1.959) is None or accepted.position(1.96) is not None:
            raise ValueError(f"Accepted release did not retire the tail on track {note.track}")
        late = Cue(note.track,1,2,"max",True,HoldEnding(2.5,2.3,"max1"))
        if late.position(2.1) is not None or late.held_age(2.1) is None:
            raise ValueError(f"Holding too late changed the chart end on track {note.track}")
    return {"tracks": mode,"side_tracks": len(SIDE_TRACKS),"animated_tails": animated["hold_tail"],
            "song_synced_sprite_animators": dict(animated),
            "native_measure_line": True,
            "movement_samples": 4*len(notes),"speed_samples": 2*len(notes),
            "independent_release_samples": 3*len(notes), "tempo_change_samples": 3*len(notes)}


def verify_combo(converter, name):
    combo = converter.extract("combo", name, ())
    glyphs = combo.digits
    if set(glyphs) != set("0123456789") or not all(glyph.image.getchannel("A").getbbox() for glyph in glyphs.values()):
        raise ValueError("Missing or transparent digits")
    length = combo.visible_duration
    first, middle, last = (list(combo.layers(1234567890, time*length)) for time in (.08,.35,.96))
    if len(middle) != 11 or not any(part[-1] > 0 for part in middle) or list(combo.layers(1,length+.001)):
        raise ValueError("Combo playback does not appear or end")
    if first == middle == last:
        raise ValueError("Combo curve poses did not change")
    opening = list(combo.layers(1,0,0))
    sustained = list(combo.layers(1,0,length*.35))
    if sustained[0][-1] <= opening[0][-1] or sustained[1:] != opening[1:]:
        raise ValueError("The combo title should continue fading independently of the digits")
    front = list(combo.stage_layers(180,length*.35))
    if [layer.order for layer in front] != [390,391,391,391]:
        raise ValueError("Unexpected foreground sorting orders in the installed combo prefab")
    for position in range(-14,3):
        back = list(combo.stage_layers(180,length*.35,position=position,display="back"))
        if len(back)!=len(front) or any(
                shifted.order!=base.order-200 or not math.isclose(shifted.top,base.top+30*position,abs_tol=1e-8)
                or replace(shifted,order=base.order,top=base.top)!=base for shifted,base in zip(back,front)):
            raise ValueError(f"Incorrect combo offset or background sorting order at {position:+d}")
    if list(combo.stage_layers(180,length*.35,display="off")):
        raise ValueError("Hidden combo still supplies a render layer")
    chart = (Cue(3,6.08,7.18,"max",True),)
    before,tail,after = (frame_at(chart,time,clock=DEMO_CLOCK,combo_duration=length).combo
                         for time in (7.17,7.18,7.21))
    rendered = list(combo.layers(*after))
    if (before[0],tail[0],after[0]) != (11,12,15) or [part[0] for part in rendered[1:]] != [glyphs[c].image for c in "15"]:
        raise ValueError("The original combo animation did not receive the grouped tail count")
    return {"digits": len(glyphs),"duration": length,"orders": [combo.label_order,combo.digits_order],
            "position_levels":17,"background_orders":[190,191],"can_hide":True,
            "tail_combo":[before[0],tail[0],after[0]]}


def verify_judgement(converter, name):
    judgements = converter.extract("source_judgement", name, ())
    required = {"max", "max100", "max1", "break", *(f"max{n}" for n in range(10,100,10))}
    if not required <= judgements.keys():
        raise ValueError(f"Missing judgements: {required - judgements.keys()}")
    masked_results = []
    for label,judgement in judgements.items():
        length = judgement.duration/judgement.speed
        visible_layer_count([layer for t in (.05,.15,.5,.9) for layer in judgement.layers(length*t)])
        if judgement.layers(length+.001):
            raise ValueError("Judgement failed to disappear")
        time = length*.25
        front = judgement.layers(time)
        if not front:
            time,front = next((length*t,layers) for t in (.05,.5,.9) if (layers := judgement.layers(length*t)))
        if judgement.layers(time,display="off"):
            raise ValueError(f"Hidden judgement {label} still supplies layers")
        if any(layer.masks for layer in front):
            masked_results.append(label)
        for position in range(-2,13):
            back = judgement.layers(time,position=position,display="back")
            expected = tuple(background_hud_sample(layer,40*position) for layer in front)
            if back != expected:
                raise ValueError(f"Judgement {label} displaced or lost a layer or mask at {position:+d}")
    colored = {}
    grades = ("break",) if name in ("JudgementDefault","JudgementLive") else ()
    if name in ("JudgementEz2On","JudgementPortable2"):
        grades = ("max","max100")
    if name=="JudgementPortable2":
        grades += ("break",)
    for grade in grades:
        tints = {layer.tint for time in (.06,.14,.23,.33,.43,.60) for layer in judgements[grade].layers(time)}
        if len(tints)<3 or all(min(tint)==max(tint) for tint in tints):
            raise ValueError(f"Judgement {grade} lost its original animated RGB")
        colored[grade] = len(tints)
    return {"results":len(judgements),"animated_colors":colored,"position_levels":15,
            "masked_results":masked_results,"can_hide":True}


def verify_coolbomb(converter, name, mode):
    effects = converter.extract("source_coolbomb", name, (mode,))
    for track in (*TRACKS[mode],*SIDE_TRACKS):
        for kind in ("normal", "max"):
            effect = effects[track,kind]
            if not effect.fps > 0 or not any(frame is not None for frame in effect.frames):
                raise ValueError(f"Missing {kind} frames for track {track}")
            frames = [effect.layer((i+.5)/effect.fps) for i in range(len(effect.frames))]
            visible_layer_count([layer for layer in frames if layer and layer.alpha])
            if effect.layer((len(effect.frames)+.5)/effect.fps) is not None:
                raise ValueError("Coolbomb frames did not end")
    return {"tracks": mode,"side_tracks": len(SIDE_TRACKS),"variants": len(effects)}


def verify_fever_hud(converter):
    hud = converter.fever_hud
    if hud is None:
        raise ValueError("Shared GearFeverEffect prefab is missing")
    backing, short = hud.layers(progress=.25)
    _, long = hud.layers(progress=.75)
    if backing.matrix[-2:] != (0,35) or short.matrix[0] != .25 or long.matrix[0] != .75:
        raise ValueError("Fever charge bar does not fill from its native center")
    back_effects = (*hud.smoke,*hud.fire)
    for pair,count,anchor in ((hud.smoke,14,(526,-370)),(hud.fire,25,(325,-306))):
        left,right = pair
        if (any(effect.fps!=30 or len(effect.frames)!=count or effect.order!=0 or not effect.additive for effect in pair)
                or left.matrix[-2:]!=anchor or right.matrix[-2:]!=(-anchor[0],anchor[1])):
            raise ValueError("Fever smoke or fire lost its native animation binding")
        for left_frame,right_frame in zip(left.frames,right.frames,strict=True):
            if left_frame.image.transpose(Image.Transpose.FLIP_LEFT_RIGHT).tobytes()!=right_frame.image.tobytes():
                raise ValueError("The paired Fever effects must be mirrored")
        for index in (0,-1):
            if any(effect.frames[index].image.convert("RGB").getbbox() for effect in pair):
                raise ValueError("The end frames of a Fever effect are not neutral under additive blending")
        if not all(effect.frames[count//2].image.convert("RGB").getbbox() for effect in pair):
            raise ValueError("The original smoke or fire never appears")
    colors = set()
    for tier in range(2,7):
        early = list(hud.layers(tier,.23))
        after = list(hud.layers(tier,1.2,.55))
        visible_layer_count(early)
        visible_layer_count(after)
        number, = (layer for layer in early if layer.order == 314)
        if number.alpha <= 0 or any(layer.order >= 313 for layer in after):
            raise ValueError(f"Fever pulse did not play and end at tier {tier}")
        colors.add(number.image.tobytes())
        bands = [layer for layer in early if layer.order == 11]
        later = [layer for layer in after if layer.order == 11]
        if len(bands) != 2 or any(a.matrix[-1] == b.matrix[-1] for a,b in zip(bands,later,strict=True)):
            raise ValueError(f"Fever side bands did not scroll at tier {tier}")
        speed = {2:1.0,3:1.3,4:1.6,5:1.9,6:1.9}[tier]
        for elapsed,layers in ((.23,bands),(1.2,later)):
            expected_y = -100+(elapsed*speed%1)*283
            if any(not math.isclose(layer.matrix[-1],expected_y,abs_tol=1e-5) for layer in layers):
                raise ValueError(f"Fever side bands have the wrong native scroll speed at tier {tier}")
        activation = [effect.layer(.23) for effect in (back_effects if tier>=4 else hud.smoke)]
        if [layer for layer in early if layer.order==0]!=activation or any(layer.order==0 for layer in after):
            raise ValueError(f"Wrong level gate or duration for smoke and fire at Fever tier {tier}")
    if len(colors) != 4:
        raise ValueError("Shared Fever level sprites are missing")
    if not hud.energy.frames or hud.energy.layer(.6) is None or hud.energy.layer(1.1) is not None:
        raise ValueError("Fever ×5 lightning frames did not play and end")
    for level,time in ((0,0),(2,.2),(5,.6),(6,.23),(5,1.2)):
        front = list(hud.layers(level,time,.48))
        gear_effects = [layer for layer in front if layer.order in (0,10,11)]
        if list(hud.layers(level,time,.48,position=9,display="off")) != gear_effects:
            raise ValueError("Hiding the Fever HUD changed a Gear effect or retained the lightning and gauge")
        energy = hud.energy.layer(time) if level in (5,6) else None
        for position in range(-5,10):
            back = list(hud.layers(level,time,.48,position=position,display="back"))
            expected = [layer if layer in gear_effects or layer==energy else background_hud_sample(layer,40*position)
                        for layer in front]
            if back != expected:
                raise ValueError(f"Wrong Fever placement or sorting scope at level {level}, position {position:+d}")
    return {"pulse_seconds":hud.pulse_duration,"level_sprites":len(colors),"energy_frames":len(hud.energy.frames),
            "smoke_frames":[len(effect.frames) for effect in hud.smoke],
            "fire_frames":[len(effect.frames) for effect in hud.fire],
            "position_levels":15,"sampled_states":5,"hidden_keeps_gear_effects":True}


def verify_timing_hud(converter):
    hud = converter.timing_hud
    if hud is None:
        raise ValueError("Shared RateIndicator prefab is missing")
    profiles = {name:[tier.count for tier in tiers] for name,tiers in hud.tiers.items()}
    if profiles != {"NORMAL":[10,6,3],"HARD":[10,7,4],"MAX":[10,7,5]}:
        raise ValueError(f"Unexpected timing scale profiles: {profiles}")
    if hud.maximum_marks != 5 or len(hud.ticks) != 20:
        raise ValueError("Timing tick or mark pool coverage is incomplete")
    for name,tiers in hud.tiers.items():
        samples = tuple(TimingInput(i/10,100,0) for i in range(40))
        for level,time in enumerate((0,1.8,4.2)):
            layers = hud.layers(samples,time,"indicator",name)
            spacing = tiers[level].width/tiers[level].count
            labels = [round(abs(layer.matrix[4]/spacing)) for layer in layers if layer.matrix[-1]>DEFAULT_TIMING_HEIGHT]
            if sorted(labels) != sorted([tier.count for tier in tiers[level:]]*2):
                raise ValueError(f"Timing label positions were incorrect for {name} level {level+1}")
        scale = timing_scale(tiers,samples,4.2,hud.duration)
        if scale.tier != 2 or scale.width != 140:
            raise ValueError(f"Timing scale did not narrow for {name}")
        weak = tuple(TimingInput(5+i/10,20,8.5) for i in range(2*tiers[2].worse_count))
        if timing_scale(tiers,samples+weak,7,hud.duration).tier != 0:
            raise ValueError(f"Timing scale did not widen for {name}")
    for offset in (-2.5,2.5):
        samples = (TimingInput(1,80,offset),)
        front = hud.layers(samples,1.1,"both","NORMAL")
        back = hud.layers(samples,1.1,"both_back","NORMAL")
        only_text = hud.layers(samples,1.1,"text","NORMAL")
        visible_layer_count(front)
        if len(only_text) != 1 or only_text[0].matrix[4]*offset <= 0:
            raise ValueError("FAST or SLOW is displayed on the wrong side")
        if front[-1].order != 520 or back != [background_hud_sample(layer,0) for layer in front]:
            raise ValueError("Timing overlay does not respect front/back layers")
        mark, = (layer for layer in front if layer.order == 392)
        if mark.matrix[4] != offset*16:
            raise ValueError("Timing marker is not positioned within its judgement band")
        for position in (-6,-1,1,8):
            height = DEFAULT_TIMING_HEIGHT+position*TIMING_POSITION_STEP
            shifted = hud.layers(samples,1.1,"both","NORMAL",y=height)
            if any(not math.isclose(new.matrix[-1]-old.matrix[-1],position*40)
                   for old,new in zip(front,shifted,strict=True)):
                raise ValueError("HUD position did not move all layers in 40-unit steps")
    return {"scale_profiles":profiles,"mark_pool":hud.maximum_marks,"scale_transition_seconds":hud.duration}


def verify_sounds(installation, record, counts, failures):
    from miniaudio import decode
    from sounds import load_sounds

    for category,presets in load_sounds(installation.aa.parent/"Packs").items():
        if not presets:
            failures[category] += 1
            record({"category":category,"result":"fail","error":"No original sound presets found"})
        for preset in presets:
            for sample in preset.samples:
                row = {"category":category,"name":preset.name,"event":sample.event,"source":sample.source}
                counts[category] += 1
                try:
                    pcm = decode(sample.ogg)
                    if not pcm.num_frames or not any(pcm.samples):
                        raise ValueError("Decoded sound contains no samples")
                    row.update(result="pass",decoded_seconds=round(pcm.duration,4))
                except Exception as error:
                    failures[category] += 1
                    row.update(result="fail",error=f"{type(error).__name__}: {error}")
                record(row)
        print(f"Checked {category}: {counts[category]} audio samples",flush=True)


def verify_pause_countdown(converter):
    countdown = converter.pause_countdown
    if not countdown or not math.isclose(countdown.duration,11/3,abs_tol=1e-5):
        raise ValueError("Missing native pause countdown")
    for digit,when in ((3,.6),(2,1.6),(1,2.6)):
        (image, size), progress, _ = countdown.frame(when)
        if image is not countdown.sprites[f"continue_{digit}"] or not all(300<length<400 for length in size):
            raise ValueError(f"Wrong resume digit or size for {digit}")
        if not 0<progress<1 or not image.getchannel("A").getbbox():
            raise ValueError(f"Wrong native ring or transparent resume digit {digit}")
    if any(countdown.frame(when)[0] is not None for when in (.25,3.5)):
        raise ValueError("Native countdown digits visible during transition")
    return {"duration":countdown.duration,"digits":3,"atlas_sprites":len(countdown.sprites)}


def verify_stage_awards(converter):
    awards = converter.stage_awards
    if set(awards) != {"maxcombo","perfect"}:
        raise ValueError("Missing a native stage award prefab")
    titles = []
    for event,award in awards.items():
        if award.duration != 3.5 or len(award.parts) != 6 or award.layers(award.duration):
            raise ValueError(f"Invalid native {event} timing or overlay")
        early,late = (award.layers(time) for time in (.20,2.55))
        title = next(layer for layer in early if layer.order == 710 and layer.height > 1)
        titles.append(title.image.tobytes())
        early_bg = next(layer for layer in early if layer.order == 708)
        late_bg = next(layer for layer in late if layer.order == 708)
        shadow = next(layer for layer in late if layer.order == 709)
        if early_bg.masks[0].matrix[0] != 0 or late_bg.masks[0].matrix[0] < 300 or late_bg.masks == shadow.masks:
            raise ValueError(f"Wrong native {event} mask targets or animation")
        if len([layer for layer in late if layer.order == 710 and layer.height > 500]) != 2:
            raise ValueError(f"Missing final native {event} icon")
    if titles[0]==titles[1]:
        raise ValueError("Both stage awards use the same title texture")
    return {"effects":len(awards),"parts":sum(len(award.parts) for award in awards.values()),"duration":3.5}


def verify_clear_intro(converter):
    intro = converter.clear_intro
    if not intro or not math.isclose(intro.duration,1.2,abs_tol=1e-5) or not intro.has_result_ring:
        raise ValueError("Missing original StageClearAnim")
    if any(not image.getchannel("A").getbbox() for image in intro.sprites.values()):
        raise ValueError("Result atlas contains an empty sprite")
    before,_,covers = intro.frame(.45)
    revealed,invert,_ = intro.frame(.8)
    exiting,reversed_fill,_ = intro.frame(1.16)
    if not (before==0 and covers[0][1]>.9 and .9<revealed<1.1 and not invert and 0<exiting<.8 and reversed_fill):
        raise ValueError("Wrong stage-clear title reveal or exit")
    rings = [sprite for name,sprite in intro.sprites.items() if name.startswith("result_ranking_")]
    if {ring.size for ring in rings} != {(362,362)}:
        raise ValueError("Wrong dimensions in the original result rings")
    return {"duration":intro.duration,"atlas_sprites":len(intro.sprites),"result_ring_sprites":len(rings)}


def verify_background(converter):
    opening = converter.stage_opening
    if not opening or not opening.off_background or opening.off_background.size!=(1920,1080):
        raise ValueError("Missing native BGA-off artwork")
    if not (opening.duration == 1 and opening.reveal(.2)==0 and 0<opening.reveal(.45)<1 and opening.reveal(.7)==1):
        raise ValueError("Missing native eyecatch reveal")
    if not converter.background_sample:
        raise ValueError("Missing installed BGA sample")
    player = BackgroundVideo(converter.background_sample.video)
    try:
        start = player.frame(0)
        moving = player.frame(4.5)
        frozen = player.frame(4.5)
        wrapped = player.frame(player.duration)
        if not start or not moving or start.tobytes()==moving.tobytes() or frozen is not moving:
            raise ValueError("Native BGA sample did not advance and freeze on its timestamps")
        if not wrapped or wrapped.tobytes()!=start.tobytes():
            raise ValueError("Native BGA sample did not loop to its opening frame")
        return {"duration":player.duration,"video_size":list(start.size),"eyecatch_duration":opening.duration}
    finally:
        player.close()


def verify_game_over(converter):
    from miniaudio import decode
    from sounds import failure_stream

    media = converter.stage_failure
    if not (media.video and media.effect and media.music):
        raise ValueError("Missing installed single-player GAME OVER media")
    player = BackgroundVideo(media.video)
    try:
        first = player.frame(0)
        title = player.frame(1.25)
        loop = player.frame(player.duration)
        if (not first or not title or not loop or first.size!=(1920,1080) or player.stream.codec.name!="h264"
                or first.tobytes()==title.tobytes() or loop.tobytes()!=first.tobytes()):
            raise ValueError("The installed GAME OVER video failed to display, advance or loop")
        duration = player.duration
    finally:
        player.close()
    effect,music = decode(media.effect),decode(media.music)
    stream = failure_stream(media.effect,media.music)
    next(stream)
    first = stream.send(128)
    mixed = [max(-32768,min(32767,a+b)) for a,b in zip(effect.samples[:256],music.samples[:256])]
    stream.send(music.num_frames-128)
    wrapped = stream.send(128)
    if list(first)!=mixed or not any(first) or wrapped!=music.samples[:256]:
        raise ValueError("The failure sound must play once over a looping music track")
    return {"video_seconds":duration,"sound_seconds":effect.duration,"music_seconds":music.duration}


def verify_key_guide(converter):
    guide = converter.stage_opening.key_guide
    if guide is None or set(guide.scenes)!=set(SOURCE_MODES):
        raise ValueError("Missing an installed button-mode key guide")
    counts = {4:6,5:8,6:8,8:10}
    for mode,count in counts.items():
        if guide.duration(mode)!=2 or guide.layers(mode,0) or guide.layers(mode,2):
            raise ValueError(f"Wrong native {mode}B key guide time range")
        layers = guide.layers(mode,1/3)
        captions = [layer for layer in layers if layer.order==510]
        if len(layers)!=2*count or len(captions)!=count or any(layer.alpha<.95 for layer in layers):
            raise ValueError(f"Missing native {mode}B backgrounds or key glyphs")
        if sum(layer.width==172 for layer in captions)!=2:
            raise ValueError(f"Missing native {mode}B left/right side-track labels")
        if mode==5 and {round(layer.matrix[-1]) for layer in captions if layer.matrix[-2]==0}!={-96,-159}:
            raise ValueError("The 5B central lane lost one of its two keys")
        if mode==8 and sum(layer.width==236 for layer in layers)!=2:
            raise ValueError("8B L/R trigger-guide strips are missing")
    return {"modes":list(counts),"glyphs":counts,"duration":2}


def verify_result_ranks(converter):
    intro = converter.clear_intro
    ranks = intro.ranks
    if ranks is None or ranks.fps!=30 or set(ranks.animations)!=set("SABC"):
        raise ValueError("Missing native S/A/B/C result animations")
    for grade,frames in ranks.animations.items():
        if len(frames)!=56 or ranks.frame(grade,56/30) is not frames[0]:
            raise ValueError(f"Wrong original {grade} result animation frame count or loop")
        if not all(frame.getchannel("A").getbbox() for frame in frames) or ranks.frame(grade,.3) is frames[0]:
            raise ValueError(f"Empty or stationary native {grade} result animation")
    shine = ranks.shine_layers(.25)
    if len(shine)!=2 or ranks.badge(.07) is None or "result_icn_perfect_shadow" not in intro.sprites:
        raise ValueError("Missing native rank highlight or perfect badge")
    crosses = [layer for layer in shine if layer.cross_amount is not None]
    if len(crosses)!=1 or not math.isclose(crosses[0].cross_amount,.05,abs_tol=1e-6) or not crosses[0].additive:
        raise ValueError("Native highlight needs its original tapered cross mask")
    if len(ranks.star_layers(1.3))!=5 or ranks.star_layers(3):
        raise ValueError("Native result stars did not follow their three-second timeline")
    if ranks.rank_widget.y!=22 or not math.isclose(ranks.rank_widget.width,424.575,abs_tol=.01):
        raise ValueError("Rank sprite does not use its native NGUI placement")
    badge = intro.sprites["result_icn_perfect_shadow"]
    if ranks.badge_widget is None or (ranks.badge_widget.x,ranks.badge_widget.y)!=(105,-140):
        raise ValueError("Perfect badge origin does not match its native result widget")
    burst_counts = sorted(len(emitter.particles) for emitter in ranks.emitters)
    if burst_counts!=[30,150] or any(emitter.delay!=.25 or not emitter.additive for emitter in ranks.emitters):
        raise ValueError("Missing a native perfect burst or animation event")
    early = tuple(ranks.layers("S",ACCENT_START-.01,True,badge))
    if len(early)!=1 or early[0].image is badge:
        raise ValueError("Badge or flash appeared before the rank reveal accent")
    for when,perfect,expected in ((.22,True,0),(.37,True,180),(.37,False,0),(.77,True,0)):
        layers = tuple(ranks.layers("S",ACCENT_START+when,perfect,badge))
        particles = tuple(layer for layer in layers if any(layer.image is emitter.image for emitter in ranks.emitters))
        if len(particles)!=expected or any(not layer.additive or layer.alpha<=0 for layer in particles):
            raise ValueError("Perfect result burst appeared at the wrong time or with the wrong blend mode")
        if any(layer.image is badge for layer in layers)!=perfect:
            raise ValueError("Perfect badge was shown for the wrong clear event")
    return {"fps":30,"frames":{key:len(frames) for key,frames in ranks.animations.items()},
            "star_layers":5,"perfect_bursts":burst_counts}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", type=Path)
    parser.add_argument("--report", type=Path, required=True)
    categories = {"gear": verify_gear, "note": verify_notes, "combo": verify_combo,
                  "judgement": verify_judgement, "coolbomb": verify_coolbomb}
    all_categories = (*categories,"sound")
    parser.add_argument("--category", choices=all_categories, nargs="+", default=all_categories)
    args = parser.parse_args()
    installation = manual_installation(args.game) if args.game else steam_installation()
    if installation is None:
        parser.error("DJMAX is not installed. Supply --game.")
    converter = Converter(installation.aa)
    args.report.parent.mkdir(parents=True, exist_ok=True)
    counts = Counter()
    failures = Counter()
    try:
        with args.report.open("x", encoding="utf-8") as report:
            def record(row):
                report.write(json.dumps(row, ensure_ascii=False)+"\n")
                report.flush()
                os.fsync(report.fileno())

            if "gear" in args.category:
                for name,verify in (("fever_hud",verify_fever_hud),("timing_hud",verify_timing_hud),
                                    ("pause_countdown",verify_pause_countdown),("stage_awards",verify_stage_awards),
                                    ("clear_intro",verify_clear_intro),("background",verify_background),
                                    ("game_over",verify_game_over),
                                    ("key_guide",verify_key_guide),("result_ranks",verify_result_ranks),
                                    ("mixed_decorations",verify_mixed_decorations)):
                    try:
                        record({"test":name,"result":"pass",**verify(converter)})
                    except Exception as error:
                        failures[name] += 1
                        record({"test":name,"result":"fail","error":f"{type(error).__name__}: {error}"})

            for category in args.category:
                if category == "sound":
                    verify_sounds(installation,record,counts,failures)
                    continue
                for asset in converter.catalog[category]:
                    for mode in SOURCE_MODES if category not in ("combo", "judgement") else (None,):
                        row = {"category": category, "asset": asset.name, "mode": mode}
                        counts[category] += 1
                        try:
                            parameters = (mode,) if mode is not None else ()
                            detail = categories[category](converter,asset.name,*parameters)
                            row.update(result="pass", **detail)
                        except Exception as error:
                            failures[category] += 1
                            row.update(result="fail", error=f"{type(error).__name__}: {error}")
                            print(json.dumps(row,ensure_ascii=False),flush=True)
                        record(row)
                print(f"Checked {category}: {counts[category]} cases",flush=True)
            record({"test": "summary", "counts": counts, "failures": failures})
    finally:
        converter.close()
    return bool(failures)


if __name__ == "__main__":
    raise SystemExit(main())
