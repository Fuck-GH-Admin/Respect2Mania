"""Read the single-player failure media from the installed Unity packs."""

from dataclasses import dataclass

from background import PREVIEW_ADDRESS, read_background_clip, read_pack_media, read_video_clip
from sounds import read_ogg


FAILURE_REPLAY_DELAY = 3.0
FAILURE_VIDEO = "assets/bundledatas/video/outgame/game_over_all.mp4"
FAILURE_EFFECT = "assets/bundledatas/defaultsound/se_gameover.bytes"
FAILURE_MUSIC = "assets/bundledatas/defaultsound/bgm_gameover.bytes"


@dataclass(frozen=True)
class StageFailure:
    video: bytes | None
    effect: bytes | None
    music: bytes | None


def read_failure_clip(ref):
    video = read_video_clip(ref)
    return video if video and video[4:8]==b"ftyp" else None


def load_stage_media(packs):
    media = read_pack_media(packs, {
        PREVIEW_ADDRESS: read_background_clip,
        FAILURE_VIDEO: read_failure_clip,
        FAILURE_EFFECT: read_ogg,
        FAILURE_MUSIC: read_ogg,
    })
    return media.get(PREVIEW_ADDRESS), StageFailure(media.get(FAILURE_VIDEO),media.get(FAILURE_EFFECT),media.get(FAILURE_MUSIC))
