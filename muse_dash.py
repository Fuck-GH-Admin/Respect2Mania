"""Sample the shared Legacy Animation that switches Muse Dash Gear characters."""

from collections import defaultdict
from dataclasses import dataclass
from functools import lru_cache
from math import ceil, floor
from random import Random

from converter import dereference


PRESS, HOLD, RELEASE = range(3)
ATTACK = ("muse_dash_attack", 0)
RUN = ("muse_dash_run", 0)


@dataclass(frozen=True)
class ButtonClip:
    switches: tuple[tuple[int, bool], ...]
    duration: int
    loop: bool

    def sample(self, start, end, enabled, changed):
        elapsed = end-start
        if self.loop and elapsed >= self.duration:
            cycles,elapsed = divmod(elapsed,self.duration)
            start += cycles*self.duration
            enabled,changed = self.switches[0][1],start
        for offset,value in self.switches:
            if offset > elapsed:
                break
            if value != enabled:
                enabled,changed = value,start+offset
        return enabled,changed


@dataclass(frozen=True)
class SharedButton:
    tracks: tuple[int, ...]
    sample_rate: float
    clips: tuple[ButtonClip, ...]

    def frame(self, time):
        return max(0,floor(time*self.sample_rate+1e-7))

    @lru_cache(maxsize=8)
    def playback(self, intervals):
        edges = defaultdict(dict)
        for track,down,up in intervals:
            if track not in self.tracks:
                continue
            first = ceil(down*self.sample_rate-1e-7)
            edges[first][track] = PRESS
            if up is not None:
                last = max(first+1,ceil(up*self.sample_rate-1e-7))
                edges[last].setdefault(track,RELEASE)
        frames = iter(sorted(edges))
        edge_frame = next(frames,None)
        start,phase,ready = 0,None,None
        press_duration = max(1,self.clips[PRESS].duration)
        pending = set()
        playback = []
        while edge_frame is not None or ready is not None:
            frame = min(value for value in (edge_frame,ready) if value is not None)
            changes = edges.get(frame,{})
            if frame == edge_frame:
                edge_frame = next(frames,None)
            for track in self.tracks:
                if (edge := changes.get(track)) is not None:
                    if edge == PRESS:
                        pending.add(track)
                    else:
                        pending.discard(track)
                    # Calling Play on the running clip keeps its original start time.
                    if edge != phase or frame >= start+max(1,self.clips[edge].duration):
                        start,phase = frame,edge
                if track in pending and (phase != PRESS or frame >= start+press_duration):
                    pending.discard(track)
                    if phase != HOLD:
                        start,phase = frame,HOLD
            # Animation properties are sampled after the button update for this frame.
            if phase is not None and start == frame:
                playback.append((frame,phase))
            ready = max(frame+1,start+press_duration) if pending else None
        return tuple(playback)

    def pose(self, time, intervals):
        frame = self.frame(time)
        start,phase = 0,None
        enabled,changed = False,0
        for switch,next_phase in self.playback(intervals):
            if switch > frame:
                break
            if phase is not None:
                enabled,changed = self.clips[phase].sample(start,switch-1,enabled,changed)
            start,phase = switch,next_phase
        if phase is not None:
            enabled,changed = self.clips[phase].sample(start,frame,enabled,changed)
        return enabled,changed


@dataclass(frozen=True)
class MuseDash:
    button: SharedButton
    characters: tuple[tuple[int, ...], ...]
    seed: int

    def apply(self, state, events, time, intervals, measure):
        attacking,changed = self.button.pose(time,tuple(intervals))
        age = max(0,time-changed/self.button.sample_rate)+1e-9
        if attacking:
            events[ATTACK] = age
        elif measure is None:
            events[RUN] = age
        generator = Random(self.seed+changed)
        for run,*attacks in self.characters:
            active = generator.choice(attacks) if attacking else run
            for node in (run,*attacks):
                state[node]["m_IsActive"] = node == active


def read_shared_button(animation, controller_paths, tracks):
    file = animation.deref().assets_file
    clips = {}
    phases = {"in":PRESS,"loop":HOLD,"out":RELEASE}
    for ref in animation.deref_parse_as_dict()["m_Animations"]:
        raw = dereference(file,ref).deref_parse_as_dict()
        phase = phases.get(raw["m_Name"].casefold().removeprefix("gearmusedashbtn"))
        if phase is None:
            continue
        rate = raw["m_SampleRate"]
        curves = {curve["path"]:tuple((round(key["time"]*rate),bool(key["value"]))
                                      for key in curve["curve"]["m_Curve"])
                  for curve in raw["m_FloatCurves"] if curve["attribute"]=="m_Enabled"}
        if not controller_paths.issubset(curves) or len({curves[path] for path in controller_paths})!=1:
            raise ValueError("Muse Dash 角色启用曲线与共用按键动画不匹配。")
        switches = curves[next(iter(controller_paths))]
        clips[phase] = rate,ButtonClip(switches,switches[-1][0],phase==HOLD)
    rate,press = clips[PRESS]
    if not clips[HOLD][1].duration or any(source_rate!=rate for source_rate,_ in clips.values()):
        raise ValueError("Muse Dash 共用按键动画的帧率或循环时长有误。")
    return SharedButton(tracks,rate,(press,clips[HOLD][1],clips[RELEASE][1]))
