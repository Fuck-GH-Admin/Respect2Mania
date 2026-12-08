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

from catalog import read_skin_sources
from converter import MODES, Converter, write_archive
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
        if modes != MODES or names != {"skin.ini", *skin.images}:
            raise ValueError("Archive has missing assets or key modes")
        for mode, row in skin.rows.items():
            if category == "note" and sum(field.startswith("NoteImage") for field in row) != mode * 4:
                raise ValueError(f"{mode}K does not define all four note parts per lane")
            for field, file in row.items():
                if field.startswith(("NoteImage", "KeyImage")) or field in ("StageHint", "StageLeft", "StageRight"):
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
            for category, assets in converter.catalog.items():
                for asset in assets:
                    counts["export"] += 1
                    row = {"test": "export", "category": category, "asset": asset.name}
                    try:
                        skin = converter.prepare({category: asset.name}, MODES)
                        row.update(result="pass", images=verify_archive(skin, category, asset.name),
                                   warnings=skin.warnings)
                    except Exception as error:
                        failures["export"] += 1
                        row.update(result="fail", error=f"{type(error).__name__}: {error}")
                        print(f"FAIL {asset.name} {error}", flush=True)
                    record(row)
                print(f"Round-tripped {len(assets)} {category} presets", flush=True)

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
