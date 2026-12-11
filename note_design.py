"""The workbench's custom note palette and osu!mania sprite transforms."""

from dataclasses import asdict, dataclass, field
from functools import cache
import json
from math import exp

from PIL import Image, ImageDraw, ImageOps

NOTE_SHAPES = {"ball": "球", "brick": "砖"}
NOTE_SCALE_RANGE = (50, 100)
RGB = tuple[int, int, int]


def read_colour(value):
    if value is None:
        return None
    colour = tuple(value)
    if len(colour) != 3 or any(type(channel) is not int or not 0 <= channel <= 255 for channel in colour):
        raise ValueError("颜色必须包含三个有效的 RGB 分量。")
    return colour


@dataclass(frozen=True)
class TrackDesign:
    shape: str | None = None
    note_colour: RGB | None = None
    track_colour: RGB | None = None


DEFAULT_TRACK = TrackDesign()


@dataclass(frozen=True)
class NoteDesign:
    scale: int = 100
    shape: str = "ball"
    ball_colour: RGB = (122, 214, 255)
    brick_colour: RGB = (255, 185, 113)
    tracks: dict[int, tuple[TrackDesign, ...]] = field(default_factory=dict)

    def for_mode(self, mode):
        return self.tracks.get(mode, (DEFAULT_TRACK,)*mode)

    def default_colour(self, shape):
        return self.ball_colour if shape == "ball" else self.brick_colour

    def dumps(self):
        return json.dumps(asdict(self), separators=(",", ":"))

    @classmethod
    def from_settings(cls, value):
        try:
            data = json.loads(value)
            scale, shape = data["scale"], data["shape"]
            if type(scale) is not int or not NOTE_SCALE_RANGE[0] <= scale <= NOTE_SCALE_RANGE[1]:
                return cls()
            if shape not in NOTE_SHAPES:
                return cls()
            ball, brick = read_colour(data["ball_colour"]), read_colour(data["brick_colour"])
            if ball is None or brick is None:
                return cls()
            tracks = {}
            for key, rows in data["tracks"].items():
                mode = int(key)
                if not 1 <= mode <= 10 or len(rows) != mode:
                    continue
                tracks[mode] = tuple(
                    TrackDesign(row["shape"] if row["shape"] in NOTE_SHAPES else None,
                                read_colour(row["note_colour"]), read_colour(row["track_colour"]))
                    for row in rows
                )
            return cls(scale, shape, ball, brick, tracks)
        except (AttributeError, KeyError, TypeError, ValueError):
            return cls()


@cache
def shape_template(shape):
    width = 128
    height, inset, radius = (108, 10, 54) if shape == "ball" else (28, 4, 6)
    density = 3
    mask = Image.new("L", (width*density, height*density))
    ImageDraw.Draw(mask).rounded_rectangle(
        (inset*density, 0, (width-inset)*density-1, height*density-1), radius*density, fill=255
    )
    band = Image.new("L", (width, 1))
    band.putdata([round(149+87*exp(-((x/width-.39)/.33)**2)+14*exp(-((x/width-.75)/.18)**2))
                  for x in range(width)])
    return band.resize((width, height)), mask.resize((width, height), Image.Resampling.LANCZOS)


def recolour(image, colour):
    # Keep the sprite's alpha and shading. The tint changes only its palette.
    shade = ImageOps.grayscale(image)
    result = ImageOps.colorize(shade, (0, 0, 0), colour)
    result.putalpha(image.getchannel("A"))
    return result


def custom_note_parts(shape, colour):
    shade, mask = shape_template(shape)
    tap = ImageOps.colorize(shade, (0, 0, 0), colour, whitepoint=235)
    tap.putalpha(mask)
    width, height = tap.size
    middle = height//2
    # The legacy renderer places the body between the two cap midpoints.
    body = tap.crop((0, middle, width, middle+1))
    head = ImageOps.expand(tap.crop((0, middle, width, height)), (0, height-middle, 0, 0))
    tail = ImageOps.expand(ImageOps.flip(tap.crop((0, 0, width, middle))), (0, middle, 0, 0))
    return tap, head, body, tail


def scale_note(image, percent):
    if percent == 100:
        return image
    # The client fits the whole texture to the lane and derives height from its
    # aspect ratio. Transparent margins shrink the art in both directions.
    padding = round(image.width*100/percent)-image.width
    left = padding//2
    return ImageOps.expand(image, (left, 0, padding-left, 0))
