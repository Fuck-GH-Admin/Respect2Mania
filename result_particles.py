"""Sample the two emitters bound to the perfect-result animation."""

from bisect import bisect_right
from dataclasses import dataclass
from functools import cache
from math import cos, pi, sin, sqrt
from random import Random

from PIL import Image

from source_preview import Layer, material_additive
from unity_curves import sample


@dataclass(frozen=True)
class Particle:
    start_x: float
    start_y: float
    velocity_x: float
    velocity_y: float
    lifetime: float
    size: float


@dataclass(frozen=True)
class PerfectEmitter:
    image: Image.Image
    position: tuple[float,float]
    delay: float
    additive: bool
    size_curve: tuple
    colors: tuple
    alphas: tuple
    particles: tuple[Particle,...]

    def layers(self, time):
        age = time-self.delay
        if age < 0:
            return
        origin_x,origin_y = self.position
        for particle in self.particles:
            if age >= particle.lifetime:
                continue
            phase = age/particle.lifetime
            size = particle.size*sample(self.size_curve,phase)
            opacity, = gradient(self.alphas,phase)
            if size<=0 or opacity<=0:
                continue
            tint = tuple(round(255*value) for value in gradient(self.colors,phase))
            x = origin_x+particle.start_x+particle.velocity_x*age
            y = origin_y+particle.start_y+particle.velocity_y*age
            yield Layer(0,(1,0,0,1,x,y),self.image,-size/2,size/2,size,size,
                        opacity,self.additive,tint=tint)


def gradient(keys, time):
    index = bisect_right(keys,time,key=lambda key:key[0])
    if index == 0:
        return keys[0][1]
    if index == len(keys):
        return keys[-1][1]
    start,left = keys[index-1]
    stop,right = keys[index]
    fraction = (time-start)/(stop-start)
    return tuple(a+(b-a)*fraction for a,b in zip(left,right))


def gradient_keys(raw, channels, clock, count):
    return tuple((raw[f"{clock}{index}"]/65535,
                  tuple(raw[f"key{index}"][channel] for channel in channels))
                 for index in range(raw[count]))


def extract_perfect_emitters(parts, matrices, reference, play_event):
    # The sprites use local UI units. Unity's particle size and speed are world
    # units because the native emitters use the Shape scaling mode.
    stage_units = reference[0]
    texture_image = cache(lambda ref: ref.deref_parse_as_object().image.convert("RGBA"))
    emitters = []
    random = Random(0)
    for components in parts:
        system = next((part for part in components if part.type.name=="ParticleSystem"),None)
        renderer = next((part for part in components if part.type.name=="ParticleSystemRenderer"),None)
        if not system or not renderer:
            continue
        raw = system.deref_parse_as_dict()
        emitter = raw["InitialModule"]
        emission = raw["EmissionModule"]
        shape = raw["ShapeModule"]
        if raw["scalingMode"]!=2 or shape["type"]!=0 or not emission["m_Bursts"]:
            continue
        burst = emission["m_Bursts"][0]
        count = int(burst["countCurve"]["scalar"])
        material = renderer.deref_parse_as_object().m_Materials[0]
        texture = dict(material.deref_parse_as_object().m_SavedProperties.m_TexEnvs)["_MainTex"].m_Texture
        size_curve = raw["SizeModule"]["curve"]["maxCurve"]["m_Curve"]
        color = raw["ColorModule"]["gradient"]["maxGradient"]
        if not texture or not size_curve or not 0<count<=emitter["maxNumParticles"]:
            continue
        matrix = matrices[raw["m_GameObject"]["m_PathID"]]
        position = ((matrix[-2]-reference[-2])/stage_units,(matrix[-1]-reference[-1])/stage_units)
        radius = shape["radius"]["value"]*matrix[0]/stage_units
        delay = play_event+raw["startDelay"]["scalar"]+burst["time"]
        particles = []
        lifetime,speed,size = (emitter[key] for key in ("startLifetime","startSpeed","startSize"))
        for _ in range(count):
            angle = random.uniform(0,2*pi)
            projection = sqrt(1-random.uniform(-1,1)**2)
            x,y = cos(angle)*projection,sin(angle)*projection
            r = radius*random.random()**(1/3)
            movement = random.uniform(speed["minScalar"],speed["scalar"])/stage_units
            particles.append(Particle(x*r,y*r,x*movement,y*movement,
                                      random.uniform(lifetime["minScalar"],lifetime["scalar"]),
                                      random.uniform(size["minScalar"],size["scalar"])/stage_units))
        emitters.append(PerfectEmitter(texture_image(texture),position,delay,material_additive(material),
                                       tuple(size_curve),gradient_keys(color,"rgb","ctime","m_NumColorKeys"),
                                       gradient_keys(color,"a","atime","m_NumAlphaKeys"),tuple(particles)))
    return tuple(emitters)
