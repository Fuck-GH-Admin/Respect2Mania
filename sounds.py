"""Read and audition the original sound presets in an installed DJMAX game."""

import re
from array import array
from dataclasses import dataclass
from queue import Empty, SimpleQueue
from struct import error as StructError
from time import monotonic_ns

import lz4.block
import miniaudio
from UnityPy import Environment

from bundle import Archive
from mania_preview import SAMPLE_RATE, practice_audio


SOUND_CATEGORIES = {"fever_sound": "Fever 音效", "clear_sound": "Clear 音效"}
SOUNDPACK_ROOT = "assets/bundledatas/soundpack/"
SAMPLE_NAMES = {
    "fever": ("fever_sound", re.compile(r"([\w-]+)_(fever_start)\.bytes", re.ASCII)),
    "clear": ("clear_sound", re.compile(r"([\w-]+)_(maxcombo|perfect|perfectplay)\.bytes", re.ASCII)),
}


@dataclass(frozen=True)
class SoundSample:
    event: str
    source: str
    ogg: bytes


@dataclass(frozen=True)
class SoundPreset:
    name: str
    samples: tuple[SoundSample, ...]

    @property
    def address(self):
        return "\n".join(sample.source for sample in self.samples)


def read_ogg(ref):
    if ref.type.name == "TextAsset":
        data = ref.deref_parse_as_dict()["m_Script"].encode("utf-8", "surrogateescape")
        return data if data.startswith(b"OggS") else None


def bundled_samples(path):
    archive = Archive(path)
    try:
        for serialized in archive.attach(Environment()):
            for source, ref in serialized.container.items():
                if not source.startswith(SOUNDPACK_ROOT):
                    continue
                parts = source.removeprefix(SOUNDPACK_ROOT).split("/")
                if len(parts) != 2 or parts[0] not in SAMPLE_NAMES or ref.type.name != "TextAsset":
                    continue
                category, pattern = SAMPLE_NAMES[parts[0]]
                match = pattern.fullmatch(parts[1])
                if not match:
                    continue
                name, event = match.groups()
                if event == "perfectplay":
                    event = "perfect"
                if data := read_ogg(ref):
                    yield category, name, SoundSample(event, source, data)
    finally:
        archive.close()


def load_sounds(packs):
    result = {category: {} for category in SOUND_CATEGORIES}
    if not packs.is_dir():
        return {category: () for category in result}

    # Installations use version-dependent filenames. The soundpack is located
    # by the assets inside it, with metadata reads through the UnityFS directory.
    candidates = sorted(path for path in packs.iterdir() if path.is_file())
    for path in candidates:
        try:
            for category, name, sample in bundled_samples(path):
                result[category].setdefault(name, {}).setdefault(sample.event, sample)
        except (OSError, ValueError, IndexError, KeyError, StructError, lz4.block.LZ4BlockError):
            continue
    return {
        category: tuple(SoundPreset(name, tuple(samples[key] for key in sorted(samples)))
                        for name, samples in sorted(presets.items(), key=lambda item: (item[0] != "default", item[0])))
        for category, presets in result.items()
    }


class SoundPlayer:
    def __init__(self):
        self.device = None

    def play(self, sample):
        self.start(miniaudio.stream_memory(sample.ogg))

    def play_failure(self, effect, music):
        if effect or music:
            stream = failure_stream(effect,music)
            next(stream)
            self.start(stream)

    def start(self, stream):
        if self.device is None:
            device = miniaudio.PlaybackDevice(buffersize_msec=30, app_name="Respect2Mania")
            if device.backend.casefold() == "null":
                device.close()
                raise miniaudio.MiniaudioError("未找到音频输出设备。")
            self.device = device
        self.device.stop()
        self.device.start(stream)

    def close(self):
        if self.device is not None:
            self.device.close()
            self.device = None


class PracticeAudio:
    """Play the reference chart and sample its time from the audio callback."""

    def __init__(self, chart):
        self.track, self.sample = practice_audio(chart)
        self.hits = SimpleQueue()
        self.device = None
        self.started_at = 0
        self.output = None
        self.last_time = 0.0

    def start(self):
        self.started_at = monotonic_ns()
        try:
            self.device = miniaudio.PlaybackDevice(nchannels=1, sample_rate=SAMPLE_RATE, buffersize_msec=20,
                                                  app_name="Respect2Mania")
            if self.device.backend.casefold() == "null":
                self.close()
                self.started_at = monotonic_ns()
                return False
            stream = self.stream()
            next(stream)
            self.device.start(stream)
        except (miniaudio.MiniaudioError, OSError):
            self.close()
            self.started_at = monotonic_ns()
            return False
        return True

    def time(self):
        now = monotonic_ns()
        if self.device is None:
            time = (now-self.started_at)/1_000_000
        elif self.output is not None:
            offset, size, timestamp = self.output
            # The device requests a complete block before it can be heard.
            block_ms = size*1000/SAMPLE_RATE
            time = offset*1000/SAMPLE_RATE + min(block_ms, (now-timestamp)/1_000_000) - block_ms
        else:
            time = 0
        self.last_time = max(self.last_time, time)
        return self.last_time

    def hit(self):
        if self.device is not None:
            self.hits.put(0)

    def stream(self):
        offset = 0
        active = []
        frames = yield b""
        while True:
            self.output = offset, frames, monotonic_ns()
            block = self.track[offset:offset+frames]
            block.extend(array("h", (0,))*(frames-len(block)))
            try:
                while True:
                    active.append(self.hits.get_nowait())
            except Empty:
                pass
            for position in active:
                for index, value in enumerate(self.sample[position:position+frames]):
                    block[index] = max(-32768, min(32767, block[index]+int(value*.55)))
            active = [position+frames for position in active if position+frames < len(self.sample)]
            offset += frames
            frames = yield block

    def close(self):
        if self.device is not None:
            self.device.close()
            self.device = None


def failure_stream(effect, music):
    # Both clips share the device's default signed 16-bit, 44.1 kHz stereo format.
    intro = miniaudio.decode(effect).samples if effect else ()
    loop = miniaudio.decode(music).samples if music else ()
    offset = 0
    frames = yield b""
    while loop or offset < len(intro):
        size = frames*2
        if loop:
            start = offset % len(loop)
            block = loop[start:start+size]
            while len(block) < size:
                block.extend(loop[:size-len(block)])
            for index,value in enumerate(intro[offset:offset+size]):
                block[index] = max(-32768,min(32767,block[index]+value))
        else:
            block = intro[offset:offset+size]
        offset += len(block)
        frames = yield block
