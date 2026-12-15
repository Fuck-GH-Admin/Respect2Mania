"""Audit OSKs from the Rust executable against the installed Python catalog.

Use the baseline application's Python environment for the catalog and raw audio
oracle. No game assets are copied into the report.
"""
import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import hashlib
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic
from zipfile import BadZipFile, ZipFile

from verify_rust_catalog import binary_command, installed_presets, manual_installation


MODES = list(range(1, 11))
COMPONENTS = ("note", "gear", "judgement", "coolbomb", "combo", "fever_sound", "clear_sound")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_osk(path, category, preset):
    with ZipFile(path) as archive:
        members = archive.infolist()
        names = set(archive.namelist())
        require(len(names) == len(members), "Duplicate ZIP entries")
        bad = archive.testzip()
        require(bad is None, f"Invalid ZIP CRC for {bad}")
        ini = archive.read("skin.ini").decode("utf-8-sig")
        rows = [
            dict(re.findall(r"^([^:\r\n]+): *(.*?)\r?$", section, re.M))
            for section in ini.split("[Mania]")[1:]
        ]
        require([int(row["Keys"]) for row in rows] == MODES, "Missing 1K–10K sections")
        for mode, row in zip(MODES, rows):
            widths = tuple(map(int, row["ColumnWidth"].split(",")))
            require(len(widths) == mode and min(widths) > 0, f"Invalid {mode}K column widths")

        static = set()
        frames = defaultdict(set)
        for name in names:
            if not name.endswith(".png"):
                continue
            with archive.open(name) as image:
                header = image.read(24)
            require(
                header.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                and len(header) == 24 and int.from_bytes(header[16:20], "big") > 0
                and int.from_bytes(header[20:24], "big") > 0,
                f"Invalid PNG header or dimensions for {name}",
            )
            prefix = name.removesuffix(".png").removesuffix("@2x")
            static.add(prefix)
            if match := re.fullmatch(r"(.+)-(\d+)", prefix):
                frames[match[1]].add(int(match[2]))

        def verify_texture(prefix):
            indices = frames.get(prefix, set())
            require(prefix in static or indices, f"Missing texture {prefix}")
            require(indices == set(range(len(indices))), f"Missing animation frames for {prefix}")
            return max(1, len(indices))

        for mode, row in zip(MODES, rows):
            for field, prefix in row.items():
                if field.startswith(("NoteImage", "KeyImage")) or field in (
                    "StageHint", "StageLeft", "StageRight", "StageBottom", "StageLight",
                    "LightingN", "LightingL", "Hit0", "Hit50", "Hit100", "Hit200", "Hit300", "Hit300g",
                ):
                    verify_texture(prefix)
            if category == "note":
                for lane in range(mode):
                    for suffix in ("", "H", "L", "T"):
                        require(f"NoteImage{lane}{suffix}" in row, f"Missing {mode}K lane {lane} note part {suffix}")
        result = {"entries": len(members), "bytes": path.stat().st_size}
        if category == "gear":
            verify_texture("scorebar-bg")
            verify_texture("scorebar-colour")
            result["stage_bottom_frames"] = {
                row["Keys"]: verify_texture(row["StageBottom"]) for row in rows if "StageBottom" in row
            }
        elif category == "judgement":
            for grade in ("300g", "300", "200", "100", "50", "0"):
                summary = f"mania-hit{grade}"
                verify_texture(summary)
                for row in rows:
                    require(row.get(f"Hit{grade}") == f"judgement/{summary}", f"Missing gameplay path for {summary}")
        elif category == "coolbomb":
            require(verify_texture("lightingN") == verify_texture("lightingL"), "Hit effect frame counts differ")
        elif category == "combo":
            prefix = re.search(r"^ComboPrefix: (.+?)\r?$", ini, re.M)
            require(prefix is not None, "Missing combo font configuration")
            for digit in "0123456789":
                verify_texture(f"{prefix[1]}-{digit}")
        elif category in ("fever_sound", "clear_sound"):
            expected = {f"respect2mania/sounds/{sample.event}.ogg": sample.ogg for sample in preset.samples}
            require(names == {"skin.ini", *expected}, "Wrong set of Ogg files")
            for name, source in expected.items():
                require(source.startswith(b"OggS") and archive.read(name) == source, f"Ogg bytes differ for {name}")
            result["ogg_sha256"] = {name: hashlib.sha256(source).hexdigest() for name, source in expected.items()}
        return result


def audit(command, scratch, category, preset, args):
    path = scratch / f"{category}-{preset.name}.osk"
    started = monotonic()
    result = {"category": category, "name": preset.name}
    try:
        options = dict.fromkeys(COMPONENTS, "none")
        options[category] = preset.name
        flags = []
        if category == "gear":
            options["note"] = "custom"
            flags.append("--legacy-health")
            if args.static_bottom:
                flags.append("--static-bottom")
        elif category == "note":
            flags.append("--djmax-8k-lr")
        for component, choice in options.items():
            flags.extend((f"--{component.replace('_', '-')}", choice))
        run = subprocess.run(
            [*command, "--output", str(path), "--modes", ",".join(map(str, MODES)), *flags],
            timeout=args.timeout, capture_output=True, text=True, encoding="utf-8",
        )
        result["warnings"] = run.stderr.splitlines()
        require(run.returncode == 0, f"Export returned {run.returncode}")
        result["export_seconds"] = round(monotonic() - started, 2)
        result.update(verify_osk(path, category, preset))
        if category == "gear" and args.static_bottom:
            require(all(count == 1 for count in result["stage_bottom_frames"].values()), "Bottom decoration is animated")
        result["status"] = "pass"
    except (BadZipFile, KeyError, ValueError, OSError, subprocess.TimeoutExpired) as error:
        result.update(status="fail", error=str(error))
    finally:
        path.unlink(missing_ok=True)
    return result | {"seconds": round(monotonic() - started, 2)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--game", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path, help="New persistent JSONL report")
    parser.add_argument("--category", choices=COMPONENTS, action="append")
    parser.add_argument("--static-bottom", action="store_true", help="Verify Gear exports with a still bottom decoration")
    parser.add_argument("--skip", action="append", default=[], help="Skip a preset already covered by another run")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--timeout", type=int, default=1200, help="Export timeout in seconds per preset")
    args = parser.parse_args()
    if args.jobs < 1 or args.timeout < 1:
        parser.error("--jobs and --timeout must be positive")
    aa = manual_installation(args.game).aa
    _, presets = installed_presets(aa)
    command = [*binary_command(args.binary), "--game", str(aa)]
    args.report.parent.mkdir(parents=True, exist_ok=True)
    results = Counter()
    with args.report.open("x", encoding="utf-8", buffering=1) as report:
        with TemporaryDirectory(prefix="osk-audit-", dir=args.report.parent) as scratch:
            with ThreadPoolExecutor(max_workers=args.jobs) as pool:
                pending = [
                    pool.submit(audit, command, Path(scratch), category, preset, args)
                    for category in dict.fromkeys(args.category or COMPONENTS)
                    for preset in presets[category] if preset.name not in args.skip
                ]
                for job in as_completed(pending):
                    result = job.result()
                    report.write(json.dumps(result, ensure_ascii=False) + "\n")
                    results[result["status"]] += 1
                    if result["status"] == "fail":
                        print(json.dumps(result, ensure_ascii=False), flush=True)
    print(json.dumps(results, ensure_ascii=False))
    return int(results["fail"] > 0)


if __name__ == "__main__":
    raise SystemExit(main())
