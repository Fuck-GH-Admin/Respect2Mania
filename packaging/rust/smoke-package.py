"""Exercise the native packaged CLI with a synthetic DJMAX installation."""

import argparse
from contextlib import contextmanager
from hashlib import file_digest
import os
from pathlib import Path
import re
from shutil import copytree
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile


def run_package(package, arguments, report, label, env=None):
    command = [package]
    if package.suffix == ".AppImage":
        command.append("--appimage-extract-and-run")
    process = subprocess.run(
        command + arguments,
        capture_output=True,
        encoding="utf-8",
        errors="replace",
        timeout=90,
        env=env,
    )
    (report / f"{label}.stdout.txt").write_text(process.stdout, encoding="utf-8")
    (report / f"{label}.stderr.txt").write_text(process.stderr, encoding="utf-8")
    if process.returncode:
        raise RuntimeError(f"{label} exited with {process.returncode}\n{process.stderr}")
    return process.stdout


@contextmanager
def windows_steam_path():
    import winreg

    name = "SteamPath"
    with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, r"Software\Valve\Steam", 0,
                            winreg.KEY_QUERY_VALUE | winreg.KEY_SET_VALUE) as key:
        try:
            previous = winreg.QueryValueEx(key, name)
        except FileNotFoundError:
            previous = None
        winreg.SetValueEx(key, name, 0, winreg.REG_EXPAND_SZ, "%RESPECT2MANIA_SMOKE_STEAM%")
        try:
            yield
        finally:
            if previous is None:
                winreg.DeleteValue(key, name)
            else:
                value, kind = previous
                winreg.SetValueEx(key, name, 0, kind, value)


def check_steam_discovery(package, game, report, catalogue):
    with TemporaryDirectory(prefix="respect2mania-steam-", dir=report.parent) as directory:
        home = Path(directory)
        library = home / "外部 Steam 库"
        steamapps = library / "steamapps"
        fixture = steamapps / "common" / game.name
        copytree(game, fixture)
        (steamapps / "appmanifest_960170.acf").write_text(
            f'"AppState" {{ "appid" "960170" "installdir" "{game.name}" }}\n', encoding="utf-8",
        )
        steam = home / ("Steam" if os.name == "nt" else "snap/steam/common/.local/share/steam")
        (steam / "steamapps").mkdir(parents=True)
        path = str(library).replace("\\", "\\\\").replace('"', '\\"')
        (steam / "steamapps/libraryfolders.vdf").write_text(
            f'"libraryfolders" {{ "1" {{ "path" "{path}" }} }}\n', encoding="utf-8",
        )
        if os.name == "nt":
            with windows_steam_path():
                auto = run_package(package, ["--list"], report, "steam-auto", {
                    **os.environ, "RESPECT2MANIA_SMOKE_STEAM": str(steam),
                })
        else:
            auto = run_package(package, ["--list"], report, "steam-auto", {
                **os.environ, "HOME": str(home), "XDG_DATA_HOME": str(home / "xdg-data"),
            })
        header, _, entries = auto.partition("\n")
        prefix = "DJMAX · "
        if not header.startswith(prefix) or not Path(header.removeprefix(prefix)).samefile(fixture):
            raise ValueError(f"Steam discovery did not locate the external library fixture: {header!r}")
        if catalogue.splitlines()[1:] != entries.splitlines():
            raise ValueError("Steam discovery did not find the same catalogue as --game")


def check_skin(path, modes):
    with ZipFile(path) as archive:
        damaged = archive.testzip()
        if damaged:
            raise ValueError(f"Invalid CRC for {damaged}")
        ini = archive.read("skin.ini").decode("utf-8-sig")
        rows = ini.split("[Mania]")[1:]
        if len(rows) != len(modes):
            raise ValueError("skin.ini is missing a requested mania section")
        for mode, row in zip(modes, rows):
            if f"Keys: {mode}" not in row.splitlines():
                raise ValueError(f"Unexpected key count in the {mode}K section")
            note_images = dict(re.findall(r"(?m)^NoteImage(\d+[HLT]?): ([^\r\n]+)", row))
            expected = {f"{index}{part}" for index in range(mode) for part in ("", "H", "L", "T")}
            if note_images.keys() != expected:
                raise ValueError(f"Missing note sprites in the {mode}K section")
            for name in set(note_images.values()):
                with archive.open(f"{name}.png") as sprite:
                    if sprite.read(8) != b"\x89PNG\r\n\x1a\n":
                        raise ValueError(f"Invalid PNG for {name}")
        return len(archive.namelist())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("game", type=Path)
    parser.add_argument("report", type=Path)
    parser.add_argument("--check-steam", action="store_true", help="Use an isolated Steam library fixture and, on Windows, temporarily set the current user's SteamPath")
    options = parser.parse_args()
    package, game, report = (p.resolve() for p in (options.package, options.game, options.report))
    report.mkdir(parents=True, exist_ok=True)
    version = run_package(package, ["--version"], report, "version").strip()
    if not version.startswith("Respect2Mania GUI v"):
        raise ValueError(f"Unexpected version output: {version!r}")
    catalogue = run_package(package, ["--game", game, "--list"], report, "catalogue")
    if "  NoteFixture" not in catalogue.splitlines():
        raise ValueError("The packaged CLI did not find the note through its catalogue")
    if options.check_steam:
        check_steam_discovery(package, game, report, catalogue)
    modes = (1, 4, 8, 10)
    path = report / "Fixture 轨道.osk"
    run_package(package, [
        "--game", game, "--output", path, "--note", "NoteFixture",
        "--gear", "none", "--judgement", "none", "--combo", "none", "--coolbomb", "none",
        "--modes", *map(str, modes), "--djmax-8k-lr",
    ], report, "export")
    entries = check_skin(path, modes)
    with package.open("rb") as source:
        digest = file_digest(source, "sha256").hexdigest()
    summary = (
        f"{version}\n"
        f"Package SHA-256 {digest}\n"
        f"Validated Addressables catalogue and {entries} archive entries for "
        f"{', '.join(f'{mode}K' for mode in modes)}.\n"
    )
    if options.check_steam:
        summary += "Auto-located DJMAX in an external Steam library.\n"
    (report / "summary.txt").write_text(summary, encoding="utf-8")
    print(summary, end="")


if __name__ == "__main__":
    main()
