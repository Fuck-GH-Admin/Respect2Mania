"""Map the preview's song time to the tick space used by DJMAX."""

from bisect import bisect_left, bisect_right
from dataclasses import dataclass
from math import isfinite


@dataclass(frozen=True)
class TempoSegment:
    time: float
    tick: float
    rate: float

    @property
    def hold_step(self):
        return int(self.rate / 9)


class ChartClock:
    def __init__(self, tempos, ticks_per_measure=192):
        if ticks_per_measure <= 0:
            raise ValueError("A measure must contain at least one tick")
        self.ticks_per_measure = ticks_per_measure
        segments = []
        for time, bpm in tempos:
            if (not isfinite(time) or not isfinite(bpm) or bpm <= 0
                    or (time <= segments[-1].time if segments else time != 0)):
                raise ValueError("Tempo changes must start at zero and increase, with positive BPMs")
            tick = self.project(segments[-1], time) if segments else 0
            segments.append(TempoSegment(time, tick, ticks_per_measure * bpm / 240))
        if not segments:
            raise ValueError("The chart needs an initial tempo")
        self.segments = tuple(segments)
        self.times = tuple(segment.time for segment in segments)
        self.ticks = tuple(segment.tick for segment in segments)
        self.initial_rate = segments[0].rate

    @staticmethod
    def project(segment, time):
        return segment.tick + (time - segment.time) * segment.rate

    def segment_index(self, time):
        return max(0, bisect_right(self.times, time) - 1)

    def tick_at(self, time):
        return self.project(self.segments[self.segment_index(time)], time)

    def time_at(self, tick):
        segment = self.segments[max(0,bisect_right(self.ticks,tick)-1)]
        return segment.time+(tick-segment.tick)/segment.rate

    def sustain_times(self, head, tail, cutoff, finish=None):
        cursor = int(self.tick_at(head) + .5)
        span = max(0, int(self.tick_at(tail) + .5) - cursor)
        if span <= 6:
            return
        sent = 0
        start_index = self.segment_index(head)
        stop_index = bisect_left(self.times, cutoff) - 1
        step = self.segments[start_index].hold_step
        budget = span // step if step else 0
        for index in range(start_index, stop_index + 1):
            segment = self.segments[index]
            step = max(1, segment.hold_step)
            budget = span // segment.hold_step if segment.hold_step else 0
            stop = cutoff if index == stop_index else self.times[index + 1]
            stop_tick = self.project(segment, stop)
            while sent < budget and cursor + step < stop_tick:
                cursor += step
                sent += 1
                # A shorter step can leave more than one count due at a tempo change.
                yield max(head, segment.time, segment.time + (cursor - segment.tick) / segment.rate)
        if finish is not None:
            # The released hold drains its queue after the chart has passed the tail.
            next_tick = int(self.tick_at(max(tail,finish))+.5)+1
            time = self.time_at(next_tick)
            for _ in range(sent, budget):
                yield time
