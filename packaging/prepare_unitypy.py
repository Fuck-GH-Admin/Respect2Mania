"""Keep UnityPy's audio decoder optional in the sprite-only distribution."""

from importlib.metadata import distribution

unitypy = distribution("UnityPy")
if unitypy.version != "1.25.4":
    raise SystemExit("Review UnityPy's audio import before upgrading its build dependency.")
audio = unitypy.locate_file("UnityPy/export/AudioClipConverter.py")
source = audio.read_text(encoding="utf-8")
import_line = "import fmod_toolkit\n"
function_call = "    return fmod_toolkit.raw_to_wav(\n"
if source.count(import_line) != 1 or source.count(function_call) != 1:
    raise SystemExit("The expected pinned UnityPy audio source was not found.")
source = source.replace(import_line + "\n", "").replace(
    function_call, "    import fmod_toolkit\n\n" + function_call)
audio.write_text(source, encoding="utf-8")
