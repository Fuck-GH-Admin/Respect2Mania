from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from steam import manual_installation, read_keyvalues, steam_installation


def install(root, directory, app_id="960170"):
    steamapps = root / "steamapps"
    aa = steamapps / "common" / directory / "DJMAX RESPECT V_Data/StreamingAssets/aa"
    (aa / "StandaloneWindows64").mkdir(parents=True)
    (aa / "catalog.bin").touch()
    (steamapps / "appmanifest_960170.acf").write_text(
        f'"AppState" {{ "appID" "{app_id}" "installdir" "{directory}" }}', encoding="utf-8")
    return aa


def quoted(text):
    return '"' + str(text).replace("\\", "\\\\").replace('"', '\\"') + '"'


class SteamTest(unittest.TestCase):
    # Fixtures are generated test data. Installed-game reports use explicit persistent paths.
    def test_library_and_manifest_are_used_together(self):
        with TemporaryDirectory() as directory:
            folder = Path(directory).resolve()
            steam = folder / "Steam Root"
            stale = folder / "Invalid Steam library"
            valid = folder / "External Steam library"
            backup = folder / "Legacy Steam library"
            (steam / "steamapps").mkdir(parents=True)
            (steam / "config").mkdir()
            (steam / "steamapps/libraryfolders.vdf").write_text(
                f'// External game libraries\n"libraryfolders" {{ "0" {{ "path" {quoted(stale)} }} '
                f'"1" {{ "path" {quoted(valid)} "apps" {{ "960170" "0" }} }} }}', encoding="utf-8-sig")
            (steam / "config/libraryfolders.vdf").write_text(
                f'"LibraryFolders" {{ "2" {quoted(backup)} }}', encoding="utf-8")
            install(stale, "Wrong application", "345")
            target = install(valid, "本地 DJMAX")
            fallback = install(backup, "Legacy DJMAX")
            self.assertEqual(steam_installation((steam,)).aa, target)
            self.assertEqual(manual_installation(valid/"steamapps").aa, target)
            (target / "catalog.bin").unlink()
            self.assertEqual(steam_installation((steam,)).aa, fallback)

    def test_windows_backslashes_are_decoded(self):
        with TemporaryDirectory() as directory:
            file = Path(directory) / "libraryfolders.vdf"
            file.write_text(r'"LibraryFolders" { "1" "D:\\Games\\Steam Library" }', encoding="utf-8")
            self.assertEqual(read_keyvalues(file)["libraryfolders"]["1"], r"D:\Games\Steam Library")


if __name__ == "__main__":
    unittest.main()
