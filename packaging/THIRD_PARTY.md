# Third-party components

The packaged application includes Python, UnityPy, Pillow, Qt for Python (PySide6 and Shiboken6), miniaudio, and PyAV with shared FFmpeg libraries. See the accompanying dependency license files and the linked source projects for terms and corresponding source.

- [Qt for Python 6.8.3 source](https://download.qt.io/official_releases/QtForPython/pyside6/PySide6-6.8.3-src/)
- [Qt 6.8.3 source](https://download.qt.io/archive/qt/6.8/6.8.3/single/)
- [Python source](https://www.python.org/downloads/source/)
- [UnityPy source](https://github.com/K0lb3/UnityPy)
- [Pillow source](https://github.com/python-pillow/Pillow)
- [PyAV source and wheel build workflow](https://github.com/PyAV-Org/PyAV/tree/v19.0.2)
- [FFmpeg source and licensing details](https://www.ffmpeg.org/legal.html)
- [PyInstaller source and bootloader licensing](https://github.com/pyinstaller/pyinstaller)

Use the build instructions and dependency list in this repository to rebuild the application with a modified compatible Qt library. The source distribution can also run with separately installed libraries through the provided launch scripts.
