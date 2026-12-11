"""The beatmap, scroll clock and input for the osu!mania skin test."""

from array import array
from bisect import bisect_right
from dataclasses import dataclass
from functools import cached_property
from io import BytesIO
from math import exp, pi, sin
from pathlib import Path
from sys import byteorder
from wave import open as wave_open
from zipfile import ZIP_DEFLATED, ZipFile


KEY_LABELS = {
    1: ("Space",), 2: ("F", "J"), 3: ("F", "Space", "J"),
    4: ("D", "F", "J", "K"), 5: ("D", "F", "Space", "J", "K"),
    6: ("S", "D", "F", "J", "K", "L"), 7: ("S", "D", "F", "Space", "J", "K", "L"),
    8: ("A", "S", "D", "F", "J", "K", "L", ";"), 9: ("A", "S", "D", "F", "Space", "J", "K", "L", ";"),
    10: ("A", "S", "D", "F", "V", "N", "J", "K", "L", ";"),
}
DEFAULT_SPEED = 8.0
SPEED_RANGE = (1.0, 40.0)
SPEED_STEP = 0.1
TITLE = "Respect2Mania Skin Check"
SAMPLE_RATE = 44100
BEAT_MS = 500
MEASURE_MS = 4 * BEAT_MS
SCROLL_TIME = 11485  # DrawableManiaRuleset.ComputeScrollTime numerator.
SCROLL_REFERENCE = 402  # Legacy default hit position in 480p units.
HIT_WINDOWS = (19.5, 49.5, 82.5, 112.5, 136.5, 173.5)  # lazer ManiaHitWindows at OD 5.
RELEASE_LENIENCE = 1.5
RESULT_ASSETS = ("300g", "300", "200", "100", "50", "0")
MISS = len(RESULT_ASSETS) - 1


def scroll_time(speed):
    """osu!lazer's reference travel time in milliseconds, before SV and skin scaling."""
    return SCROLL_TIME / speed


@dataclass(frozen=True)
class ManiaNote:
    lane: int
    start: int
    end: int | None = None


@dataclass(frozen=True)
class PracticeChart:
    keys: int
    notes: tuple[ManiaNote, ...]
    velocities: tuple[tuple[int, float], ...]
    duration: int

    @cached_property
    def speed_points(self):
        return tuple(time for time, _ in self.velocities)

    @cached_property
    def distances(self):
        totals = [0.0]
        for (start, speed), (end, _) in zip(self.velocities, self.velocities[1:]):
            totals.append(totals[-1] + (end-start) * speed)
        return tuple(totals)

    def distance_at(self, time):
        index = max(0, bisect_right(self.speed_points, time)-1)
        start, velocity = self.velocities[index]
        return self.distances[index] + (time-start)*velocity

    def y_at(self, event_time, time, hit_position, speed):
        distance = self.distance_at(event_time) - self.distance_at(time)
        return hit_position - distance * SCROLL_REFERENCE / scroll_time(speed)

    def osu(self):
        lines = ["osu file format v14", "", "[General]", "AudioFilename: check.wav", "Mode: 3", "",
                 "[Metadata]", f"Title:{TITLE}", "Artist:Respect2Mania", "Creator:Respect2Mania",
                 f"Version:{self.keys}K", "", "[Difficulty]", "HPDrainRate:5", f"CircleSize:{self.keys}",
                 "OverallDifficulty:5", "ApproachRate:5", "SliderMultiplier:1", "SliderTickRate:1", "",
                 "[TimingPoints]", f"0,{BEAT_MS},4,1,1,55,1,0"]
        for time, velocity in self.velocities[1:]:
            lines.append(f"{time},{-100/velocity:.9f},4,1,1,55,0,0")
        lines += ["", "[HitObjects]"]
        for note in self.notes:
            x = (2*note.lane+1)*256//self.keys
            if note.end is None:
                lines.append(f"{x},192,{note.start},1,0,1:1:1:55:normal-hitnormal.wav")
            else:
                lines.append(f"{x},192,{note.start},128,0,{note.end}:1:1:1:55:normal-hitnormal.wav")
        return "\n".join(lines) + "\n"


def practice_chart(keys):
    centre = (keys-1)//2
    inner_left = 2 if keys == 4 else min(1, keys-1)
    notes = [ManiaNote(0, 2000), ManiaNote(keys-1, 2500), ManiaNote(centre, 3000, 5750),
             ManiaNote(0, 3500), ManiaNote(keys-1, 3500), ManiaNote(inner_left, 4000),
             ManiaNote(max(0, keys-2), 4500), ManiaNote(0, 5000), ManiaNote(keys-1, 5500)]
    notes.extend(ManiaNote(lane, 6250+250*lane) for lane in range(keys))
    notes.extend((ManiaNote(centre, 8500, 10750), ManiaNote(keys-1, 9000, 10250),
                  ManiaNote(0, 9500), ManiaNote(0, 10500), ManiaNote(keys-1, 11250),
                  ManiaNote(0, 11250), ManiaNote(centre, 12000)))
    notes.sort(key=lambda note: (note.start, note.lane))
    # With fewer columns, a chord or an extra short note can land on an occupied lane.
    available = [0]*keys
    playable = []
    for note in notes:
        if note.start > available[note.lane]:
            playable.append(note)
            available[note.lane] = note.end or note.start
    return PracticeChart(keys, tuple(playable), ((0, 1), (4000, .5), (5000, 1.5), (6500, 1),
                                               (9000, .75), (11000, 1)), 13250)


def pulse(frequency, length, gain):
    return array("h", (int(gain * exp(-5*index/length) * sin(2*pi*frequency*index/SAMPLE_RATE))
                       for index in range(length)))


def practice_audio(chart):
    frames = chart.duration * SAMPLE_RATE // 1000
    beat = pulse(92, SAMPLE_RATE//6, 8250)
    accent = pulse(155, SAMPLE_RATE//7, 10500)
    offbeat = pulse(1400, SAMPLE_RATE//24, 1700)
    track = array("h", (0,))*frames
    for time in range(0, chart.duration, BEAT_MS//2):
        sound = accent if time % MEASURE_MS == 0 else beat if time % BEAT_MS == 0 else offbeat
        position = time*SAMPLE_RATE//1000
        track[position:position+len(sound)] = sound[:frames-position]
    return track, pulse(1000, SAMPLE_RATE//28, 8300)


def wave_bytes(samples):
    if byteorder != "little":
        samples = samples[:]
        samples.byteswap()
    sink = BytesIO()
    with wave_open(sink, "wb") as handle:
        handle.setparams((1, 2, SAMPLE_RATE, 0, "NONE", "not compressed"))
        handle.writeframes(samples.tobytes())
    return sink.getvalue()


def write_practice_chart(chart, path):
    path = Path(path).with_suffix(".osz")
    track, hit = practice_audio(chart)
    sink = BytesIO()
    with ZipFile(sink, "w", ZIP_DEFLATED) as archive:
        archive.writestr(f"{TITLE} [{chart.keys}K].osu", chart.osu())
        archive.writestr("check.wav", wave_bytes(track))
        archive.writestr("normal-hitnormal.wav", wave_bytes(hit))
    with path.open("xb") as output:
        try:
            output.write(sink.getbuffer())
            output.flush()
        except OSError:
            output.close()
            path.unlink(missing_ok=True)
            raise
    return path


@dataclass
class PracticeNote:
    note: ManiaNote
    head: int | None = None
    holding_since: float | None = None
    missed_at: float | None = None
    completion: float | None = None

    @property
    def pinned(self):
        return self.head is not None and self.head != MISS and self.missed_at is None


@dataclass(frozen=True)
class PracticeHit:
    lane: int
    time: float
    offset: float | None
    result: int


def hit_result(offset):
    return next((i for i, limit in enumerate(HIT_WINDOWS) if abs(offset) <= limit), None)


class PracticeState:
    def __init__(self, chart):
        self.chart = chart
        self.notes = tuple(PracticeNote(note) for note in chart.notes)
        self.time = 0.0
        self.pressed = set()
        self.released = {}
        self.explosions = {}
        self.hold_lights = {}
        self.last_hit = None
        self.combo = 0
        self.combo_at = 0
        self.combo_before_break = 0
        self.health = 1.0

    def judge(self, lane, result, when, offset=None, hold=False):
        self.last_hit = PracticeHit(lane, when, offset, result)
        self.combo_at = when
        if result == MISS:
            if self.combo:
                self.combo_before_break = self.combo
            self.combo = 0
        else:
            self.combo += 1
            self.combo_before_break = 0
            self.explosions[lane] = when
        health_change = (.003, .0025, .002, 0, -.0096, -.045 if not hold else -.0225)
        self.health = max(0, min(1, self.health + health_change[result]))
        return result != MISS

    def advance(self, time):
        self.time = max(time, self.time)
        pending = []
        late = HIT_WINDOWS[MISS-1]
        for state in self.notes:
            note = state.note
            if state.head is None and self.time > note.start+late:
                pending.append((note.start+late, note.lane, False, state))
            if note.end is not None and state.completion is None and self.time > note.end+late*RELEASE_LENIENCE:
                pending.append((note.end+late*RELEASE_LENIENCE, note.lane, True, state))
        for when, lane, tail, state in sorted(pending, key=lambda expiry: expiry[:3]):
            self.judge(lane, MISS, when, hold=state.note.end is not None)
            if tail:
                state.completion = when
                if state.holding_since is not None:
                    self.hold_lights[lane] = state.holding_since, when
                state.holding_since = None
            else:
                state.head = MISS
                if state.note.end is None:
                    state.completion = when
            if state.missed_at is None:
                state.missed_at = when

    def press(self, lane, time):
        self.advance(time)
        if lane in self.pressed:
            return False
        self.pressed.add(lane)
        self.released.pop(lane, None)
        for state in self.notes:
            note = state.note
            if note.lane != lane or state.completion is not None:
                continue
            offset = self.time-note.start
            if note.end is not None and -HIT_WINDOWS[MISS] <= offset and self.time <= note.end+HIT_WINDOWS[MISS-1]:
                state.holding_since = self.time
                self.hold_lights[lane] = self.time, None
            if state.head is not None:
                continue
            result = hit_result(offset)
            if result is None:
                return False
            state.head = result
            if result == MISS:
                state.missed_at = self.time
            if note.end is None:
                state.completion = self.time
            return self.judge(lane, result, self.time, offset, hold=note.end is not None)
        return False

    def release(self, lane, time):
        self.advance(time)
        if lane not in self.pressed:
            return False
        self.pressed.remove(lane)
        self.released[lane] = self.time
        for state in self.notes:
            if state.note.lane != lane or state.holding_since is None:
                continue
            self.hold_lights[lane] = state.holding_since, self.time
            state.holding_since = None
            offset = self.time-state.note.end
            result = hit_result(offset/RELEASE_LENIENCE)
            if result is None:
                if state.missed_at is None:
                    state.missed_at = self.time
                    self.combo_before_break = self.combo
                    self.combo = 0
                    self.combo_at = self.time
                return False
            if state.missed_at is not None:
                result = max(MISS-1, result)
            state.completion = self.time
            if result == MISS and state.missed_at is None:
                state.missed_at = self.time
            return self.judge(lane, result, self.time, offset, hold=True)
        return False
