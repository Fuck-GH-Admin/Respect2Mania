"""Read the installed song preview and sample its video on the stage clock."""

from dataclasses import dataclass
from io import BytesIO
from struct import error as StructError

from lz4.block import LZ4BlockError
from UnityPy import Environment
from UnityPy.helpers.ResourceReader import get_resource_data

from bundle import Archive


PREVIEW_ADDRESS = "assets/bundledatas/preview/video/glorydaykr_preview.webm"


@dataclass(frozen=True)
class BackgroundSample:
    video: bytes
    title: str = "glory day"


def read_pack_media(packs, readers):
    found = {}
    if not packs.is_dir():
        return found
    for path in sorted(packs.iterdir()):
        if not path.is_file():
            continue
        try:
            archive = Archive(path)
        except (OSError,ValueError,StructError,LZ4BlockError):
            continue
        try:
            for asset_file in archive.attach(Environment()):
                for address in (readers.keys()-found.keys()):
                    if address not in asset_file.container:
                        continue
                    try:
                        data = readers[address](asset_file.container[address])
                    except (OSError,ValueError,KeyError,IndexError,StructError,LZ4BlockError):
                        continue
                    if data:
                        found[address] = data
        except (OSError,ValueError,KeyError,IndexError,StructError,LZ4BlockError):
            continue
        finally:
            archive.close()
        if len(found)==len(readers):
            break
    return found


def read_video_clip(ref):
    if ref.type.name == "VideoClip":
        resource = ref.deref_parse_as_object().m_ExternalResources
        if resource.m_Size > 0:
            return get_resource_data(resource.m_Source,ref.deref().assets_file,resource.m_Offset,resource.m_Size)


def read_background_clip(ref):
    video = read_video_clip(ref)
    return BackgroundSample(video) if video and video.startswith(b"\x1a\x45\xdf\xa3") else None


class BackgroundVideo:
    def __init__(self, data):
        import av

        self.decoder_error = av.FFmpegError
        try:
            self.container = av.open(BytesIO(data))
        except self.decoder_error as error:
            raise ValueError(str(error)) from error
        try:
            self.stream = self.container.streams.video[0]
            if self.stream.time_base is None:
                raise ValueError("预览视频没有可用的时间基准。")
            self.time_base = float(self.stream.time_base)
            self.first = self.stream.start_time or 0
            self.duration = (self.stream.duration*self.time_base if self.stream.duration else
                             self.container.duration/av.time_base if self.container.duration else 0)
            if self.duration <= 0:
                raise ValueError("预览视频没有有效的时长。")
            self.frames = self.container.decode(self.stream)
        except self.decoder_error as error:
            self.container.close()
            raise ValueError(str(error)) from error
        except Exception:
            self.container.close()
            raise
        self.next_frame = None
        self.image = None
        self.position = 0

    def frame(self, time):
        try:
            return self._frame(time)
        except self.decoder_error as error:
            raise ValueError(str(error)) from error

    def _frame(self, time):
        position = max(0,time) % self.duration
        if position < self.position or position-self.position > .75:
            self.container.seek(self.first+int(position/self.time_base),stream=self.stream)
            self.frames = self.container.decode(self.stream)
            self.next_frame = self.image = None
        self.position = position
        match = None
        while True:
            if self.next_frame is None:
                self.next_frame = next(self.frames,None)
            if self.next_frame is None:
                break
            pts = self.next_frame.pts
            timestamp = (pts-self.first)*self.time_base if pts is not None else 0
            if timestamp > position:
                break
            match,self.next_frame = self.next_frame,None
        if match is not None:
            self.image = match.to_image()
        return self.image

    def close(self):
        self.container.close()
