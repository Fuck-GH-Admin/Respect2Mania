"""Test required components of the packaged app without a game installation."""

import json
from io import BytesIO
import wave
from zipfile import ZipFile

import av
import miniaudio
from PySide6.QtWidgets import QApplication
from UnityPy.enums import BuildTarget, TextureFormat
from UnityPy.helpers.Tpk import get_typetree

from converter import OSU_COMBO_POSITION, OSU_COMBO_PREFIX, Lane, Skin, populate, write_archive
from project import VERSION
from stage import PreviewStage


def run_smoke(report):
    report.parent.mkdir(parents=True, exist_ok=True)
    try:
        app = QApplication(["Respect2Mania"])
        if 1 not in get_typetree().ClassInformation:
            raise RuntimeError("Missing Unity type information")
        # Loading the sprite export package also exercises its dependency loader.
        from UnityPy.export import SpriteHelper, Texture2DConverter
        if not callable(SpriteHelper.get_image_from_sprite):
            raise RuntimeError("Missing Unity sprite decoder")
        tone = BytesIO()
        with wave.open(tone,"wb") as stream:
            stream.setparams((1,2,44100,0,"NONE","not compressed"))
            stream.writeframes(b"\x00\x10"*64)
        if miniaudio.decode(tone.getvalue()).num_frames!=64:
            raise RuntimeError("The bundled audio decoder did not produce samples")
        if "webm" not in av.formats_available or not av.Codec("vp8","r").is_decoder:
            raise RuntimeError("The bundled BGA decoder cannot open WebM/VP8")
        if "mp4" not in av.formats_available or not av.Codec("h264","r").is_decoder:
            raise RuntimeError("The bundled stage video decoder cannot open MP4/H.264")
        sprite = Texture2DConverter.parse_image_data(bytes((180, 100, 45, 255))*16, 4, 4,
                    TextureFormat.RGBA32, (6000, 3, 28, 1), BuildTarget.StandaloneWindows64)
        compressed = Texture2DConverter.parse_image_data(b"\x40" + bytes(15), 4, 4, TextureFormat.BC7,
                         (6000, 3, 28, 1), BuildTarget.StandaloneWindows64)
        if sprite.getpixel((0, 0)) != (180, 100, 45, 255) or compressed.size != (4, 4):
            raise RuntimeError("Unity texture decoding produced unexpected data")
        astc_format = TextureFormat.ASTC_RGB_4x4
        astc_block = Texture2DConverter.compress_astc(sprite.tobytes(), 4, 4, astc_format)
        astc = Texture2DConverter.parse_image_data(astc_block, 4, 4, astc_format,
                   (6000, 3, 28, 1), BuildTarget.StandaloneWindows64)
        if astc.size != sprite.size:
            raise RuntimeError("The portable ASTC decoder could not read an ASTC texture")
        lane = Lane(sprite, sprite, sprite, sprite)
        skin = Skin(notes={4: [lane]*4}, combo_digits=dict.fromkeys("0123456789", sprite))
        populate(skin, (4,))
        stage = PreviewStage()
        stage.resize(400, 400)
        stage.set_skin(skin, 4)
        stage.show()
        app.processEvents()
        if stage.grab().isNull():
            raise RuntimeError("Qt preview produced no image")
        stage.play_hit()
        if stage.combo_count != 1:
            raise RuntimeError("The preview did not update the osu! combo counter")
        buffer = BytesIO()
        write_archive(skin, buffer, "Release build check")
        with ZipFile(buffer) as archive:
            ini = archive.read("skin.ini").decode("utf-8-sig").splitlines()
            notes = [line.partition(": ")[2] for line in ini if line.startswith("NoteImage")]
            digits = {f"{OSU_COMBO_PREFIX}-{digit}.png" for digit in "0123456789"}
            expected = {"skin.ini", *digits, *(f"{name}.png" for name in notes)}
            if len(notes) != 16 or archive.testzip() is not None or set(archive.namelist()) != expected:
                raise RuntimeError("The packaged application did not produce a valid skin archive")
            if f"ComboPosition: {OSU_COMBO_POSITION}" not in ini or f"ComboPrefix: {OSU_COMBO_PREFIX}" not in ini:
                raise RuntimeError("The skin archive is missing osu! combo configuration")
        stage.close()
        report.write_text(json.dumps({"result": "pass", "version": VERSION, "platform": app.platformName(),
                                      "checks": ["Unity type database", "Unity sprite, BC7 and ASTC loading",
                                                 "audio decoder", "WebM/VP8 decoder", "MP4/H.264 decoder",
                                                 "Qt preview", "OSK writer", "osu! combo font"]}),
                          encoding="utf-8")
        return 0
    except Exception as error:
        report.write_text(json.dumps({"result": "fail", "error": str(error)}), encoding="utf-8")
        return 1
