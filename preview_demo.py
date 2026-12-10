"""An authored sequence for inspecting the source appearance."""

from dataclasses import dataclass, replace
from enum import IntEnum
from math import ceil

from chart_clock import ChartClock
from converter import SIDE_TRACKS


DEMO_BPM = 120
SECONDS_PER_MEASURE = 4 * 60 / DEMO_BPM
DEMO_TICKS_PER_MEASURE = 192
DEMO_TICKS_PER_SECOND = DEMO_TICKS_PER_MEASURE / SECONDS_PER_MEASURE
# The default scroll mode scales distance per chart tick by 35 over the
# integer header BPM. A displayed speed of 1.0 stores ten speed units.
SCROLL_UNITS_PER_SPEED = 35 * 10 * DEMO_TICKS_PER_SECOND / int(DEMO_BPM)
DEFAULT_SCROLL_SPEED = 6.0
SCROLL_UNITS_PER_SECOND = DEFAULT_SCROLL_SPEED * SCROLL_UNITS_PER_SPEED
CONSTANT_CLOCK = ChartClock(((0,DEMO_BPM),),DEMO_TICKS_PER_MEASURE)
# The preview chart changes tempo on measure lines while the keys are held.
DEMO_CLOCK = ChartClock(((0,DEMO_BPM),(4,180),(20/3,DEMO_BPM)),DEMO_TICKS_PER_MEASURE)
# Track 1 video cue in the authored chart. The loading still uses a separate sample.
DEMO_BGA_START = DEMO_CLOCK.time_at(96)
# The game compares the remaining chart ticks to 1.5 times the header tick rate.
SIDE_WARNING_LEAD = 1.5
# A full charge is 46 MAX 100% taps. Sustained hold ticks contribute half.
FEVER_FULL_TAPS = 46
FEVER_CHARGE_TARGET = FEVER_FULL_TAPS*20
# Measured at the original EXTENSION 2 life bar. The game's grade table is supplied at login.
DEMO_BREAK_DAMAGE = .0625
DEMO_MAX_RECOVERY = .005
MAX_SCORE = 1_000_000
CONTINUE_PENALTY = 10_000
# Result timings sampled from the transition after STAGE CLEAR.
RESULT_REVEAL_SECONDS = 3.45
RANK_REVEAL_SECONDS = RESULT_REVEAL_SECONDS+.10


def fever_multiplier(level):
    return min(5,max(1,level))


@dataclass(frozen=True)
class HoldEnding:
    key_up: float
    judgement_at: float
    result: str


@dataclass(frozen=True)
class TimingInput:
    time: float
    grade: int
    offset: float | None


@dataclass(frozen=True)
class Cue:
    track: int
    start: float
    end: float
    result: str
    hold: bool = False
    ending: HoldEnding | None = None
    missed_at: float | None = None
    timing_offset: float | None = None
    late_key: tuple[float, float] | None = None

    @property
    def key_up(self):
        return self.ending.key_up if self.ending else self.end

    @property
    def key_times(self):
        if self.missed_at is not None:
            return self.late_key
        if self.result != "break":
            return self.start,self.key_up
        return None

    def held_age(self, time):
        return time-self.start if self.hold and self.missed_at is None and self.start <= time < self.key_up else None

    def dropped(self, time):
        return ((self.missed_at is not None and time >= self.start)
                or bool(self.ending and self.ending.result == "break" and time >= self.ending.judgement_at))

    def position(self, time, *, scroll_rate=SCROLL_UNITS_PER_SECOND, drop_exit=0, clock=CONSTANT_CLOCK):
        """Return the head offset and visible tail span in stage units."""
        dropped = self.dropped(time)
        visible_until = min(self.end,self.ending.judgement_at) if self.ending else self.end
        if not dropped and (time >= visible_until or (time >= self.start and not self.hold)):
            return None
        scale = scroll_rate / clock.initial_rate
        tick,end = clock.tick_at(time),clock.tick_at(self.end)
        start = clock.tick_at(self.start)
        if dropped:
            if (end-tick)*scale <= -drop_exit:
                return None
            if self.missed_at is None and self.ending:
                # Missed heads retain the chart start. A broken hold drops from
                # the whole chart tick stored when its release was judged.
                released_tick = int(clock.tick_at(self.ending.judgement_at)+.5)
                start = max(start,min(end,released_tick))
            return (start-tick)*scale,(end-start)*scale
        head = max(0,start-tick)*scale
        span = (end-max(tick,start))*scale if self.hold else None
        return head,span

    def hit_samples(self, clock=CONSTANT_CLOCK):
        if self.missed_at is not None:
            yield self.missed_at,"max1" if self.track in SIDE_TRACKS else "break",0
            return
        yield self.start,self.result,1 if self.hold else 2
        if self.hold:
            tail = self.ending
            when,result = (tail.judgement_at,tail.result) if tail else (self.end,self.result)
            cutoff = min(self.end,self.key_up)
            finish = when if result not in ("break","max1") else None
            for time in clock.sustain_times(self.start,self.end,cutoff,finish):
                if when is not None and time > when:
                    yield when,result,2
                    when = None
                yield time,self.result,1
            if when is not None:
                yield when,result,2

    def scoring_samples(self):
        """A long note scores at its head and tail, independently of combo ticks."""
        if self.missed_at is not None:
            grade = 1 if self.track in SIDE_TRACKS else 0
            yield self.missed_at,grade
            if self.hold:
                yield max(self.end,self.missed_at),grade
            return
        yield self.start,judgement_grade(self.result)
        if self.hold:
            tail = self.ending
            yield (tail.judgement_at,judgement_grade(tail.result)) if tail else (self.end,judgement_grade(self.result))


def cues(tracks, side_tracks=(), profile="mixed"):
    sequence = [
        Cue(tracks[index % len(tracks)], start, start+(length or .13), result, bool(length),
            timing_offset=-2.5 if result=="max80" else None)
        for index,start,length,result in (
            (0,1.15,0,"max"), (1,1.5,1.38,"max"), (2,1.9,0,"max"),
            (3,2.3,0,"max"), (0,2.65,0,"max"), (2,3.12,1.18,"max"),
            (3,3.51,0,"max80"), (4,3.51,0,"max"),
            (5,4.58,.84,"max"), (6,4.58,.84,"max"), (7,5.27,0,"max"),
        )
    ]
    if profile == "failure":
        misses = []
        for index in range(18):
            start = round(3.2+index*.22,2)
            misses.append(Cue(tracks[index%len(tracks)],start,start+.13,"max",missed_at=start+.08))
        return tuple(sequence[:4]+misses)
    sequence.extend((
        Cue(tracks[1],5.59,6.00,"max",True,missed_at=5.68,late_key=(5.75,5.94)),
        Cue(tracks[0],6.08,7.18,"max",True),
    ))
    for track,start,opposite_button in zip(SIDE_TRACKS,(7.42,8.66),(tracks[-1],tracks[0])):
        if track in side_tracks:
            sequence.append(Cue(track,start,start+.76,"max",True))
            sequence.append(Cue(opposite_button,start+.29,start+.42,"max"))
    for index in range(35):
        start = 10.68+index
        sequence.append(Cue(tracks[(index+1)%len(tracks)],start,start+.90,"max",True))
        sequence.append(Cue(tracks[(index+2)%len(tracks)],start+.33,start+.46,"max"))
        sequence.append(Cue(tracks[(index+3)%len(tracks)],start+.71,start+.84,"max"))
    if SIDE_TRACKS[1] in side_tracks:
        sequence.append(Cue(SIDE_TRACKS[1],45.64,46.60,"max",True,missed_at=45.70))
    sequence.extend((
        Cue(tracks[1],47.63,48.8,"max",True,HoldEnding(47.9,47.9,"break")),
        Cue(tracks[-1],48.28,48.41,"max"),
        Cue(tracks[2],49.05,50.2,"max",True,HoldEnding(50.72,50.46,"max1")),
        Cue(tracks[0],50.91,51.04,"max"),
    ))
    for index in range(7):
        time = 51.25+index*.23
        offset = -7.5 if index%2 else 7.5
        sequence.append(Cue(tracks[index%len(tracks)],time,time+.12,"max30",timing_offset=offset))
    if profile == "perfect":
        return tuple(replace(cue,result="max",ending=None,missed_at=None,timing_offset=None,late_key=None)
                     for cue in sequence)
    if profile == "maxcombo":
        for index,cue in enumerate(sequence):
            if cue.track not in SIDE_TRACKS and cue.missed_at is not None:
                sequence[index] = replace(cue,missed_at=None,late_key=None)
            elif cue.ending and cue.ending.result == "break":
                sequence[index] = replace(cue,ending=None)
    return tuple(sequence)


def side_warnings(sequence, time, clock=CONSTANT_CLOCK):
    warnings = {}
    for cue in sequence:
        if cue.track not in SIDE_TRACKS:
            continue
        head_tick = int(clock.tick_at(cue.start)+.5)
        launch_tick = max(0,ceil(head_tick-SIDE_WARNING_LEAD*clock.initial_rate))
        start = clock.time_at(launch_tick)
        if time >= start:
            warnings[cue.track] = time-start
    return warnings


def judgement_grade(result):
    if result in ("max","max100"):
        return 100
    return 0 if result == "break" else int(result[3:])


def timing_input(time, result, deviation=None):
    grade = judgement_grade(result)
    if grade == 100 and deviation is None:
        deviation = 0
    return TimingInput(time,grade,deviation)


def timing_inputs(sequence, time):
    samples = []
    for cue in sequence:
        if cue.start > time:
            break
        if cue.missed_at is not None:
            if cue.missed_at <= time:
                result = "max1" if cue.track in SIDE_TRACKS else "break"
                samples.append(timing_input(cue.missed_at,result))
            continue
        samples.append(timing_input(cue.start,cue.result,cue.timing_offset))
        if cue.hold:
            tail = cue.ending
            when = tail.judgement_at if tail else cue.end
            if when <= time:
                # The hold-end callback supplies a grade without input timing.
                samples.append(TimingInput(when,judgement_grade(tail.result if tail else cue.result),None))
    return sorted(samples,key=lambda item:item.time)


@dataclass(frozen=True)
class DemoFever:
    level: int
    age: float | None
    progress: float
    gear_age: float | None


class DemoEvent(IntEnum):
    SET_FEVER = 0
    JUDGEMENT = 1
    PAUSE = 2


@dataclass
class DemoFrame:
    keys: dict
    hits: dict
    judgement: tuple[str, float] | None
    combo: tuple[int,float,float]
    fever: DemoFever | None
    score: int
    rate: float
    best_combo: int
    breaks: int
    scoring_counts: tuple[int,int,int]
    health_changes: tuple[tuple[float,float], ...]

    @property
    def clear_event(self):
        if self.breaks or not self.best_combo:
            return None
        if self.rate == 100:
            return "perfect"
        return "maxcombo"

    @property
    def grade(self):
        return next((grade for minimum,grade in ((97,"S"),(90,"A"),(80,"B")) if self.rate>=minimum),"C")

    def final_score(self, continued):
        return max(0,self.score-CONTINUE_PENALTY) if continued else self.score

    def result_reveal(self, time, continued):
        def progress(start,length):
            return max(0,min(1,(time-start)/length))

        disc = progress(.1,.50)
        ring = 1-(1-progress(.70,1.40))**2
        rate = self.rate*progress(.65,1.98)
        score = round(self.final_score(continued)*(1-(1-progress(2.43,1.02))**2))
        return disc,ring,rate,score


def record_health(changes, when, result):
    previous = changes[-1][1] if changes else 1
    if result=="break":
        value = max(0,previous-DEMO_BREAK_DAMAGE)
    elif result in ("max","max100","max90"):
        value = min(1,previous+DEMO_MAX_RECOVERY*judgement_grade(result)/100)
    else:
        return
    if value!=previous:
        if changes and changes[-1][0]==when:
            changes.pop()
        if value!=(changes[-1][1] if changes else 1):
            changes.append((when,value))


def frame_at(sequence, time, fever_changes=(), loop_start=0, combo_duration=1.0, *, auto_fever=False,
             clock=CONSTANT_CLOCK, fever_stops=()):
    keys,hits = {},{}
    judgement = None
    count,combo_age,best_combo,breaks = 0,0,0,0
    charge,fever_level,fever_transition,gear_transition = 0,0,None,None
    first_flash = last_flash = None
    events = [(when,DemoEvent.PAUSE,0) for when in fever_stops if when <= time]
    if not auto_fever:
        events.extend((when-loop_start,DemoEvent.SET_FEVER,level) for when,level in fever_changes
                      if when-loop_start <= time)
    health_changes = []
    judged = grade_sum = 0
    scoring_counts = [0,0,0]
    total = sum(1+cue.hold for cue in sequence)
    for cue in sequence:
        if cue.start > time:
            break
        timed_out = (cue.ending.judgement_at if cue.ending and cue.ending.result == "max1"
                     and (cue.ending.judgement_at < cue.key_up or cue.result != "max1") else None)
        events.extend((when,DemoEvent.JUDGEMENT,(cue.track,result,weight,cue.missed_at is None and when != timed_out))
                      for when,result,weight in cue.hit_samples(clock) if when <= time)
        for when,grade in cue.scoring_samples():
            if when <= time:
                judged += 1
                grade_sum += grade
                scoring_counts[0 if grade == 100 else 1 if grade else 2] += 1
        if cue.track not in SIDE_TRACKS and (key_times := cue.key_times):
            down,up = key_times
            if time >= down:
                keys[cue.track] = ("press",time-down) if time < up else ("release",time-up)
    events.sort(key=lambda event:event[:2])
    for index,(when,event,payload) in enumerate(events):
        if event != DemoEvent.JUDGEMENT:
            if bool(payload) != bool(fever_level):
                gear_transition = when
            if payload != fever_level:
                fever_level,fever_transition = payload,when
            continue
        track,result,weight,contact = payload
        elapsed = time-when
        judgement = result,elapsed
        record_health(health_changes,when,result)
        if result == "break":
            hits.pop(track,None)
            count = 0
            breaks += 1
            first_flash = last_flash = None
            if fever_level:
                fever_level,fever_transition,gear_transition = 0,when,when
        else:
            count += fever_multiplier(fever_level)
            best_combo = max(best_combo,count)
            if auto_fever and result in ("max","max100","max90","max80","max70","max60"):
                grade = judgement_grade(result)//10
                charge += weight*grade
            if last_flash is None or when-last_flash >= combo_duration:
                first_flash = when
            last_flash = when
            combo_age = elapsed
            if contact:
                hits[track] = judgement
            else:
                hits.pop(track,None)
        # The stage checks for an upgrade after the judgments in its update.
        if auto_fever and charge >= FEVER_CHARGE_TARGET and (
            index+1 == len(events) or events[index+1][:2] != (when,DemoEvent.JUDGEMENT)
        ):
            fever_level = min(6,max(2,fever_level+1))
            charge = 0
            fever_transition = gear_transition = when
    title_age = time-first_flash if first_flash is not None else 0
    age = time-fever_transition if fever_transition is not None else None
    gear_age = time-gear_transition if gear_transition is not None else None
    fever = DemoFever(fever_level,age,charge/FEVER_CHARGE_TARGET,gear_age) if auto_fever or fever_changes else None
    score = MAX_SCORE*grade_sum//(100*total) if total else 0
    rate = grade_sum/judged if judged else 0
    return DemoFrame(keys,hits,judgement,(count,combo_age,title_age),fever,score,rate,best_combo,breaks,
                     tuple(scoring_counts),tuple(health_changes))
