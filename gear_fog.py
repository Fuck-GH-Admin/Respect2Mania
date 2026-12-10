"""Sample the particle emitter bound to the native FADER FOG option."""

from dataclasses import dataclass
from math import cos, sin
from random import Random

from PIL import Image

from converter import dereference
from result_particles import gradient, gradient_keys
from source_preview import Layer, STAGE_HEIGHT, compose, material_additive, transform_path
from unity_curves import sample


def integrated_curve(keys, time):
    """Integrate the unweighted Hermite curves used by the fog emitter."""
    area = keys[0]["value"]*min(time,keys[0]["time"])
    for left,right in zip(keys,keys[1:]):
        if time <= left["time"]:
            return area
        width = right["time"]-left["time"]
        u = min(1,(time-left["time"])/width)
        u2,u3,u4 = u*u,u**3,u**4
        area += width*(
            left["value"]*(u-u3+u4/2)
            + right["value"]*(u3-u4/2)
            + width*left["outSlope"]*(u2/2-2*u3/3+u4/4)
            + width*right["inSlope"]*(u4/4-u3/3)
        )
    return area+keys[-1]["value"]*max(0,time-keys[-1]["time"])


@dataclass(frozen=True)
class FogCurve:
    minimum: tuple
    maximum: tuple
    scale: float

    @classmethod
    def from_source(cls, data):
        return cls(tuple(data["minCurve"]["m_Curve"]),tuple(data["maxCurve"]["m_Curve"]),data["scalar"])

    def value(self, time, blend, evaluate=sample):
        low,high = evaluate(self.minimum,time),evaluate(self.maximum,time)
        return (low+(high-low)*blend)*self.scale


@dataclass(frozen=True)
class FogParticle:
    born: float
    lifetime: float
    x: float
    z: float
    velocity_mix: float
    spin_mix: float
    width_mix: float
    height_mix: float


@dataclass(frozen=True)
class FogEmitter:
    image: Image.Image
    parent_path: tuple[str,...]
    position: tuple[float,float]
    scale: tuple[float,float,float]
    extent: tuple[float,float]
    births: "FogBirths"
    start_speed: float
    start_size: float
    speed: FogCurve
    spin: FogCurve
    width: FogCurve
    height: FogCurve
    colors: tuple
    alphas: tuple
    order: int
    size_limit: float
    additive: bool

    def layers(self, time, origin):
        if time < 0:
            return
        scale_x,scale_y,scale_up = self.scale
        # Sample in birth order, then draw oldest in front (the source sort mode).
        for particle in reversed(self.births.at(time)):
            age = time-particle.born
            if not 0 <= age < particle.lifetime:
                continue
            phase = age/particle.lifetime
            width = self.start_size*scale_x*self.width.value(phase,particle.width_mix)
            height = self.start_size*scale_y*self.height.value(phase,particle.height_mix)
            alpha, = gradient(self.alphas,phase)
            if width <= 0 or height <= 0 or alpha <= 0:
                continue
            size_ratio = min(1,self.size_limit/max(width,height))
            width,height = width*size_ratio,height*size_ratio
            x = self.position[0]+particle.x*self.extent[0]*scale_x
            rise = particle.z*self.extent[1]+self.start_speed*age
            rise += particle.lifetime*self.speed.value(phase,particle.velocity_mix,integrated_curve)
            y = self.position[1]+rise*scale_up
            spin = particle.lifetime*self.spin.value(phase,particle.spin_mix,integrated_curve)
            c,s = cos(spin),sin(spin)
            matrix = compose(origin,(c,-s,s,c,x,y))
            tint = tuple(round(255*channel) for channel in gradient(self.colors,phase))
            yield Layer(self.order,matrix,self.image,-width/2,height/2,width,height,alpha,self.additive,tint=tint)


class FogBirths:
    def __init__(self, seed, rate, limit, lifetime):
        self.seed,self.rate,self.limit,self.lifetime = seed,rate,limit,lifetime
        self.reset()

    def reset(self):
        self.random = Random(self.seed)
        self.live = []
        self.tick = 0

    def at(self, time):
        index = int(time*self.rate+1e-9)
        if index < self.tick:
            self.reset()
        for tick in range(self.tick+1,index+1):
            born = tick/self.rate
            self.live = [p for p in self.live if born-p.born < p.lifetime]
            if len(self.live) < self.limit:
                rng = self.random
                self.live.append(FogParticle(born,rng.uniform(*self.lifetime),rng.uniform(-.5,.5),
                                             rng.uniform(-.5,.5),*(rng.random() for _ in range(4))))
        self.tick = index
        return self.live


def extract_fog(file, controller):
    owner = dereference(file,controller.get("m_fogParticle"))
    if not owner:
        return None
    parts = {item.component.type.name:item.component for item in owner.deref_parse_as_object().m_Component}
    if not {"Transform","ParticleSystem","ParticleSystemRenderer"} <= parts.keys():
        return None
    tr = parts["Transform"].deref_parse_as_object()
    data = parts["ParticleSystem"].deref_parse_as_dict()
    renderer = parts["ParticleSystemRenderer"].deref_parse_as_object()
    shape = data["ShapeModule"]
    if shape["type"] != 5 or renderer.m_RenderMode != 0 or data["scalingMode"] != 0:
        return None
    material = renderer.m_Materials[0]
    main = dict(material.deref_parse_as_object().m_SavedProperties.m_TexEnvs)["_MainTex"].m_Texture
    initial = data["InitialModule"]
    lifetime = initial["startLifetime"]
    size,velocity,rotation = (data[key] for key in ("SizeModule","VelocityModule","RotationModule"))
    color = data["ColorModule"]["gradient"]["maxGradient"]
    pos,scale,rot = tr.m_LocalPosition,tr.m_LocalScale,tr.m_LocalRotation
    # Local forward (+Z) is stage up because the emitter is tilted by -90° about X.
    up = -2*rot.x*rot.w
    return FogEmitter(
        main.deref_parse_as_object().image.convert("RGBA"),transform_path(tr.m_Father),
        (pos.x,pos.y),(scale.x,scale.y,scale.z*up),
        (shape["m_Scale"]["x"],shape["m_Scale"]["z"]),
        FogBirths(data["randomSeed"],data["EmissionModule"]["rateOverTime"]["scalar"],
                  initial["maxNumParticles"],(lifetime["minScalar"],lifetime["scalar"])),
        initial["startSpeed"]["scalar"],initial["startSize"]["scalar"],
        FogCurve.from_source(velocity["z"]),FogCurve.from_source(rotation["curve"]),
        FogCurve.from_source(size["curve"]),FogCurve.from_source(size["y"]),
        gradient_keys(color,"rgb","ctime","m_NumColorKeys"),gradient_keys(color,"a","atime","m_NumAlphaKeys"),
        renderer.m_SortingOrder,renderer.m_MaxParticleSize*STAGE_HEIGHT,material_additive(material),
    )


def fog_icon(renderer):
    sprite = renderer.deref_parse_as_object().m_Sprite
    if sprite:
        local = sprite.deref().assets_file
        variant = next((obj for obj in local.objects.values()
                        if obj.type.name=="Sprite" and obj.peek_name()=="effect_fader_fog"),None)
        if variant:
            return dereference(local,{"m_FileID":0,"m_PathID":variant.path_id})
