"""Locate DJMAX through Steam's library list and application manifest."""

from dataclasses import dataclass
import os
from pathlib import Path
import re

APP_ID = "960170"
ASSET_DIRECTORY = Path("DJMAX RESPECT V_Data/StreamingAssets/aa")
TOKEN = re.compile(r'\s+|//[^\r\n]*|"(?:\\.|[^"\\])*"|[{}]|[^\s{}"]+')
ESCAPE = re.compile(r'\\([\\"])')


@dataclass(frozen=True)
class Installation:
    aa: Path
    manifest: Path | None = None

    @property
    def game_directory(self):
        if self.aa.parts[-3:] == ASSET_DIRECTORY.parts:
            return self.aa.parents[2]
        return self.aa


def read_keyvalues(path):
    raw = path.read_bytes()
    charset = "utf-16" if raw.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
    data = raw.decode(charset)

    def tokens():
        offset = 0
        while offset < len(data):
            hit = TOKEN.match(data, offset)
            if hit is None:
                raise ValueError("Invalid Steam KeyValues token.")
            offset = hit.end()
            value = hit.group()
            if value.isspace() or value.startswith("//"):
                continue
            if value.startswith('"'):
                yield ("text", ESCAPE.sub(r"\1", value[1:-1]))
            else:
                yield (value if value in ("{", "}") else "text", value)

    parts = iter(tokens())
    stack = [{}]
    for kind, key in parts:
        if kind == "}" and len(stack) > 1:
            stack.pop()
            continue
        value_kind, value = next(parts, ("", ""))
        if kind != "text" or value_kind not in ("{", "text"):
            raise ValueError("Invalid Steam KeyValues structure.")
        if value_kind == "{":
            value = {}
            stack[-1][key.casefold()] = value
            stack.append(value)
        else:
            stack[-1][key.casefold()] = value
    if len(stack) != 1:
        raise ValueError("Unclosed Steam KeyValues section.")
    return stack[0]


def windows_roots():
    import winreg

    key = r"Software\Valve\Steam"
    locations = (
        (winreg.HKEY_CURRENT_USER, key, 0, ("SteamPath", "SteamExe")),
        (winreg.HKEY_LOCAL_MACHINE, key, winreg.KEY_WOW64_32KEY, ("InstallPath",)),
        (winreg.HKEY_LOCAL_MACHINE, key, winreg.KEY_WOW64_64KEY, ("InstallPath",)),
        (winreg.HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Valve\Steam", 0, ("InstallPath",)),
    )
    for hive, subkey, view, names in locations:
        try:
            with winreg.OpenKey(hive, subkey, 0, winreg.KEY_READ | view) as entry:
                for name in names:
                    try:
                        value, _ = winreg.QueryValueEx(entry, name)
                    except OSError:
                        continue
                    if isinstance(value, str) and value.strip():
                        path = Path(os.path.expandvars(value.strip().strip('"')))
                        yield path.parent if name == "SteamExe" else path
        except OSError:
            continue
    for variable in ("ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"):
        root = os.environ.get(variable)
        if root:
            yield Path(root) / "Steam"


def linux_roots():
    home = Path.home()
    data_home = Path(os.environ.get("XDG_DATA_HOME") or home / ".local/share")
    flatpak = home / ".var/app/com.valvesoftware.Steam"
    yield from (
        data_home / "Steam", data_home / "steam",
        home / ".steam/root", home / ".steam/steam", home / ".steam/debian-installation",
        home / ".local/share/Steam", flatpak / ".local/share/Steam",
        flatpak / ".steam/root", flatpak / ".steam/steam",
        home / "snap/steam/common/.local/share/Steam",
        home / "snap/steam/current/.local/share/Steam",
    )


def read_library_roots(root):
    yield root
    for settings in (root / "steamapps/libraryfolders.vdf", root / "config/libraryfolders.vdf"):
        try:
            libraries = read_keyvalues(settings).get("libraryfolders")
        except (OSError, UnicodeError, ValueError):
            continue
        if not isinstance(libraries, dict):
            continue
        for number, entry in libraries.items():
            if not number.isdecimal():
                continue
            path = entry.get("path") if isinstance(entry, dict) else entry
            if isinstance(path, str) and path:
                library = Path(path)
                if library.is_absolute():
                    yield library
                    # Flatpak can record host mounts under this sandbox-only prefix.
                    if os.name != "nt" and path.startswith("/run/host/"):
                        yield Path(path.removeprefix("/run/host"))


def steam_installation(roots=None):
    if roots is None:
        roots = windows_roots() if os.name == "nt" else linux_roots()
    checked = set()
    steam_roots = set()
    for root in roots:
        try:
            root = Path(root).expanduser().resolve()
        except (OSError, RuntimeError):
            continue
        if root in steam_roots:
            continue
        steam_roots.add(root)
        for library in read_library_roots(root):
            try:
                library = library.resolve()
                if library in checked:
                    continue
                checked.add(library)
                install = read_manifest(library / "steamapps" / f"appmanifest_{APP_ID}.acf")
                if install:
                    return install
            except (OSError, RuntimeError, ValueError):
                continue
    return None


def read_manifest(manifest):
    state = read_keyvalues(manifest).get("appstate")
    if not isinstance(state, dict) or state.get("appid") != APP_ID:
        return None
    folder = state.get("installdir")
    if not isinstance(folder, str) or not folder or folder in (".", "..") or re.search(r"[/\\:]", folder):
        return None
    aa = manifest.parent / "common" / folder / ASSET_DIRECTORY
    if has_catalog(aa):
        return Installation(aa.resolve(), manifest)
    return None


def has_catalog(aa):
    return (aa / "catalog.bin").is_file() and (aa / "StandaloneWindows64").is_dir()


def manual_installation(folder):
    path = Path(folder).expanduser().resolve()
    for relative in (Path("."), Path("aa"), Path("StreamingAssets/aa"), ASSET_DIRECTORY):
        candidate = path / relative
        if has_catalog(candidate):
            return Installation(candidate)
    root = path.parent if path.name.casefold() == "steamapps" else path
    installation = steam_installation(roots=(root,))
    if installation:
        return installation
    raise FileNotFoundError("请选择 DJMAX RESPECT V 的游戏目录、aa 资源目录或 Steam 安装目录。")
