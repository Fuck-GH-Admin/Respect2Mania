"""Round-trip all installed skin presets and audit their catalog resources."""

import argparse
from collections import Counter
from datetime import datetime, timezone
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import re
import sys
from zipfile import ZipFile

from PIL import Image

from catalog import CATEGORIES, read_skin_sources
from converter import JUDGEMENT_MAP, LEGACY_STAGE_HEIGHT, MODES, OSU_COMBO_POSITION, OSU_COMBO_PREFIX, Converter, Skin, write_archive
from judgement import JUDGEMENT_FPS
from sounds import load_sounds
from steam import manual_installation, steam_installation


def verify_archive(skin, category, name):
    buffer = BytesIO()
    write_archive(skin, buffer, name)
    with ZipFile(buffer) as archive:
        if bad := archive.testzip():
            raise ValueError(f"Invalid ZIP member {bad}")
        names = set(archive.namelist())
        ini = archive.read("skin.ini").decode("utf-8-sig")
        modes = tuple(map(int, re.findall(r"^Keys: (\d+)\r?$", ini, re.M)))
        expected = {"skin.ini", *skin.images}
        if skin.health_hud:
            expected.add("MainHUDComponents.json")
            if json.loads(archive.read("MainHUDComponents.json")) != skin.health_hud.layout():
                raise ValueError("The exported health HUD does not match its preview layout")
        if modes != MODES or names != expected:
            raise ValueError("Archive has missing assets or key modes")
        if category == "combo":
            fonts = ini.partition("\r\n[Fonts]\r\n")[2].partition("\r\n\r\n")[0].splitlines()
            expected = {f"{OSU_COMBO_PREFIX}-{digit}.png" for digit in "0123456789"}
            if set(fonts) != {
                f"ComboPrefix: {OSU_COMBO_PREFIX}", f"ComboOverlap: {skin.combo_overlap}",
            } or names != {"skin.ini", *expected}:
                raise ValueError("Missing osu! combo font configuration or digits")
            for filename in expected:
                with Image.open(BytesIO(archive.read(filename))) as digit:
                    if digit.width <= skin.combo_overlap or not digit.getbbox():
                        raise ValueError(f"Combo glyph {filename} is blank or has no advance")
            if ini.splitlines().count(f"ComboPosition: {OSU_COMBO_POSITION}") != len(MODES):
                raise ValueError("Missing osu! combo position for a key mode")
        for mode, row in skin.rows.items():
            if skin.gear and (light := skin.gear.stage_lights.get(mode)):
                tints = tuple(tuple(map(int, row[f"ColourLight{index}"].split(","))) for index in range(1, mode + 1))
                if tints != light.colours or not 0 <= int(row["LightPosition"]) <= LEGACY_STAGE_HEIGHT:
                    raise ValueError(f"{mode}K stage light settings do not match the source")
                if "KeyImage0" not in row:
                    raise ValueError(f"{mode}K is missing the key texture that enables its legacy stage")
            if category == "note" and sum(field.startswith("NoteImage") for field in row) != mode * 4:
                raise ValueError(f"{mode}K does not define all four note parts per lane")
            for index, lane in enumerate(skin.notes.get(mode, ())):
                for suffix, part in (("", "tap"), ("H", "head"), ("L", "body"), ("T", "tail")):
                    file = row[f"NoteImage{index}{suffix}"]
                    if any(f"{file}-{i}.png" not in names for i in range(len(lane.animations.get(part, ())))):
                        raise ValueError(f"{mode}K has missing frames for {file}")
            for field, file in row.items():
                if field.startswith(("NoteImage", "KeyImage")) or field in ("StageHint", "StageLeft", "StageRight", "StageLight"):
                    if f"{file}.png" not in names:
                        raise ValueError(f"Missing texture for {field}")
                if field == "StageBottom" and f"{file}.png" not in names:
                    indices = sorted(int(match[1]) for path in names
                                     if (match := re.fullmatch(fr"{re.escape(file)}-([0-9]+)\.png", path)))
                    if not indices or indices != list(range(len(indices))):
                        raise ValueError("Bottom animation frames are incomplete")
        if category == "coolbomb":
            counts = []
            for prefix in ("lightingN", "lightingL"):
                indices = sorted(int(found[1]) for file in names
                                 if (found := re.fullmatch(fr"{prefix}-([0-9]+)\.png", file)))
                if indices and indices != list(range(len(indices))):
                    raise ValueError(f"Missing frame in {prefix}")
                counts.append(len(indices) or int(f"{prefix}.png" in names))
            if counts[0] == 0 or counts[0] != counts[1]:
                raise ValueError("Lighting sequences are incomplete")
        if category == "judgement":
            for result in JUDGEMENT_MAP:
                prefix = f"mania-hit{result}"
                animation = skin.judgement_animations.get(result)
                numbered = sorted(int(match[1]) for file in names
                                  if (match := re.fullmatch(fr"{prefix}-([0-9]+)\.png", file)))
                if f"{prefix}.png" not in names:
                    raise ValueError(f"Missing static judgement {prefix}")
                if animation is None:
                    if numbered:
                        raise ValueError(f"Unexpected animated judgement {prefix}")
                    continue
                if animation.fps != JUDGEMENT_FPS or numbered != list(range(len(animation.frames))):
                    raise ValueError(f"Wrong judgement animation timing or missing frames for {prefix}")
                sizes = set()
                visible = set()
                for index in numbered:
                    with Image.open(BytesIO(archive.read(f"{prefix}-{index}.png"))) as frame:
                        sizes.add(frame.size)
                        if frame.getbbox():
                            visible.add(frame.tobytes())
                if len(sizes) != 1 or not visible:
                    raise ValueError(f"Wrong judgement canvas or no visible frames for {prefix}")
        visual = False
        seen = set()
        for file in skin.images:
            data = archive.read(file)
            digest = hashlib.sha256(data).digest()
            if digest in seen:
                continue
            seen.add(digest)
            with Image.open(BytesIO(data)) as image:
                if image.format != "PNG" or image.mode != "RGBA":
                    raise ValueError(f"Invalid PNG format for {file}")
                image.load()
                visual |= image.getbbox() is not None
        if not visual:
            raise ValueError("Every exported image is transparent")
        return len(skin.images)


def verify_sound_archive(preset):
    buffer = BytesIO()
    write_archive(Skin(), buffer, preset.name, sound_presets=(preset,))
    expected = {f"respect2mania/sounds/{sample.event}.ogg": sample.ogg for sample in preset.samples}
    with ZipFile(buffer) as archive:
        if len(archive.namelist()) != len(expected)+1 or set(archive.namelist()) != {"skin.ini", *expected}:
            raise ValueError("Unexpected sound archive names")
        for filename, source in expected.items():
            if not source.startswith(b"OggS") or archive.read(filename) != source:
                raise ValueError(f"Original bytes differ for {filename}")
    return {filename: hashlib.sha256(source).hexdigest() for filename, source in expected.items()}


def run(aa, filename):
    converter = Converter(aa)
    counts = Counter()
    failures = Counter()
    bundle_data = (aa / "catalog.bin").read_bytes()
    with filename.open("x", encoding="utf-8") as report:
        def record(data):
            report.write(json.dumps(data, ensure_ascii=False) + "\n")
            report.flush()
            os.fsync(report.fileno())

        record({"test": "metadata", "utc": datetime.now(timezone.utc).isoformat(),
                "catalog_sha256": hashlib.sha256(bundle_data).hexdigest(), "modes": MODES})
        try:
            for category in CATEGORIES:
                assets = converter.catalog[category]
                for asset in assets:
                    counts["export"] += 1
                    row = {"test": "export", "category": category, "asset": asset.name}
                    try:
                        skin = converter.prepare({category: asset.name}, MODES)
                        row.update(result="pass", images=verify_archive(skin, category, asset.name),
                                   warnings=skin.warnings)
                        if skin.gear:
                            row["stage_light_columns"] = {mode: len(light.colours)
                                                          for mode, light in skin.gear.stage_lights.items()}
                        if category == "judgement":
                            row["judgement_frame_counts"] = {result: len(animation.frames)
                                                             for result, animation in skin.judgement_animations.items()}
                    except Exception as error:
                        failures["export"] += 1
                        row.update(result="fail", error=f"{type(error).__name__}: {error}")
                        print(f"FAIL {asset.name} {error}", flush=True)
                    record(row)
                print(f"Round-tripped {len(assets)} {category} presets", flush=True)

            for category, presets in load_sounds(aa.parent / "Packs").items():
                for preset in presets:
                    counts["sound_export"] += 1
                    counts["sound_samples"] += len(preset.samples)
                    row = {"test": "sound_export", "category": category, "asset": preset.name}
                    try:
                        row.update(result="pass", sha256=verify_sound_archive(preset))
                    except (OSError, ValueError) as error:
                        failures["sound_export"] += 1
                        row.update(result="fail", error=str(error))
                    record(row)
                print(f"Round-tripped {len(presets)} {category} presets", flush=True)

            for asset in read_skin_sources(aa):
                counts["source"] += 1
                counts[f"source_{asset.category}"] += 1
                row = {"test": "source", "category": asset.category, "asset": asset.address,
                       "resource_type": asset.resource_type}
                try:
                    obj = converter.prefab(asset).deref()
                    obj.parse_as_object()
                    row.update(result="pass", resolved_type=obj.type.name)
                except Exception as error:
                    failures["source"] += 1
                    row.update(result="fail", error=f"{type(error).__name__}: {error}")
                    print(f"FAIL {asset.address} {error}", flush=True)
                record(row)
        finally:
            converter.close()

        record({"test": "summary", "counts": counts, "failures": failures})
    print(json.dumps({"counts": counts, "failures": failures}, ensure_ascii=False), flush=True)
    return bool(failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", type=Path)
    parser.add_argument("--report", required=True, type=Path, help="New persistent JSONL report path")
    args = parser.parse_args()
    install = manual_installation(args.game) if args.game else steam_installation()
    if not install:
        parser.error("DJMAX is not installed. Supply --game.")
    args.report.parent.mkdir(parents=True, exist_ok=True)
    return int(run(install.aa, args.report))


if __name__ == "__main__":
    sys.exit(main())
