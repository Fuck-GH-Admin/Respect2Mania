"""Sample the serialized Unity keyframes used by the skin prefabs."""

from bisect import bisect_right
from dataclasses import dataclass
from math import isfinite


def bezier(t, a, b, c, d):
    inverse = 1 - t
    return inverse**3*a + 3*inverse**2*t*b + 3*inverse*t**2*c + t**3*d


def interpolate(left, right, t, interval, axis=None):
    def get(key, field, default=None):
        value = key.get(field, default)
        return value.get(axis, default) if isinstance(value, dict) else value

    start, end = get(left, "value"), get(right, "value")
    outgoing, incoming = get(left, "outSlope", 0), get(right, "inSlope", 0)
    if not (isfinite(outgoing) and isfinite(incoming)):
        return start
    weight_out = get(left, "outWeight", 1/3) if left.get("weightedMode", 0) & 2 else 1/3
    weight_in = get(right, "inWeight", 1/3) if right.get("weightedMode", 0) & 1 else 1/3
    if weight_out != 1/3 or weight_in != 1/3:
        # The parameter is implicit when the two time control points are weighted.
        low, high = 0.0, 1.0
        for _ in range(24):
            middle = (low + high) / 2
            if bezier(middle, 0, weight_out, 1-weight_in, 1) < t:
                low = middle
            else:
                high = middle
        t = (low + high) / 2
    return bezier(t, start, start+outgoing*interval*weight_out, end-incoming*interval*weight_in, end)


def sample(keys, time, step=False):
    index = bisect_right(keys, time, key=lambda key: key["time"])
    if index == 0:
        return keys[0]["value"]
    left = keys[index-1]
    if step or index == len(keys) or time == left["time"]:
        return left["value"]
    right = keys[index]
    interval = right["time"] - left["time"]
    elapsed = (time-left["time"]) / interval
    if isinstance(left["value"], dict):
        return {axis: interpolate(left, right, elapsed, interval, axis) for axis in left["value"]}
    return interpolate(left, right, elapsed, interval)


@dataclass(frozen=True)
class VisualTween:
    x: float
    y: float
    scale_x: float
    scale_y: float
    alpha: float
    curves: dict
    speed: float
    duration: float
    rgb: tuple[float,float,float] = (1,1,1)

    def value(self, field, default, elapsed):
        keys = self.curves.get(field)
        return sample(keys,elapsed) if keys else default

    def pose(self, time):
        elapsed = min(time*self.speed,self.duration)
        return (self.value("m_positionX",self.x,elapsed),self.value("m_positionY",self.y,elapsed),
                self.value("m_scaleX",self.scale_x,elapsed),self.value("m_scaleY",self.scale_y,elapsed),
                self.opacity(time))

    def opacity(self, time):
        elapsed = min(time*self.speed,self.duration)
        return max(0,min(1,self.value("m_colorA",self.alpha,elapsed)))

    def tint(self, time):
        elapsed = min(time*self.speed,self.duration)
        return tuple(round(255*max(0,min(1,self.value(f"m_color{axis}",base,elapsed))))
                     for axis,base in zip("RGB",self.rgb))


def read_tween(tr, alpha, tween, rgb=(1,1,1)):
    curves = {name: value["m_Curve"] for name, value in tween.items()
              if isinstance(value, dict) and value.get("m_Curve")}
    return VisualTween(tr.m_LocalPosition.x, tr.m_LocalPosition.y, tr.m_LocalScale.x, tr.m_LocalScale.y,
                       alpha, curves, tween["m_speed"], tween["m_duration"], rgb)
