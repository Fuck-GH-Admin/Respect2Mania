"""Test required components of the packaged app without a game installation."""

import json
from io import BytesIO
from zipfile import ZipFile

from PySide6.QtWidgets import QApplication
from UnityPy.enums import BuildTarget, TextureFormat
from UnityPy.helpers.Tpk import get_typetree

from converter import Lane, Skin, populate, write_archive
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
        sprite = Texture2DConverter.parse_image_data(bytes((180, 100, 45, 255))*16, 4, 4,
                    TextureFormat.RGBA32, (6000, 3, 28, 1), BuildTarget.StandaloneWindows64)
        compressed = Texture2DConverter.parse_image_data(b"\x40" + bytes(15), 4, 4, TextureFormat.BC7,
                         (6000, 3, 28, 1), BuildTarget.StandaloneWindows64)
        if sprite.getpixel((0, 0)) != (180, 100, 45, 255) or compressed.size != (4, 4):
            raise RuntimeError("Unity texture decoding produced unexpected data")
        lane = Lane(sprite, sprite, sprite, sprite)
        skin = Skin(notes={4: [lane]*4})
        populate(skin, (4,))
        stage = PreviewStage()
        stage.resize(400, 400)
        stage.set_skin(skin, 4)
        stage.show()
        app.processEvents()
        if stage.grab().isNull():
            raise RuntimeError("Qt preview produced no image")
        buffer = BytesIO()
        write_archive(skin, buffer, "Release build check")
        with ZipFile(buffer) as archive:
            if archive.testzip() is not None or len(archive.namelist()) != 17:
                raise RuntimeError("The packaged application did not produce a valid skin archive")
        stage.close()
        report.write_text(json.dumps({"result": "pass", "platform": app.platformName(),
                                      "checks": ["Unity type database", "Unity sprite and BC7 loading",
                                                 "Qt preview", "OSK writer"]}),
                          encoding="utf-8")
        return 0
    except Exception as error:
        report.write_text(json.dumps({"result": "fail", "error": str(error)}), encoding="utf-8")
        return 1
