"""Refresh the README screenshots from the current workbench."""

import argparse
from pathlib import Path
from time import monotonic, sleep

from PySide6.QtGui import QFont
from PySide6.QtWidgets import QApplication

from studio import STYLE, Studio


def wait_for(app, window, condition):
    deadline = monotonic() + 90
    while monotonic() < deadline:
        app.processEvents()
        if condition():
            return
        sleep(.03)
    raise RuntimeError(window.status.text())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", type=Path, help="DJMAX installation path if Steam cannot locate it")
    args = parser.parse_args()
    output = Path(__file__).resolve().parents[1] / "docs" / "images"
    output.mkdir(parents=True, exist_ok=True)

    app = QApplication([])
    app.setStyle("Fusion")
    font = QFont()
    font.setFamilies(["Noto Sans CJK SC", "Microsoft YaHei UI", "Segoe UI", "sans-serif"])
    app.setFont(font)
    app.setStyleSheet(STYLE)
    window = Studio(args.game)
    window.show()
    try:
        wait_for(app, window, lambda: window.converter and not window.stage.pending and window.job is None
                 and any(category == "note" for category, _ in window.thumbnails))
        window.install_path.setText("Steam 库 / steamapps / common / DJMAX RESPECT V")
        window.open_guide()
        window.guide.advance()
        app.processEvents()
        if not window.grab().save(str(output / "quickstart-guide.webp"), "WEBP", 88):
            raise OSError("Could not save the guide screenshot")

        window.guide.hide()
        window.target_view.setChecked(True)
        wait_for(app, window, lambda: not window.stage.pending and window.job is None)
        if not window.grab().save(str(output / "quickstart-export.webp"), "WEBP", 88):
            raise OSError("Could not save the export screenshot")
    finally:
        window.close()


if __name__ == "__main__":
    main()
