"""Sample the Gear's original health fill and feedback timeline."""

from dataclasses import dataclass

from unity_curves import sample


HP_INIT = ("hp_init", 0)
HP_DAMAGE = ("hp_damage", 0)
HP_RECOVER = ("hp_recover", 0)
HP_FULL = ("hp_full", 0)
TWEEN_SECONDS = .03


@dataclass(frozen=True)
class HealthGauge:
    width: float
    minimum: float
    maximum: float
    curve: tuple
    thumb: int | None
    full: int | None
    origin: tuple[float, float]
    feedback: dict

    def fraction(self, health):
        if health <= 0:
            return 0
        if health >= 1:
            return 1
        return self.minimum+(self.maximum-self.minimum)*health

    def interpolate(self, elapsed, start, target):
        progress = min(1,max(0,sample(self.curve,min(1,max(0,elapsed/TWEEN_SECONDS)))))
        return start+(target-start)*progress

    def full_time(self, start, target):
        lower,upper = 0,TWEEN_SECONDS
        for _ in range(15):
            mid = (lower+upper)/2
            if self.interpolate(mid,start,target) >= self.maximum:
                upper = mid
            else:
                lower = mid
        return upper

    def apply(self, state, events, time, changes):
        start = target = 1
        changed_at = full_at = 0
        active = {}
        for when,health in changes:
            if when > time:
                break
            start = self.interpolate(when-changed_at,start,target)
            target = self.fraction(health)
            changed_at = when
            trigger = HP_RECOVER if target>start else HP_DAMAGE
            # A second Play call during the same Legacy clip keeps its playback position.
            if trigger not in active or when-active[trigger]>=self.feedback.get(trigger,0):
                active[trigger] = when
            if start<self.maximum<=target:
                full_at = when+self.full_time(start,target)
        fill = self.interpolate(time-changed_at,start,target)
        for trigger,when in active.items():
            events[trigger] = time-when
        if self.full is not None:
            full = fill>=self.maximum
            state[self.full]["m_IsActive"] = full
            if full:
                events[HP_FULL] = max(0,time-full_at)
        if self.thumb is not None:
            x,y = self.origin
            state[self.thumb].update(position={"x":x,"y":y+self.width*fill},
                                     m_IsActive=self.minimum<=fill<=self.maximum)
        return fill
