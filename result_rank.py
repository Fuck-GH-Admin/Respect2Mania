"""Read the original result rank frames, reveal flash and perfect badge."""

from dataclasses import dataclass
from math import isfinite
from struct import unpack_from

from PIL import Image

from converter import dereference, scripts, walk
from result_particles import PerfectEmitter, extract_perfect_emitters
from source_preview import Layer, Scene, decode_scene, stage_matrices
from unity_curves import sample

# The single-player result recordings show the main flash and perfect badge
# starting about eight tenths of a second after the rotating rank first appears.
ACCENT_START = .8
GRAPH_START_DELAY = .25
GRAPH_ROTATIONS_PER_SECOND = .7
RATE_FINISH_DELAY = .55
RESULT_ITEM_SPACING = .1
SCORE_ROLL_SECONDS = 1.0


@dataclass(frozen=True)
class ResultFill:
    duration: float
    keys: tuple

    def progress(self, time, duration):
        phase = min(1, max(0, time / duration)) if duration else float(time >= 0)
        return min(1, max(0, sample(self.keys, phase)))


@dataclass(frozen=True)
class ResultRing:
    backdrop: ResultFill
    perfect: ResultFill
    other_hits: ResultFill

    def color_shares(self, counts):
        total = sum(counts)
        return (counts[0] / total, counts[1] / total) if total else (0, 0)

    def score_start(self, counts):
        return (GRAPH_START_DELAY + self.backdrop.duration + sum(self.color_shares(counts)) / GRAPH_ROTATIONS_PER_SECOND
                + 3 * RESULT_ITEM_SPACING)

    def rank_start(self, counts):
        return self.score_start(counts) + SCORE_ROLL_SECONDS

    def score_progress(self, counts, time):
        phase = min(1, max(0, (time - self.score_start(counts)) / SCORE_ROLL_SECONDS))
        return 1 - (1 - phase) ** 2

    def reveal(self, counts, time):
        elapsed = time - GRAPH_START_DELAY
        backdrop = self.backdrop.progress(elapsed, self.backdrop.duration)
        elapsed -= self.backdrop.duration
        perfect_share, other_share = self.color_shares(counts)
        perfect_time = perfect_share / GRAPH_ROTATIONS_PER_SECOND
        other_time = other_share / GRAPH_ROTATIONS_PER_SECOND
        perfect = perfect_share * self.perfect.progress(elapsed, perfect_time)
        other = other_share * self.other_hits.progress(elapsed - perfect_time, other_time)
        rate = min(1, max(0, elapsed / (perfect_time + other_time + RATE_FINISH_DELAY)))
        return backdrop, perfect, other, rate


@dataclass(frozen=True)
class ResultWidget:
    x: float
    y: float
    width: float
    height: float

    def layer(self, image, opacity=1, zoom=1):
        width,height = self.width*zoom,self.height*zoom
        return Layer(0,(1,0,0,1,self.x,self.y),image,-width/2,height/2,width,height,opacity)


@dataclass(frozen=True)
class ResultRanks:
    animations: dict[str,tuple[Image.Image,...]]
    fps: int
    shine: Scene | None
    stars: Scene | None
    badge_opacity: tuple
    badge_scale: tuple
    rank_widget: ResultWidget
    badge_widget: ResultWidget | None
    emitters: tuple[PerfectEmitter,...]
    ring: ResultRing | None = None

    def frame(self, rank, time):
        frames = self.animations.get(rank)
        return frames[int(time*self.fps)%len(frames)] if frames and time>=0 else None

    def shine_layers(self, time):
        if self.shine and 0<=time<self.shine.clips[0].duration:
            return tuple(layer for layer in self.shine.layers(time)
                         if layer.cross_amount is None or layer.cross_amount>0)
        return ()

    def star_layers(self, time):
        if self.stars and 0<=time<self.stars.clips[0].duration:
            return tuple(layer for layer in self.stars.layers(time) if any(layer.tint))
        return ()

    def badge(self, time):
        if time<0 or not self.badge_opacity or not self.badge_scale:
            return None
        return sample(self.badge_opacity,time),sample(self.badge_scale,time)["x"]

    def layers(self, grade, time, perfect, badge_image, *, native_timing=False):
        if (image := self.frame(grade,time)) is not None:
            yield self.rank_widget.layer(image)
        accent_time = time if native_timing else time-ACCENT_START
        yield from self.shine_layers(accent_time)
        if grade=="S":
            yield from self.star_layers(accent_time)
        if perfect:
            for emitter in self.emitters:
                yield from emitter.layers(accent_time)
            if self.badge_widget and badge_image is not None and (pose := self.badge(accent_time)):
                opacity,zoom = pose
                if opacity>0 and zoom>0:
                    yield self.badge_widget.layer(badge_image,opacity,zoom)


def read_result_widget(components, matrices, reference):
    for script,part in scripts(components):
        if script!="UISprite":
            continue
        reader = part.deref()
        header = reader.parse_as_dict(check_read=False)
        offset = 32+((len(header["m_Name"].encode("utf-8"))+3)&~3)
        pivot,width,height = unpack_from("<3i",reader.get_raw_data(),offset+100)
        matrix = matrices[header["m_GameObject"]["m_PathID"]]
        scale = reference[0]
        if pivot==4 and 0<width<=2048 and 0<height<=2048 and scale>0:
            return ResultWidget((matrix[-2]-reference[-2])/scale,(matrix[-1]-reference[-1])/scale,
                                width*matrix[0]/scale,height*matrix[3]/scale)
    return None


def read_result_fill(components):
    pointer = next(part for name, part in scripts(components) if name == "jq")
    reader = pointer.deref()
    raw = reader.get_raw_data()
    header = reader.parse_as_dict(check_read=False)
    offset = 32 + ((len(header["m_Name"].encode("utf-8")) + 3) & ~3)
    method, style, count = unpack_from("<3i", raw, offset)
    pos = offset + 12
    end = pos + 28 * count
    # The native jq fields start with the NGUI tween's AnimationCurve.
    if method or style or not 2 <= count <= 16 or end + 28 > len(raw):
        raise ValueError("Unsupported result fill tween")
    keys = []
    for index in range(count):
        time, value, incoming, outgoing, weighted, in_weight, out_weight = unpack_from("<4fi2f", raw, pos + 28 * index)
        if not all(map(isfinite, (time, value, incoming, outgoing, in_weight, out_weight))):
            raise ValueError("Invalid result fill curve")
        keys.append(dict(time=time, value=value, inSlope=incoming, outSlope=outgoing,
                         weightedMode=weighted, inWeight=in_weight, outWeight=out_weight))
    times = tuple(key["time"] for key in keys)
    delay, _, duration = unpack_from("<fif", raw, end + 16)
    if (times[0] != 0 or times[-1] != 1 or any(a >= b for a, b in zip(times, times[1:]))
            or delay != 0 or not 0 < duration <= 5):
        raise ValueError("Unsupported result fill timing")
    return ResultFill(duration, tuple(keys))


def read_result_ring(nodes, ring):
    return ResultRing(*(read_result_fill(nodes[(*ring, label)])
                        for label in ("ranking_bg", "ranking_prog_y", "ranking_prog_r")))


def read_result_ranks(file):
    from countdown import read_atlas, read_optional

    root = next((reader for reader in file.objects.values()
                 if reader.type.name=="GameObject" and reader.peek_name()=="MaingameResultScene"),None)
    if root is None:
        return None
    root_ptr = dereference(file,{"m_FileID":0,"m_PathID":root.path_id})
    result_path = ("MaingameResultScene","ResultView")
    ring = (*result_path,"GraphParent","Rank")
    prefix = (*ring,"ranking")
    perfect_path = (*result_path,"Perfect")
    nodes = dict(walk(root_ptr))
    matrices,_ = stage_matrices(root_ptr)
    ring_transform = next((part for part in nodes.get((*ring,"ranking_bg"),()) if part.type.name=="Transform"),None)
    if not ring_transform:
        return None
    reference = matrices[ring_transform.m_PathID]
    rank_components = nodes.get((*prefix,"rank_anim"),())
    rank_widget = read_result_widget(rank_components,matrices,reference)
    if rank_widget is None:
        return None
    fps = 30
    for component in rank_components:
        if component.type.name != "MonoBehaviour":
            continue
        reader = component.deref()
        header = reader.parse_as_dict(check_read=False)
        script = dereference(file,header.get("m_Script"))
        if script and script.deref_parse_as_object().m_ClassName=="UISpriteAnimation":
            raw = reader.get_raw_data()
            payload = 32+((len(header["m_Name"].encode("utf-8"))+3)&~3)
            fps, = unpack_from("<i",raw,payload+4)
            break
    if not 0<fps<=120:
        return None
    names = {f"{index:05d}" for index in range(1,160)}
    grades = {}
    for grade in "SABC":
        material = f"rank_{grade.lower()}_big_res"
        images = read_atlas(file,material,{"00000"},names,max_size=220)
        if images:
            grades[grade] = tuple(images[name] for name in sorted(images))
    if not grades:
        return None
    shine = read_rank_effect(nodes.get((*prefix,"rank_shine"),()))
    stars = read_rank_effect(nodes.get((*prefix,"fake_particle"),()))
    perfect = next((reader for reader in file.objects.values()
                    if reader.type.name=="AnimationClip" and reader.peek_name()=="GoodRecordP1Anim"),None)
    match = perfect.parse_as_dict() if perfect else {}
    alpha = next((entry["curve"]["m_Curve"] for entry in match.get("m_FloatCurves",())
                  if entry["path"]=="icn" and entry["attribute"]=="alpha"),())
    scale = next((entry["curve"]["m_Curve"] for entry in match.get("m_ScaleCurves",()) if entry["path"]=="icn"),())
    badge_widget = read_result_widget(nodes.get((*perfect_path,"icn"),()),matrices,reference)
    play_event = next((event["time"] for event in match.get("m_Events",()) if event["functionName"]=="Play"),None)
    emitters = ()
    if play_event is not None:
        emitter_nodes = (parts for path,parts in nodes.items() if path[:len(perfect_path)]==perfect_path)
        emitters = read_optional(emitter_nodes,lambda parts: extract_perfect_emitters(
            parts,matrices,reference,play_event)) or ()
    ring_timing = read_optional(nodes, lambda source: read_result_ring(source, ring))
    return ResultRanks(grades,fps,shine,stars,tuple(alpha),tuple(scale),rank_widget,badge_widget,emitters,ring_timing)


def read_rank_effect(components):
    animation = next((part for part in components if part.type.name=="Animation"),None)
    if not animation:
        return None
    binding = animation.deref_parse_as_object()
    clip = binding.m_Animation or next((entry for entry in binding.m_Animations if entry),None)
    if not clip:
        return None
    raw = clip.deref_parse_as_dict()
    for curve in raw["m_FloatCurves"]:
        name = curve["attribute"]
        if name=="material._Amount":
            curve["attribute"] = "cross_amount"
        elif name.startswith("material._TintColor."):
            curve["attribute"] = name.replace("material._TintColor.","m_Color.")
    transform = next(part for part in components if part.type.name=="Transform")
    scene = decode_scene(transform.deref_parse_as_object().m_GameObject,
                         clip_sets={animation.m_PathID:[(raw,None)]})
    return scene if scene.clips else None
